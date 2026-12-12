# The page buffer of the state file

The [Rust state store](../../rust/crates/matstate/src) uses copy on write.
A write prepares pages privately. Commit publishes them to readers.
Sync publishes a durable root. The two fixed **root slots** in the file
and the temporary **write slots** in memory have separate lifetimes.

## Page views

A page stays in its file representation in memory. Handwritten views
read and change fields at byte offsets. The layout comments and tests in
[pages](../../rust/crates/matstate/src/pages) define format 5. The storage
model in `datamodel/storage/` describes the structures for review.
The page views implement the file encoding.

Each page starts with an eight-byte CRC-64/XZ over the remaining bytes.
Fixed-width integers are little-endian. Page references occupy four
bytes. The position in the tree determines the page kind. The writer
also tracks the kind in memory to resolve references.

| Page view | Contents |
|---|---|
| [RootSlotPage](../../rust/crates/matstate/src/pages/root_slot.rs) | Page 0 or 1. Sequence, checksum of written page checksums, format, page size, counts, source series entries, query index root pages, caller facts and the written page list. |
| [SeriesRootPage](../../rust/crates/matstate/src/pages/series_root.rs) | The series counter, key length, up to 8 chunk index pages, 64 direct pages of sealed roots, and the open chunk with up to 32 data pages and 64 dead numbers. The four-byte gap count starts at offset 1,240, the eight-byte dead byte count at 1,244 and the inline bytes at 1,252. Series facts occupy the end of the page, up to 4,096 bytes subject to available space. |
| [ChunkIndexPage](../../rust/crates/matstate/src/pages/chunk_index.rs) | Counts and arrays of child index pages and sealed root pages. A 16 KiB page holds 4,092 references. |
| [SealedChunkRootsPage](../../rust/crates/matstate/src/pages/sealed_chunk_roots.rs) | A count followed by variable-length chunk roots. Each root holds the first and last record numbers, byte length, live count, dead byte count, scheme, data page list, scheme facts and sorted dead numbers. The counts and lengths locate the next root. |
| [WriteOrderedDataPage](../../rust/crates/matstate/src/pages/write_ordered_data.rs) | The offset of the first record starting here, then record bytes from offset 12. The offset equals the page size if no record starts here. |

The open chunk contains data pages followed by an inline tail. Only
the last data page can be short. Readers subtract `last_page_gap` from
the combined capacity of the data pages to locate the inline tail.
Appends that fit write directly into the private series root. On a
spill, the writer fills any gap by copying the last page into a new
slot and appending bytes there. It writes further full pages as needed.
If the remainder exceeds the inline room, it goes into a short page
and the chunk stays open until it reaches a chunk limit.

The number range runs from `open_first_number` through `next_number - 1`.
Zero in the first field means there is no open chunk. Sealed chunks
can have gaps after compaction and carry an explicit live count.

## Ownership and reuse

[buffer.rs](../../rust/crates/matstate/src/buffer.rs) uses `Arc<[u8]>`
throughout. A write can change bytes only while it owns the allocation
exclusively. Publishing a page moves the same allocation into the cache.

| Owner | Lifetime and responsibility |
|---|---|
| `PagePool` | Per file. Keeps up to 128 spare, uniquely owned page buffers. A new page is zeroed and a replacement starts as a copy of the old bytes. A separate scratch buffer gathers up to 64 consecutive pages for a positional write. |
| `PageCache` | Per file. Holds the current immutable series roots, sealed root pages and chunk index pages by file number. `unwritten` tracks reservations awaiting sync. Data reads use the operating system cache. |
| `WriteBuffer` | Private to preparation of one write. Each occupied slot holds the bytes, page kind and optional file page being replaced. Discarding a slot releases its buffer and leaves a hole until the write ends. |
| `MatState.root_buffer` | Reusable space for encoding the alternate root slot. Both fixed root slots stay outside the page cache. |

## Assigning file pages at commit

A temporary reference is a `u32` with bit 31 set. The lower bits index
the write's slot vector. Slot numbers remain stable for the whole write.
The file can contain up to 2³¹ pages, or 32 TiB at 16 KiB per page.

[Write::commit](../../rust/crates/matstate/src/write.rs) prepares the changes
to all series before publishing any of them.

1. Build changed pages in slots, including the paths from changed leaves
   to their series roots. Unchanged subtrees retain their references.
2. Reuse the file number of a replaced metadata page when its reservation
   is still unwritten. For other surviving slots, [FreePages](../../rust/crates/matstate/src/free.rs)
   prefers a contiguous run and falls back to the lowest free pages.
   Grow the file when the free count is insufficient. Assign data pages,
   sealed root pages, chunk index pages and series roots in that order.
3. Resolve tagged references through the slot-to-page table. Each view
   visits only its active page references. Inline bytes, record numbers
   and opaque facts pass through unchanged. Compute page checksums after
   resolving references.
