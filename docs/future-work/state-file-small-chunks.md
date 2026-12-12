# Small chunks and sparse roots pages in the state file

Four causes of one slow case, found on 2026-12-12 in the Rust state file engine
(`rust/crates/matstate`), in the code as it stood at 13:28 AEDT that day
(the page views of `src/pages`, the page buffer, the open chunk in the
series root). Nothing is changed. The fixes at the end are proposed by
the assistant and not confirmed.

The raw results, the inspection of the file and the profile are in
`rust/bench/results/huge/huge3/`, which is local and not in git.

## What was measured

The 400-day log on the flippingcopilot primary, a write of 10 blocks
with one sync, retention of 30 days, against the run of 2026-12-11 on
the code before the page views. Both hold the held set of SQLite.

- Writes: 2,930 s, where they took 1,773 s.
- Of that in the prunes: 310 s, where they took 546 s.
- CPU of the process: 2,746 s of user time, where it was 1,274 s.
- File: 10.46 GB, where it was 7.15 GB.
- Memory at the peak: 8.4 GB, where it was 4.9 GB.
- Sealed chunks: 368,130, where there were 12,613. The series with the
  most has 269,559.
- Pages of roots (series roots, chunk index pages, sealed chunk roots
  pages): 232,615, which is 3.8 GB, and all of it is held in memory.
- A read of every version of an entity: 22.97 ms, where it took
  0.91 ms.
- Written to the drives: 0.89 TB, where it was 1.49 TB.

On the Mac, with a write of 100 blocks, the same code is faster than
the code before it (285 s against 456 s on a log of 30 days). The
problem shows with small writes and a flush that costs little.

## What the file of the primary holds

The file of the same case, read page by page
(`rust/bench/scripts/inspect.rs`, which reads through the page views).
The run was stopped at 80% of the log, about 320 days in, so the file is
as of its last sync: 523,714 pages, 8.6 GB. The counts are a little
under those of the finished run above.

The whole file:

- 305,878 sealed chunks in 337,119 data pages: 1.10 data pages a chunk.
- 186,522 pages of roots: 25 series roots, 2,274 chunk index pages and
  184,223 sealed chunk roots pages.
- The chunk roots are 212 MB and would fill 12,935 pages. They are in
  184,223, which is 14 times as many.
- The dead lists hold 24.4 million numbers, which is 92% of the bytes
  of the chunk roots.

The series with the most chunks (series 16, 222,504 sealed chunks):

- 90% of its chunks have one data page, and none has more than 8.
- 4.9 million live records, and 16.4 million dead numbers in the roots.
- A chunk root is 641 bytes on average, and 92% of that is its dead
  list.
- 145,071 sealed chunk roots pages: 1.5 roots a page. 80% of the pages
  hold one root. 93% of the pages are under 10% full.
- 1,358 pages hold 16 to 63 roots and are over 90% full.
- 1,900 chunk index pages, so about 76 references in a page that has
  room for 4,092.

The second (series 2, 41,709 sealed chunks):

- Every chunk has one data page.
- 96% of its sealed chunk roots pages hold one root.
- 249 pages hold 8 to 15 roots and are over 90% full.

A smaller file made on the Mac with a write of 100 blocks (the `large`
log, retention of 7 days) shows the same three things to a smaller
degree: chunks of 6.4 data pages in its largest series, 2.4 roots a
page, and roots that would fill 144 pages in 608. A series there that
is written a little at a time has one data page in each of its 23
chunks, with and without compaction.

## Where the CPU goes

A `perf` profile of the same case on the primary, of the first 80% of
the run (737,829 samples at 299 a second). Shares are of the CPU time
of the process, and they overlap where one is inside another.

- `Write::commit`: 66.5%.
- `chunk_index::Editor::update` inside it: 54.5%. Its `subtrees` and
  `leaves` are nearly all of that, with the growth of their lists
  (`grow_one`, `realloc`) 17.8% and the lookups by hash 6.1%.
- The sync: 11.6%, with `fdatasync` 6.7% and `pwrite` 4.4%.
- The changes of the replay (`entity::apply`): 12.6%, with
  `Write::apply` 6.5% and the read of the records of a prune 3.5%.
