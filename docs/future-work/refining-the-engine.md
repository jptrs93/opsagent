# Refining the engine

Notes from discussions on 2026-12-08 and 2026-12-09 about what
`state.Engine` serves to its readers, and about an engine in Rust with its
own storage. One part is built, in the Go engine: an instance states how it
ended, and a final instance is not in the view state
([The view state and the reconciliation state](#the-view-state-and-the-reconciliation-state)).
The rest is analysis, and no work is planned from it yet.

A row marked Stated by the user was said in the discussion. A row marked
Proposed by the assistant was not confirmed.

## The four forms

The engine serves four forms in the end. Stated by the user.

| Form | Verified | Today |
|---|---|---|
| The viewer stream: a snapshot, then a delta for each block, cut to the scope of a user | No | Built, in `webuihandler/state_stream.go` over `state.Subscribe` |
| The node projection stream: a snapshot, then a delta for each block, cut to the scope of a node | No | Built, in `nodepublisher` over `state.Subscribe` |
| The log stream: every block as the log holds it | Later | In parts. `state.SubscribeBlocks` gives the blocks from now, and `Engine.WriteBlocks` writes a range from disk. Nothing gives the blocks after block N and then each new block with no gap |
| The redacted log stream: the blocks as one node may hold them | Later | Not built. The hash of a mutation is over the hash of its header and the hash of its body, so the chain allows a body sent as its hash |

- The four forms are two families. The first two are a view of the state:
  they open with a snapshot and have no position to resume from. The last
  two are the log: they open at a block number and the chain checks them.
- The redacted log stream is the verifier of
  [A verifier that holds some bodies as hashes](user-signed-mutations-and-two-key-secrets.md#a-verifier-that-holds-some-bodies-as-hashes),
  which that note records as not designed.

## The log stream

| Statement | Standing |
|---|---|
| A caller can ask for the log from block 0 | Stated by the user |
| A holder that does not hold the blocks asked for answers with a rejection | Stated by the user |
| A caller whose request was interrupted asks again from what it holds | Stated by the user |
| The response is a stream of items. An item is one block, or a part | Stated by the user |
| A part is `{block_start, block_end, compression, blob}`: a run of blocks as one blob, with what compressed it | Stated by the user |
| A long history is answered in parts, and the early parts are likely compressed already | Stated by the user |

## The snapshot

| Statement | Standing |
|---|---|
| An endpoint returns the snapshot of the minimum materialised state at block N as a blob | Stated by the user |
| The caller applies the snapshot and then asks the log stream for the blocks after N. No contract combines the two | Stated by the user |

The minimum materialised state is
`datamodel/materialised/min_materialised_state.dm`. No snapshot is made
today.

## The catalogue and the signed URLs

| Statement | Standing |
|---|---|
| A catalogue endpoint lists the snapshots that exist, each with its location (local or remote), and the block files in the bucket | Stated by the user |
| The catalogue is a catalogue alone. It holds no credential | Stated by the user |
| A second endpoint returns the signed URL of an item of the catalogue | Stated by the user as a view ("I think") |
| With both, a node can fetch a snapshot or a block file from the bucket itself | Stated by the user |

## An engine in Rust and the generated data model

From 2026-12-08 and 2026-12-09. Stated by the user. Nothing is built, and
no generator exists.

- The longer-term plan is a second implementation of the engine, in Rust.
  The first step is a generator that reads `datamodel/` and writes the
  Rust types with their encode and decode functions.
- An inline type keeps its own name, and a name does not repeat within a
  module. A generated file matches a `.dm` file.
- A type is a plain struct with public fields. It has no checked
  constructor. A generated validate function checks the value laws, and it
  is called apart from decode.
- An enum refuses to decode a case it does not know.
- An enum with no case 0 and a union have no zero value. The generated
  decode function refuses a payload that leaves one out, as malformed.
- A breaking change to a type is a new version of the type, with an
  explicit conversion from the version before.
- The generator writes the encode and decode functions of each type
  directly, with the tag of each field in the function. It uses no macro
  and no field attributes.
- The generated code holds no comments. The comments of a type are in its
  `.dm` file, which the first line of each generated file names.

### Strict decoding and versions

Agreed on 2026-12-09. The position is the user's. The detail below it was
proposed by the assistant and agreed by the user. The rules of the
encoding are in `../e2edesign/docs/encoding.md`, Strict decoding and
Versions.

- A value has one exact encoding, the same in Go, Rust and JavaScript. A
  decoder accepts the canonical form and nothing else, so every byte
  string it accepts is the encoding of one value, and encoding the decoded
  value gives the same bytes back.
- A tag the type does not declare is a malformed payload. So is a tag out
  of order, a tag that appears twice, and a field written at its zero
  value. A type keeps nothing of a field it does not know.
- A change that old bytes or an old reader cannot meet is a new version of
  the type, with a decode and an encode function of its own: a field
  removed or retyped, a field added that has no zero value, an enum case
  or a union alternative added or removed.
- A field added with a zero value is not a new version. The bytes written
  before it are the canonical encoding of the new type with the field at
  zero.
- An older reader refuses a value that sets a field it does not know.
  Either the reader is upgraded first, or the writer encodes the version
  the reader asked for.
- The version is stated once for a block and covers the whole data model.
  It is not a field of a mutation body or of a type. It sits where the
  shape does not change, and an absent version is 0, so the data of today
  is version 0.
- The built system keeps the tolerance of protobuf until it is replaced.

Open:

- Whether the version number rises when a field with a zero value is
  added, so that an older reader refuses before it meets the tag.
- How the data model language states the versions of a type. A module
  holds one version of each type today.
- `datamodel/block/block.dm` states no version yet.

## The hash of the minimum materialised state

From 2026-12-09. Nothing is built. This is for the engine in Rust.

Stated by the user:

- `materialised.State` as the data model states it becomes a struct of an
  implementation. What the data model and the docs define is the minimum
  materialised state as a blob, and exactly how it is hashed.
- The hash scheme is the contract. The data under it can be arranged in
  any way that holds the same information, and the storage layout can
  change under a hash scheme that stays.
- The order of the work: the hash scheme, with how the data changes in
  mind. Then the shape of a snapshot. Then the layout on disk, which must
  take a change without a rewrite.
- The storage is the engine's own and not SQLite. The engine holds the
  writes of recent blocks in memory as a staged state, reads join it with
  the state on disk, and the engine merges it into the disk state at a
  cadence. Parts of a series are compacted into compressed forms as it
  grows.
- A snapshot is a list of chunks for each series of entities. A chunk
  states its scheme and holds a blob, `{chunk_scheme, blob}`, with the
  number of items and the first and last key. There can be many chunk
  schemes, one fit to an entity type, and a scheme can be added later. The
  holder sends its chunks as it stores them, without reading and encoding
  each entity.
- An index that supports a query is a layer above. It is not sent. A
  holder of a snapshot builds its own.
- The engine is in Rust. A reader in Go is written if one is wanted.
- The hashes form a small hierarchy, so that a holder can check one group
  alone, such as the deployments, or one stream alone.
- An element is an entity with the metadata of the write that made it, and
  not the entity alone.
- A redacted form of a snapshot, if there is one, is computed when it is
  sent and is not a stored form. The redacted stream is for a small
  cluster with no distributor and is not meant to scale.

Decided. Proposed by the assistant and agreed by the user:

- **The hash of a group is a set hash and not a trie.** Each element is
  hashed alone and the hash of a group is the sum of the hashes of its
  elements. A write subtracts the element it replaces and adds the one it
  makes.
- What it gives: the hash does not depend on an order, a tree shape or a
  chunk, so compaction cuts chunks as it likes. One scheme serves every
  entity type. A state root for each block costs little. A holder checks
  the chunks of a snapshot in any order.
- What it gives up: nothing proves one element of a group to a holder of a
  part of it. This follows the position of 2026-12-02 that a tree is
  needed only for a partial holder
  ([Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md)).
  The cryptography is also less usual than a tree of SHA-256.
- **Three levels.** An element. A group, which is the set hash of the
  elements of one entity type. A stream, which is a plain hash over the
  hash of each group with its type number, in the order of the numbers.
  The state is the hash of the two streams, which the seal of a block
  already states apart.
- **A plain hash above the groups, and not a sum.** A holder that checks
  one group is told the hash of each other group. With a sum, a holder
  that sends a false group can state a false sum for another group to
  make the total fit. A plain hash binds each group.
- **A group with no element is left out** of the hash of its stream, so a
  new entity type changes no root until its first write.
- **The hash of an element is over two hashes:** the hash of its metadata
  and the hash of its value. So a value can be sent as its hash, as a
  body is in the log.
- **An element is hashed as it was encoded when it was written.** Stated by
  the user. A new version of a type changes no root. The bytes of an
  element stay as they were written for as long as the element is held,
  and the engine and a client keep the decode and the encode function of
  every version that an element still has. The user accepts that cost.
- **A chunk states no version of the data model.** The version of an
  element follows from its block: the metadata of an element states the
  block of its write, and a snapshot holds a short table of the version
  each range of blocks was written under.
- **The table of versions is outside the hash.** Stated by the user. It is
  data beside the state that a holder needs to read the elements and so
  to verify.

Proposed by the assistant and not confirmed:

- **The key of an element** is the entity type, the id and the version.
- **A chunk scheme that needs one layout for its rows states it inside
  its blob.** A series ordered by id and version holds elements of many
  versions side by side, so a columnar scheme must take them.
- **The encode function of an old version is what a columnar chunk
  needs.** A holder remakes the bytes of an element from its columns and
  hashes them. Strict decoding makes those bytes exact.
- **A conversion goes one way,** from the version of the write to the
  current one, when an element is read.
- **A redacted holder can keep the state hash.** The metadata of a write
  is in the block, the event header and the mutation header, and the hash
  of a body is what the redacted log sends. Where the value of an element
  is the body of the write that made it, a redacted holder computes each
  element hash without a body and checks the state root of every block.
- **The first chunk scheme is plain:** elements in key order as they are
  encoded, compressed as one block. A columnar scheme comes when a series
  is large, and the statuses and the chunk records are the first
  candidates.

Facts that bear on it:

- `materialised.State` has no type in Go and nothing sends it. Only its
  `BlockMeta` is used: `Engine.Head()` gives it and a block frame carries
  it.
- The engine holds `state.Trees`, which is a forest of leaves in memory
  over the tables of SQLite. `pq.Snapshot` already gives one list in the
  order of type, id and version.
- `WriteMetadata` states nothing that the block and the headers of the
  write do not state.
- The versions of a deployment and the statuses are added and never
  changed. An entity of most other types is replaced by its next version
  and pruned by its delete.

Open:

- Which set hash. It need not be chosen until a root is stored. LtHash is
  the candidate, and it is not checked. Whatever is chosen adds and
  removes one element at the cost of one element, and gives a group a
  hash of fixed size.
- How a holder that starts from a snapshot checks the table of versions.
  A wrong table cannot make false bytes fit the hash, but it decides how
  true bytes are read. A holder that replays the log makes the table from
  the blocks.
- Whether an old version is ever retired. A write that restates an
  element in the current version would do it, as an ordinary write.
- How the counts of a type and the position of the block enter the hash.
  No entity gives them.
- Whether the value of every element is the body of one write. A body
  that is a patch, or a version that is restated after a rename, is not.
- The hash of a value of few possible forms can be found by trying them.
  The log sends the same hash today.
- Where `BlockMeta` is defined once `State` is gone from the data model.

## The layers of the storage

From 2026-12-09. Nothing is built. Each point ends with its standing:

- **stated**: the user stated or decided it.
- **agreed**: the assistant proposed it and the user agreed.
- **proposed**: the assistant proposed it and the user has not confirmed
  it.

### What the storage must meet

- An index that supports a query is built again from nothing at each
  start, to begin with. (stated)
- The storage implementation can be reworked or written again with little
  cost. (stated)
- The base case is one writer thread, with many tenants as well. (stated)
- The working set is held in memory. For the scale that is aimed at, what
  is held in memory may end as references alone. (stated)
- A snapshot is made without decoding an entity into its type. It is not
  the file sent as it is: the holder reads pages and puts each chunk
  together. A chunk scheme of the future may need an encode or a decode
  to send a chunk, and that depends on the scheme. (stated)
- The logical structure does not state the files on disk. (stated)
- There is no formal partition, by space or by anything else. (agreed)
- The question the user began from: whether there is one flat service, as
  `pq.Queries` is, or a storage with the queries above it. The first list
  of methods was a lookup of an entity type, an id and a version, a scan
  of an entity type, a scan of the versions of one entity, a merge of the
  staged state into the disk state, and an append of a block, with the
  staged state given to each read. (stated)

### The layers

```text
queries       decode an element, convert it, hold the indexes
read          the staged layers over the state store
state store   series, keys and chunks as blobs        log   blocks
pager         the pages of one file
```

- **Two stores under the engine, and they are separate.** The log takes a
  block and gives the blocks from a number. The state store holds the
  minimum materialised state as it was at one block. (proposed)
- **The log is the WAL of the state store.** The log is what makes a
  write durable. The state store is behind it, and a start replays the
  blocks after its position into a staged state. A merge that is lost is
  made again from the blocks, so the state store needs an atomic merge
  and no durability of its own between merges. (proposed)
- **The state store knows keys, chunks as blobs and no entity type.** The
  queries are above it: they decode an element at the version of its
  write, convert it, and hold the indexes. (proposed)
- **A chunk scheme is the one place below the queries that may know a
  type.** The store asks a scheme to find an element in a chunk, to give
  the elements of a chunk in order and to make a chunk from elements. A
  plain scheme needs no type. A columnar scheme does. (proposed)
- **An index holds keys and not elements.** A query takes the keys from
  an index and reads each element through the read interface. A cache of
  chunks under that interface keeps what is read often in memory.
  (proposed)
- **The store interface does not show the pager.** It speaks of series,
  keys and chunks and never of pages or tables. SQLite itself, with
  tables of chunk blobs, and the engine's own file are two
  implementations of it, and one can be tested against the other.
  (proposed)

The interface as a sketch, with names that are not settled (proposed):

```rust
trait Read {
    fn get(&self, key: &Key) -> Option<Element>;
    fn latest(&self, series: SeriesId, id: u64) -> Option<Element>;
    fn scan(&self, range: KeyRange) -> impl Iterator<Item = Element>;
}

trait StateStore: Read {
    fn merge(&mut self, staged: &Staged, reaches: BlockNumber);
    fn root(&self) -> Root;
    fn chunk(&self, series: SeriesId, n: usize) -> ChunkBlob;
}

trait Log {
    fn append(&mut self, block: &[u8]) -> BlockNumber;
    fn from(&self, n: BlockNumber) -> impl Iterator<Item = Block>;
}
```

`Read` is what a stack of staged layers gives as well. `merge` is atomic.
`root` gives what the header of a snapshot holds, and `chunk` gives a
chunk for a snapshot with no decode.

### The state file of a tenant

A tenant has one state file. It is a file of fixed pages, as a file of
SQLite is. The chunks are stored across the pages, and everything that
describes them is in the same file. One WAL file beside it is an option.
The base case is a file of the engine's own that uses the paging of
SQLite, and SQLite itself as the pager is not ruled out. (stated)

```text
page 0       root slot 1
page 1       root slot 2
pages ...    the chunk table of each series
pages ...    chunks
pages ...    free
```

A read goes from a root slot to the chunk table of a series, and from
there to a chunk.

- **A root slot is at a fixed offset, and there are two.** An open must
  find the root before it knows anything else. All else in the file is
  found from the root and can be at any page. (proposed)
- **A root slot holds:** a sequence number and a checksum of the slot,
  the page size and the format version, the block the state is at and the
  hash of that block, the hash of each group, the table of versions, and
  one entry for each series. The sequence number is apart from the block
  number, because a sort of a series in another order writes a new root
  at the same block. (proposed)
- **Each series has its own chunk table.** A chunk table is the list of
  the chunks of one series in the order of their first key. The entry of
  a series in the root slot states its order, where its table is and the
  hash of the table. A merge writes again the tables of the series it
  changed and no other. (agreed)
- **An entry of a chunk table holds:** the scheme, the first page and the
  page count, the length in bytes, the count of elements, the first and
  the last key, and a checksum of the blob. (proposed)
- **The chunk table of a series is a B-tree with the chunks as its
  leaves.** A table of one page is a tree of one node. A table that grows
  gains levels, and a merge writes again the nodes on the path to each
  chunk it changed. (stated)
- **A chunk is a blob over a run of pages.** The run is one extent, and
  the chunk table states it. A chain of pages, each with a link to the
  next, would make a start read every chunk to find the free pages.
  (proposed)
- **A page is the unit of allocation alone.** Nothing is changed inside a
  page, so there is no page cache of the engine and no dirty page to
  track. A page is a whole multiple of the block of the filesystem and of
  the memory page of the kernel, which is 16 KiB on Apple silicon.
  (proposed)
- **The file is written copy on write.** A page that the current root
  references is never written. SQLite writes a page in place and relies
  on its WAL, which writes each page twice for a durability that the log
  already gives. With copy on write the optional WAL file is not used.
  (agreed)
- **The free pages are not stored.** They are every page that the root
  does not reference, found at each start from the chunk tables, with no
  read of a chunk. A page that a merge frees is used again when no reader
  holds the root that the merge replaced. A page that a crash left
  unreferenced is free, and nothing cleans it up. (proposed)
- **The file grows when no free page is left** and does not shrink by
  itself. Free pages at its end can be cut off. The rest comes back when
  the live chunks are copied to a new file, which is the same work as a
  sort of a series in another order or a change of scheme. (proposed)
- **The file is read with `pread` and written with `pwrite`.** It is not
  mapped into memory: an I/O error of a mapped file is a signal and not a
  returned error, and the engine caches chunks and not pages. (agreed)

The filesystem holds the length of the file and where its blocks are on
the device. All else is in the root.

### A merge

- **The staged state is held in the process.** It is not written to the
  file without a sync and read back through the file cache of the kernel.
  The unit written is a whole chunk and a change is one element, so a
  write of each change to the file writes a whole chunk again for each
  block. (agreed)
- **A merge is four steps.** (agreed)

  1. Write the new chunks and the new chunk tables to free pages.
  2. Sync.
  3. Write the new root to the slot that does not hold the current root.
  4. Sync.

- **The switch of the root is atomic because the current slot is never
  written.** A slot that was half written fails its checksum, and an open
  takes the valid slot with the higher sequence number. (agreed)

  | A crash | The open takes |
  |---|---|
  | In step 1 or 2 | The old root. The new chunks are referenced by nothing and are free |
  | In step 3 or 4, and none or part of the new root is on the device | The old root |
  | In step 3 or 4, and all of the new root is on the device | The new root. Its chunks were synced in step 2 |
  | After step 4 | The new root |

- **The older slot is not a backup.** The next merge may write over pages
  that it references. If the current root is found damaged, the state
  store is made again from the log. (proposed)
- **A merge states the block it reaches.** The hashes of the groups move
  with each block, from the elements a block adds and removes, and a
  merge writes them in the root. (proposed)
- **A removed element is a mark in the staged state alone.** No mark of a
  removal is stored or sent. (proposed)
- **The state store syncs twice for a merge and at no other time.** What
  a merge costs is the chunks it writes again, so fewer merges cost less.
  A merge with no sync, which moves the root in memory alone, can be
  added later to bound the staged state. (proposed)

### Readers

- **A reader takes a view that never changes under it.** The writes of a
  finished block are a layer that is not changed again. The writer
  publishes the root with the list of layers in one atomic swap for each
  block, and a reader reads through the layers and then the file. Layers
  are folded together in memory. (agreed)
- **One read interface, which the state store gives and a stack of layers
  gives.** The writes of an operation, the writes of the block that is
  being made and the blocks not yet merged are layers one over the other.
  A law check and a query take anything that reads. (proposed)
- **The reads are three:** an element by its whole key, the latest
  version of an id, and a scan of a range of keys. A scan of a type and a
  scan of the versions of one id are ranges. (proposed)
- **Threads read the file with no lock.** `pread` takes its offset, so
  many threads read through one descriptor. A reader reads pages that its
  root references and the writer writes free pages, so the two never
  meet. The cache of chunks is the one structure that readers share and
  change. (proposed)
- **A reader holds a reference to its root.** The pages a merge frees
  come back to the writer when the last reference to the older root is
  dropped. The one long reader is the sender of a snapshot, and it has a
  time limit. (proposed)
- **A snapshot is of the block of the last merge.** A holder follows the
  log from the next block. The staged state is never sent. The header of
  a snapshot is what the root holds: the block, the hash of each group,
  the table of versions, and the chunks of each series with their scheme,
  count and first and last key. (proposed)

### Chunks

- **The chunks of a series do not overlap.** (agreed)
- **No chunk in the file is open.** Every chunk in the file is complete
  and is not changed. The staged state is what a write is added to. A
  merge writes again each chunk that a staged element falls in. Elements
  after the last key go to the last chunk, which is written again while
  it is under the target size, and then to a new chunk. A chunk over the
  largest size is split, and a chunk that a prune left small is joined
  with the next. (agreed)
- **Compaction is not decided.** The user puts it off, because
  compression needs more thought. (stated) The assistant proposed no
  compaction in the background: small chunks appended and merged later
  would overlap, because a new version of an old id falls in the middle
  of a series, and a pass apart from the merge is for a sort in another
  order, a change of scheme or a smaller file. (proposed)
- **Where a chunk begins and ends is outside the hash.** A split, a join
  or another target size changes no root, and two holders of one state
  can hold it in different chunks. The target size is one setting. A
  first value is between 64 and 256 KiB, to be measured. (proposed)
- **The chunk scheme is a numbered enum of the data model.** A reader
  refuses a scheme it does not know. A changed layout is a new case and
  not a version beside the scheme, and so is a compressed form. The
  scheme names the layout and the series gives the entity type.
  (agreed)
- **A chunk in the file has no header.** What describes it is its entry
  in the chunk table, and every byte of the blob is of the scheme. In a
  snapshot a chunk is a message of the data model with the same fields
  and the blob, which the sender makes from the entry and the bytes with
  no decode. (proposed)
- **The checksum of a chunk is for a damaged page** and is apart from the
  hash of the state. The root holds the hash of each chunk table, and a
  table holds the checksum of each chunk. (proposed)

### Series and their order

- **A series can be sorted again in another order later.** The user adds
  that the order could be part of the chunk scheme. (agreed)
- **The order of a series is a property of the series.** It is outside
  the hash and apart from the key of an element, so a sort in another
  order changes no root. It is stated for a series and not for a chunk:
  the chunks of a series are found by their first key, which needs one
  order for all of them. A chunk scheme orders the inside of its blob as
  it likes. (proposed)
- **Every series starts in the order of id then version.** The space of
  an entity is fixed for life, so an index from a space to its ids serves
  a scan of one space, and a series can later take the space as the first
  part of its order. (proposed)
- **Whether a series is split into the current elements and the history
  is not decided,** and neither is the order of the history. The decision
  is put off. (stated)
- What was said of the split before it was put off. A group of the hash
  can be stored as more than one series, and a move of an element between
  two series changes no root. A merge writes each element once, so the
  one element that moves for an id is the version that was current at the
  merge before. The cost the split adds is one write of the current
  series for each merge. The insert of the old version in the history, in
  the order of id then version, costs the same with the split and without
  it. A history in the order of the writes makes a move an append, and
  then needs a stored index to read an old version by its id. (proposed)

### Many tenants on one machine

- **Each tenant keeps its own files.** A log for all the tenants of a
  machine is not needed to sync them together. (proposed)
- **The syncs of many tenants are issued together.** The blocks of a few
  milliseconds are written to the log of each tenant, and one thread
  submits the syncs of those files through `io_uring`. The filesystem
  commits its journal once and the drive flushes once. A write is
  acknowledged after the sync of its own file. A loop that syncs one file
  after another gains nothing, because each call waits for its own flush.
  (agreed)
- **A log file is given its size ahead,** so that an append changes no
  length and a sync has no metadata to write. (proposed)
- **The log sets the load and not the state store.** A merge a minute
  for each of 1,000 tenants is about 33 syncs a second. A block a second
  for each of 1,000 tenants is 1,000 syncs a second. (proposed)

Syncs one after another, by the drive. The figures are from memory and
not measured. `fio` with `--fsync=1` measures a machine.

| Storage | One sync | Syncs a second |
|---|---|---|
| NVMe of a data centre, with protection from power loss | 20 to 100 µs | 10,000 and more |
| Network disk of a cloud | 0.5 to 2 ms | 500 to 2,000, within the IOPS that are paid for |
| NVMe or SATA SSD of a desktop | 1 to 10 ms | 100 to 1,000 |
| Spinning disk | 8 to 15 ms | About 100 |

### Under discussion: the tree, and a history that is appended

Not settled. From the last rounds of 2026-12-09.

The pieces of the state file are defined as types in the module `storage`
of the data model (`datamodel/storage/state_file.dm` and
`chunk_table.dm`), written on 2026-12-09 on the user's request: the root
slot and the root, a series, the nodes of a chunk table, the entry of a
chunk, the scheme enum and the blob of the scheme `Plain`. They follow the
user's later design below, with the tree in the order of the append. Where
this note and those files differ, the files are the later.

Chosen by the assistant in those files, not confirmed:

- The root holds the `BlockMeta` of the materialised module, with its
  seal, as the block the state is at.
- The key of an element is the entity id and the version, as the header
  of a mutation states them.
- An entry states the length of its blob in bytes, and not the end byte
  of its last page.
- An entry states no set of ids. The user left that to be decided.
- The blob of `Plain` is a list of elements as the data model encodes it,
  with no table of offsets, so a read of one element scans the chunk.
- A hash is 32 bytes and its function is not chosen. The set hash of a
  group is bytes of no stated length.
- A change to an entry of an old chunk writes again the path of nodes to
  it. A list of pages with a link from each to the one before would write
  again every page after the one that changed, so the table is a tree and
  not a list.
- Not defined: the form of a chunk in a snapshot, the log file, and where
  the state that the elements do not give, such as the pruned counts, is
  kept.

The tree, as the user described it (stated):

```text
root slot
  -> root node of a series
    -> inner nodes, when the tree has more than one level
      -> chunk entry: first and last key, count, scheme,
                      the pages of the blob, the end byte of the last page
        -> blob pages
```

A change of a chunk copies the path of nodes from the chunk to the root.

- **A chunk entry lists the pages of its blob,** as runs of a first page
  and a count. It is one run when a run is free and a list of single
  pages at worst. This takes the place of the one extent above, which
  needs a free run of the right length for each chunk that is written
  again and so fragments the file. The free pages are still found from
  the entries alone. (proposed, from the list of pages the user described)
- **There are two kinds of page.** A node page is one node of a tree,
  with a structure the store reads. A blob page is bytes of a chunk, and
  the store does not read it. A blob is one run of bytes over its pages,
  so a chunk is written again whole and not page by page. The page as
  the unit of allocation alone is true of a blob page. (proposed)
- **A table of one page is a tree of one node,** so the node format is
  that of the B-tree from the start. (proposed)
- **A node is copied in memory and written once for a merge,** however
  many of its chunks changed. (proposed)
- **The entry of a chunk is its header.** It also holds a checksum of the
  blob. A scheme may keep a structure of its own inside the blob.
  (proposed)

The user's observation: a new version of a deployment falls anywhere in a
series ordered by id then version, so many chunks are written again. The
user wants to plan for compression, and gave two ideas (stated):

- Chunks that are sorted inside and not across chunks, so that a write is
  always an append to a later chunk and an old chunk is compressed once.
  This likely needs the split into the current elements and the history
  from the start. A move to the history is an append. A history chunk is
  sorted and compressed heavily, and is processed again for a prune alone.
- An encoding inside a chunk that compresses the run of the versions of
  one deployment, the latest left out.

What the assistant proposed from them (proposed):

- **The two ideas are one design.** Each entity type has a live series
  and a history series. The live series holds the latest version of each
  entity that has not ended (not deleted, not final), in the order of id
  then version, in small chunks that are written again and compressed
  lightly or not at all. The history series holds every other element.
- **The history series is in the order of the append.** Its chunks do
  not overlap in that order, so the rule that the chunks of a series do
  not overlap stands. Its last chunk is written again until it reaches
  the target size. It is then sealed: sorted inside by id then version
  and compressed heavily. The sort inside is the business of the scheme.
- **An element moves to the history once and never comes back.** A newer
  version takes its place, or its entity ends. So a sealed chunk is
  written again for a prune alone, and a prune by age removes whole
  chunks.
- **A read of an old version by its id needs to know which chunks hold
  the id.** The entry of a sealed chunk holds the set of its ids. A start
  reads the entries, and no blob, to build the index from an id to its
  chunks.
- **What is in memory does not follow the series.** A version that an
  instance still pins is in the history series on disk and in the working
  set in memory.
- **A snapshot of the live series alone is the state a holder needs that
  does not want the history.** A hash of the live elements apart from the
  hash of the history would let it be verified. Not worked out.
- **Compression is of the bytes of a chunk and decodes no entity.** A
  sort by id then version puts the versions of one entity side by side,
  and zstd finds what they share, so a custom encoding of runs is not
  needed to begin with. A zstd dictionary for each entity type helps
  small chunks most. A columnar scheme for statuses is a later case of
  the scheme enum.

| | One sorted series | Live and history | LSM with levels |
|---|---|---|---|
| A write of a new version | Writes again the chunk of its id | Writes again a small live chunk and appends to the history | Appends |
| Compression | Light, since a chunk is written again often | Heavy for the history, once | Heavy at each level, again at each compaction |
| A read of an old version by id | The tree | The index of ids, then one sealed chunk | Several levels |
| A prune | Writes again the chunk | Removes whole old chunks, or writes one again | A mark, then compaction |
| Work in the background | None | The seal of a chunk | Compaction |

The user's later design, which takes the place of the live and history
series above (stated):

- The storage gives no order across the chunks of a series, and no one
  scheme. Each chunk states its scheme, and may carry facts such as its
  first and last key or the set of its ids. Which facts is to be decided.
- The set of schemes is fixed, and the query planner knows each. The
  planner works out which chunks a query can leave out and which it must
  read.
- Writes are appended as chunks. Older chunks are compacted, compressed
  and sealed at a slower pace.
- The live elements could be a chunk of their own, or a flag on the entry
  of a chunk that holds a live element.
- Every version of a secret and of a config counts in the reconciliation
  state. They are a special case. The Go engine counts a version of a
  value as pinned when a reconciling deployment version names it, which
  differs.

- A secret, a plain value and an asset are in the working set in memory
  without their content, since no rule depends on the content. Every
  version of each counts in the reconciliation state.
- The design needs no formal split into live and history. A split is a
  small set of chunks that carry the live flag and hold live elements
  alone.
- The discussion was of deployments, and the user had pictured each
  entity type with storage rules of its own. The design is general
  enough to serve every type.

With it, the rule that the chunks of a series do not overlap no longer
holds, and the tree of a series is in the order of the append.

Checked on 2026-12-09 against the data model and the Go engine:

- No law of `Secret`, `PlainValue` or `Asset` reads the content (`sealed`,
  `value`). The laws read `space_id`, `fs.key` and `fs.directory_id`: the
  space is fixed, a key is unique among its siblings, and a directory is
  in the space. So what is held in memory for one is its id, its latest
  version, its space, its key and its directory, and not the id and the
  version alone.
- Three pathways of the engine read the content of one version at a
  write. A write of the cluster settings that names a plain value reads
  its value (`plainValueAt`). A write of the placement of a secret takes
  the sealed value that the state holds. A move to another space seals
  the clone again from it. Each is a read of one element by its key,
  which the store serves, and none needs the content in memory.
- The node projection needs the content of the versions a node is given.
  It is built by the node publisher and is apart from the working set of
  the engine.

- **No unordered chunk is written.** The log and the staged state are the
  unordered tier. A merge writes its elements as a sorted chunk with its
  key range and the set of its ids, and writes no older chunk again.
  (agreed)
- A query is right with no facts on a chunk, and the facts only let it
  leave chunks out. (proposed)
- A start reads the flagged chunks and takes the highest version of each
  id. The compactor gathers the live elements, or a start slows as
  flagged chunks hold fewer of them. (proposed)
- A prune writes the chunk again. The other way is a mark of the removed
  elements on the entry, which a snapshot then carries. (proposed)

Facts on compression, from memory and not measured: zstd decompresses at
1 to 2 GB a second for one core at any level and LZ4 at 2 to 5 GB. zstd
compresses at 300 to 500 MB a second at levels 1 to 3 and at 3 to 10 MB
at level 19. Compressed data wins when it comes from a disk or a network,
which are slower than the decompression. Uncompressed data wins for a
read of one element that is already in memory, since a read from a
compressed chunk decompresses the whole chunk.

### Facts that bear on it

- Most lookups of `pq` take an id alone and want the current version.
- Two queries of `pq` filter by space, for assets and for values. The
  scope of a viewer by space is taken from the forest in memory, and it
  is the one read by space: the first frame of a browser stream and a
  change of scope.
- A leaf of the forest holds the whole entity with its write metadata, as
  encoded bytes, and not a reference. The forest holds the view state.
- The reconciliation state is not held as a set
  ([api.md](../engineering/api.md)). The node projection tree, which is
  derived from it, is held in memory by the node publisher. The scheduler
  reads the tables.
- Kubernetes holds every current object in the memory of its API server
  (the watch cache), and GKE at 65,000 nodes replaced etcd with a store
  on Spanner and moved more reads into that memory. Kubernetes keeps no
  history of an object. Read on 2026-12-09 from the posts of Google and
  Kubernetes; no figure for the memory was found.
- Every read of all the deployments is of the whole cluster: the
  scheduler, the node projection, an eviction, the export and the start
  of the engine. The one handler that lists by space filters the whole
  list.
- An id rises, so a new entity in the order of id lands at the end of its
  series. With the space first it lands at the end of the range of its
  space.
- The kernel caches a file in pages at fixed offsets, whatever the format
  of the file. A write that covers part of a page reads the page first. A
  write of whole pages at their offsets does not.
- A `write` that returned survives a crash of the process and not a loss
  of power. A `fsync` that returned survives both. The kernel writes
  dirty pages after about 30 seconds on Linux, with no bound that can be
  relied on, in no order, and with no report of a failure. macOS needs
  `F_FULLFSYNC` to flush the drive.
- The flush of a drive is of the whole drive. Syncs that wait at the same
  time share one commit of the journal and one flush.
- LMDB writes copy on write with two meta pages and maps its file into
  memory. Its free list is intricate because its readers are other
  processes and because the list is stored in the tree it manages.
  Neither holds here.

### Open

- Whether the first pager is SQLite itself, under tables of chunk blobs,
  or the engine's own from the start.
- The split of a series into the current elements and the history, and
  the order of the history. Put off by the user.
- The target size of a chunk.
- Compaction and compression. Put off by the user.
- Whether a cluster with no activity writes a block, which sets the load
  of the log with many tenants. Not checked.
- How many syncs a second the drive of a shared machine gives. Not
  measured.

## The view state and the reconciliation state

From 2026-12-09. Built on 2026-12-09, in the Go engine, and released in
v0.0.651.
[api.md](../engineering/api.md#state-trees) describes it.

Stated by the user:

- The inspector of a deployment reads one endpoint for the statuses and
  the history, which is the history endpoint.
- The boundary of the view state and the boundary of the reconciliation
  state could be closer. That they differ is a rough edge.
- Whether the last status of a finalised instance must stay in the view
  state is in question.
- A finalised instance whose node confirmed the stop could be told apart
  from one whose node went away before it confirmed.

Facts that bear on it:

- A stop of a deployment sets each instance that wants to run to
  `TERMINATE`. The node stops the runner and reports a status of
  `STOPPED` or `NO_DEPLOYMENT`, and the scheduler then sets `FINALIZED`.
  A pending instance goes to `FINALIZED` at once. A draining instance
  goes to `TERMINATE` at its deadline.
- Nothing ends a `TERMINATE` that the node does not confirm. A node that
  is disconnected keeps the instance at `TERMINATE`, and the instance
  keeps its share of the node's capacity.
- An eviction of a node sets every instance on it that is not final to
  `FINALIZED`, with a closing status that states nothing but its time.
- So `FINALIZED` has three meanings: the node confirmed the stop, the
  instance was never placed, and the node was evicted. A reader tells
  them apart by the status alone: none at all, or an empty one.
- The view state keeps the newest final instance of each ordinal that has
  no instance that is not final, with its latest status, until a newer
  instance of the ordinal or the delete of the deployment. The inspector
  of a deployment shows it: the node, the final status, the version and
  the restart count.
- No projection of a node holds a final instance or a pending one.

- `PostV1DeploymentsHistory` gives every version of a deployment, every
  instance it had and every status of each, with no limit. The inspector,
  the run report and the Logs page call it.

Decided. Proposed by the assistant and agreed by the user:

- **A final instance leaves the view state.** The view state of a
  deployment is then its current version, its instances that are not
  final, the versions they pin and their latest statuses. The inspector
  reads the last instance of a stopped deployment when it opens. The rule
  of the newest final instance of each ordinal, and the marks that hold
  it, go.
- **The two boundaries then differ by the pending instances alone,** for
  instances and statuses.
- **How an instance ended is a field of the instance and not a second
  final state.** The target states what a placement should do, and
  `FINALIZED` stays the one final target. The field states one of three:
  the node confirmed, never placed, the node was evicted.

- **The field is an enum, `Instance.ending`,** with a value law as
  `pending_resource` has: it is present exactly when the state is
  `Finalized`. Each of the three writes that finalise an instance states
  its case.
- **The history endpoint serves the inspector as it is.**

Stated by the user:

- An instance that was final before the field states `Confirmed`.

Chosen by the assistant while building, not confirmed:

- **No step of the storage format.** The open adds the column `ending`
  and removes the column `scheduled_instances.in_view`. A release up to
  v0.0.650 does not start on a database that the new one opened. The
  other way is format 8 with a conversion.
- **The reducer writes `Confirmed` for a write that finalises with no
  ending.** So a restore from the blocks of an older release gives the
  same rows as the open of its database.
- **A pending instance that an eviction finalises states `NeverPlaced`,**
  and not `NodeEvicted`. The eviction also clears its `pending_resource`,
  which it left before.
- **The value law is not checked in Go.** The law of `pending_resource` is
  not either. The scheduler and the eviction are the only writers of an
  instance.
- **The row of a stopped deployment shows no version, restart count or
  prepare state.** They were those of its last instance. The inspector
  shows them under Last instances.
- **The closing status of an eviction stays.**

Not checked:

- The end to end suite on the VMs was not run.

Open:

- A bound on the history endpoint. The inspector takes the whole history
  of a deployment to show one instance.
- Whether the closing status of an eviction stays, now that the ending
  states what it stated.

## Proposed and not confirmed

Proposed by the assistant in the discussion. None was confirmed.

- **Two primitives.** The engine keeps `Subscribe` for the two views of the
  state and gains one primitive for the log: the blocks after a block
  number, with a function that projects each block. The redacted stream is
  that primitive with a projection for the node. A follower of the log that
  falls behind reads from disk and is not dropped.
- **The request.** It states the block the caller holds (0 for none), the
  seal of that block, and the streams it wants. A verifier consumes core
  alone and a standby both streams.
- **A part is a backup file.** The blob of a part is a file of blocks as
  [backup.md](../engineering/backup.md) describes it, so the stream, the
  bucket and the restore share one reader. A part may begin before the block
  asked for, and the caller drops what it holds.
- **A part by reference.** A part states a location in place of a blob, so
  the catalogue and the stream share one type.
- **`compression` is an enum**: none or gzip.
- **The catalogue lists closed files alone.** The last file of the bucket is
  written again as it grows, and compaction deletes files. A caller that
  finds a file gone uses the log stream, which always answers.
- **What an entry states.** The seal at the last block of a block file, and
  the SHA-256 of a snapshot.
- **The catalogue is a fact of the holder that answers** and not an entity
  of the state.
- **The name.** These are block files. A chunk is a log or metrics chunk
  record ([chunk-archive.md](../engineering/chunk-archive.md)).

## Facts that bear on it

- A closed block file exists in the bucket alone. The log of the primary is
  rows of SQLite, and the replicator removes its file after the upload.
- The replicator holds the list of the files in the bucket
  (`backup/descriptor.go`): the key, the first and last block, the size and
  whether the file is compressed.
- The chunk archive gives a node a presigned URL to upload to
  ([chunk-archive.md](../engineering/chunk-archive.md)).
- A snapshot is trusted and not checked until a seal holds a state root. A
  standby can start from a snapshot. A verifier starts from block 1.
- `MutationHeader` holds no space, so a node cannot tell from a header which
  bodies it must hold.

## Open

- Which identity may call each endpoint. The bucket holds whole blocks, so a
  holder of the redacted stream is given no location in it.
- Whether a node on the redacted stream still takes the node projection
  stream, or builds its projection from the bodies it holds.
- Who makes a snapshot, when, and how long it is kept. A holder that prunes
  its log keeps the blocks after its oldest snapshot.
- Whether the primary serves a closed block file from the bucket, or
  compresses the rows of its own log for each caller.