4. Write data pages in runs. On failure, release new reservations and
   discard private changes. The previous commit remains visible.
5. Record the written data page numbers and accumulate their checksums.
   Publish metadata in memory, mark it unwritten, retire replaced pages
   and notify indexes. An abandoned write publishes nothing.

Repeated commits can replace the same unwritten series root in memory.
Only its latest version is written at sync. A reader that selected an
earlier version already owns a reference to those bytes.

## Sync and recovery

[Database::sync](../../rust/crates/matstate/src/database.rs) stages requested
index checkpoints at the current root sequence. [MatState](../../rust/crates/matstate/src/state.rs)
writes the latest unwritten metadata and adds its page numbers and
checksums to those accumulated since the last sync.

- If the written list fits in the root slot, write the alternate slot
  with the list and the CRC over the listed page checksums in order.
  Then call `sync_data`.
- If the list would overflow the slot, call `sync_data` before writing
  the slot, use an empty list and zero aggregate checksum, then sync
  again. The source entries, index page numbers and caller facts must
  themselves fit in the slot.
- After success, advance the durable sequence, clear the pending writes
  and notify indexes. After a sync I/O error, reopen to determine which
  slot became durable.

Open checks the format and checksum of both slots. It verifies the
newest candidate's listed pages and aggregate checksum before accepting
it. A failed written-page check discards that candidate. The older slot
provides a fallback during publication. Its pages may be reused after a
successful sync, so it cannot serve as a backup.

Open walks the selected metadata trees to rebuild the free page bitmap.
It claims the fixed slots, metadata and referenced data pages. The
metadata alone identifies allocated pages. Recovery checks and index
rebuilds may also read data.

## When a page becomes reusable

Buffer ownership and file allocation are independent. A uniquely owned
buffer can return to the pool immediately. Readers can keep older
metadata alive through `Arc` even when the cache has moved on.

A [ChunkReader](../../rust/crates/matstate/src/query.rs) may still need to
read file pages named by that metadata. A query that spans commits
keeps its `QueryMark` from `init_query` until `finish_query`. Each source
series keeps retired pages with the sequence that replaced them. Both
the durable root and the oldest active query for that series must have
reached that sequence before those pages can be allocated again.

An unused, unwritten metadata reservation can be returned immediately.
Retired persisted query index pages wait for sync. Current persisted
indexes store only root facts.

## Deferred data page writes

MatDB currently writes data pages at commit. The agreed direction for
later is a bounded buffer of unwritten data pages inside MatDB. The
[tenant engine](refining-the-engine.md#from-an-open-block-to-committed-state)
will keep the same commit, read and sync interfaces.

- Assign real file page numbers at commit as today. Private slot
  references expire before publication. Readers look up a page by file
  number in the buffer before reading the file.
- Favour the partly filled last page of an open chunk. The next spill
  can replace it before sync. Discard a superseded unwritten page once
  no reader needs it, preserving the existing page lifetime rules.
- Under memory pressure, write buffered pages to the operating system
  without forcing a sync. At sync, write the remaining live pages and
  include them in the existing checksum and root publication protocol.
  Commit can still involve reads, file growth and writes on eviction.
- Allocate buffers on demand against a shared node budget. A quiet
  tenant can often append entirely within its inline tail. Account for
  spare buffers in `PagePool` as well when sizing memory across tenants.
  The budget and eviction policy still need measurement.

In a separate pass over the [per-block replay](refining-the-engine.md#performance-and-scale),
1,826 of 6,713 data pages issued by commits were already absent from
the latest roots at the next sync. The busiest interval issued 86
pages. Those counts measure opportunities to avoid logical page writes.
Physical write savings and the effect of long-lived readers remain to
be measured.

## Open layout questions

- Should a file reveal its page size without caller configuration?
  Recovery must be able to locate page 1 even when page 0 is damaged.
- Evaluate smaller encodings for page lists and dead numbers. A 32-bit
  offset from the first record would require bounding the number range
  of a chunk. The current format stores full 64-bit record numbers.
- Would recording the first number of each sealed roots page in its
  parent help? The current store builds that mapping in memory at open.

## Further measurements

- Compare positional vectored writes with the current contiguous scratch
  buffer. Measure bytes copied, allocations, write calls and throughput
  for one commit per sync and for several commits sharing one sync.
- Measure pool retention after large writes and the cost of buffers
  released by long-running readers. Assess whether additional recycling
  or an arena for temporary allocations would help.
- Measure cold reads, read hints, fragmented allocation and file space
  recovery. The file grows and reuses free pages. Shrinking it and
  changing page size remain maintenance work.

See [the engine design](refining-the-engine.md#the-layers-of-the-storage)
for write, compaction and index contracts, and the
[state file tests](../../rust/crates/matstate/tests/state_file.rs) for
recovery and reader lifetimes.