- `pack`: 3.5%.

## The causes

### 1. The open chunk is sealed when its tail fits nowhere

`Writer::append` in `write_ordered.rs` seals the open chunk on this
condition, among others:

```rust
tail.bytes.len() % capacity > room
```

- `capacity` is the bytes of records a data page holds: the page less
  12, which is 16,372.
- `room` is the inline bytes of the series root: the page less 1,240
  and less the facts of the series, which is about 15,100.

The bytes of the open chunk that do not fill a data page stay inline in
the series root. A tail that is larger than the inline room and smaller
than a data page fits in neither place, and the code seals the chunk
with a last data page that is not full.

A series that grows by small appends meets this each time its inline
bytes fill: the tail passes 15,100 bytes before it reaches 16,372. So
each of its chunks is one data page. Only an append large enough to
step over the 1,270 bytes between the two gets a chunk to a second
page, which is why a write of 100 blocks makes larger chunks than a
write of 10.

The open chunk has room for 32 data pages, and in such a series it
never holds one.

### 2. A dead number stays in its chunk root

A prune adds the number of the record to the list of its chunk root,
8 bytes each, and no data page is written again. That is the design.
The list is removed only when the chunk is written again, and these
runs had no compaction. A chunk where most records are dead has a root
that is mostly its dead list.

### 3. A sealed chunk roots page is split and never joined

`prepare` in `write.rs` writes a changed roots page again with `pack`,
and `pack` sees the roots of that one page alone. It fills the page
that replaces the old one, and puts what does not fit in a new page.
Nothing joins two pages that have room, and a page is removed only when
it holds no root.

A new roots page is filled to half with roots of about 60 bytes, so it
starts with about 130. The prunes then add to their dead lists, a few
numbers a write. Each time the page passes its size by a few bytes, its
last root goes to a new page of its own. A root grows to 600 or 1,500
bytes, so of the 130 roots about 10 to 25 stay in the first page and
each of the others ends alone in a page.

The file of the primary shows this: a few pages that are full, and for
each of them a trail of pages with one root.

### 4. Each commit goes over the whole chunk index of a series

`Editor::update` in `chunk_index.rs` runs when a write adds or changes
a roots page of a series. Its `subtrees` goes into every chunk index
page of the series, and `leaves` copies every reference to a roots page
into a new list, looking each up in the changes of the write. The page
is written again only where the list differs, but the walk is over all
of them.

So the cost of a write to a series grows with its count of roots pages.
The series with the most has 145,071, and most of the 4.49 million
writes change it. This is 54.5% of the CPU of the case.

`update` also puts roots pages into chunk index pages 64 at a time,
which is why a chunk index page holds about 76 references of its 4,092.

## How the causes give the measurements

- The chunks: cause 1, and more of it with 10 blocks a write.
- The pages of roots and the memory: cause 3 most of all (14 times the
  pages the roots need), on roots that cause 2 made 10 times larger,
  and as many roots as cause 1 made.
- The read of every version of an entity: each version is in another
  small chunk, so the read opens many.
- The CPU of the writes: cause 4, on the count of roots pages that
  causes 1 to 3 made.

## Proposed, not confirmed

For cause 1, one of:

- The last data page of the open chunk may be partly filled, with its
  length stated. The tail goes to that page when it passes the inline
  room, and the chunk stays open.
- The inline room is no smaller than what a data page holds, so the gap
  does not exist. With facts of up to 4,096 bytes in the same page this
  does not fit as the series root is laid out today.

The first changes one thing in the layout: the byte length of the open
chunk is stated, where today it is the data pages times `capacity`
plus the inline bytes.

For cause 4:

- Go into a chunk index page only where a roots page under it changed.
  The series tree in memory already maps a first number to its roots
  page, and can state the chunk index page above each as well.
- Fill a chunk index page when roots pages are moved into one, and not
  64 at a time.

For causes 2 and 3:

- Run the compaction in these cases, which writes a chunk with many
  dead records again and drops its list.
- A dead number of 4 bytes, relative to the first number of its chunk,
  which halves a list. A run-length form was set aside by the user for
  later.
- When a roots page is written again, take in a neighbour while both
  fit in one page.
