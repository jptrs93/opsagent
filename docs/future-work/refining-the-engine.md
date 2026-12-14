# Refining the engine

The Go service runs the [state engine](../engineering/api.md#state-trees)
on SQLite. [MatDB](../../rust/crates/matstate), the Rust database, implements the
page store, writes, queries, indexes, compaction and recovery.
[Replay](../../rust/db/replay) exercises it with block logs. The Rust
[tenant engine](../../rust/crates/engine/README.md) uses MatDB directly on
the same thread for authored writes, internal operations, replay and
committed reads. The [projection crate](../../rust/crates/projection)
builds disposable forests on that thread.
MatDB and the data model share a [binary codec](../../rust/crates/codec).
MatDB has no dependency on the tenant model.

- [Storage and writes](#the-layers-of-the-storage)
- [From an open block to committed state](#from-an-open-block-to-committed-state)
- [Queries, indexes and compaction](#series-query-indexes)
- [Tenant data and retention](#tenant-data-and-retention)
- [State hashes and snapshots](#the-hash-of-the-minimum-materialised-state)
- [Streams and distribution](#the-four-forms)
- [Entity laws and encoding](#an-engine-in-rust-and-the-generated-data-model)
- [View and reconciliation state](#the-view-state-and-the-reconciliation-state)
- [Work on performance and scale](#performance-and-scale)

## The layers of the storage

A tenant has one copy-on-write state file. The writer batches changes
across series. The storage layer understands record numbers, fixed-length
keys, bytes and chunk schemes. The caller owns the meaning of the keys,
values and facts. There is no required partition by space.

| Layer | Responsibility |
|---|---|
| [Database](../../rust/crates/matstate/src/database.rs) | Owns `MatState` and the configured indexes. Coordinates writes, compaction, sync and full-series scans. |
| [MatState](../../rust/crates/matstate/src/state.rs) | Holds the file, committed metadata, page allocator, active queries and progress since the last sync. |
| [Series](../../rust/crates/matstate/src/series.rs) | Locates chunks through the series root and a map from first record numbers to pages of sealed roots. |
| [Chunk readers](../../rust/crates/matstate/src/query.rs) and [write-ordered writer](../../rust/crates/matstate/src/write_ordered.rs) | Read selected records and turn appends or compaction output into data pages and chunk roots. |
| [Page buffer](state-file-page-buffer.md) | Owns reusable allocations, immutable cached metadata and private write slots. Resolves page references and writes runs of pages. |

### The state file of a tenant

The engine reads and writes format 5 only. `Database::create` and
`Database::open` take the page size and a table of `SeriesSpec` values.
Each entry gives a series ID and key length. Open checks the stored series
against the table. A configured series gets its root on its first write
and keeps it when empty, preserving its facts and next record number.

Pages 0 and 1 are alternate root slots. Each slot names source series
by `(id, page)` and lists query index root pages separately. A series root
holds its open chunk and references to sealed chunk roots, directly or
through chunk index pages. The [chunk index editor](../../rust/crates/matstate/src/chunk_index.rs)
reuses unchanged subtrees. The engine rebuilds the free page bitmap from
reachable pages at open.

### The pages, defined by hand

The [page views](../../rust/crates/matstate/src/pages) define the byte layouts.
Each view documents its offsets beside the code and tests. Metadata stays
in that representation in memory. See [the page buffer](state-file-page-buffer.md)
for capacities, slot references, allocation, checksums and recovery.

The [write-ordered scheme](../../rust/crates/matstate/src/pages/write_ordered_data.rs)
is the only scheme implemented. It appends length-prefixed records in
record number order. The open chunk keeps the newest bytes inline in
the series root. Only the last external data page can be partially full.
The next spill fills its gap by copy-on-write before adding further pages.
A record can span pages. The scheme records where the first record starts
on each page and keeps per-page record numbers in the chunk metadata for
lookup.

Sealing packs variable-length chunk roots together. New pages of roots
normally fill to half capacity to leave room for dead numbers. Repacking
an existing page can use the whole page. On overflow the writer balances
the replacement pages by encoded root size, preserving record order.

When a page of sealed roots shrinks, the writer merges it with a
neighbour if their roots together use at most 75% of one page's usable
space. Compatible sibling chunk index pages use the same threshold for
their references. Parents absorb trailing children when the references
fit in order. These changes happen in the same write and move only
metadata. The data pages stay in place.

An oversized record can occupy a sealed chunk larger than the open
chunk's 32-page limit, provided the chunk root and its page list fit
on a page.

### One batch per series

[Write::apply](../../rust/crates/matstate/src/write.rs) takes all the changes
to one series together. A key has exactly one operation in the batch.

| Operation | Required state | Effect |
|---|---|---|
| Add | Key absent | Append the new record. |
| Prune | Key present | Remove the old record from live reads. |
| Patch | Key present | Prune the old record and append the full replacement under the same key. |

The tenant engine adds one key per entity version, including the version
of a delete. Multiple updates of one entity in a block produce multiple
keys. Other MatDB callers can also use prunes and patches. The write
retains the removed records and returns a borrowed `Removed` with the
pruned and replaced records in their respective input orders.

The store assigns numbers per series starting at 1. The record body is
a varint number, the fixed-length key and opaque value bytes. A patch
currently gets a new number. A number identifies a stored record and
is independent of the entity version and log position. Compaction
preserves the numbers of surviving records.

A prune normally changes only metadata. The chunk root lists dead
numbers in ascending order and counts their encoded bytes, including
length prefixes. The writer has the old records for prunes and patches,
so updating the count needs no extra read. The writer drops a fully
dead chunk. Overflow of the open dead list can seal the chunk.
If a sealed root grows, the writer can move roots to another page.
If one root cannot fit by itself, the writer compacts the surviving
records. Pruning does not erase old bytes from the file.

### Commit, sync and readers

- `begin_write` stages changes privately. Dropping the write discards
  them. `commit` prepares all affected series, assigns file pages and
  writes data before publishing metadata and index changes in memory.
- Several commits can share one `sync`. It writes the latest metadata
  and the alternate root slot. The root sequence counts commits,
  independently of the block number. Compaction can advance it at the
  same block. See [sync and recovery](state-file-page-buffer.md#sync-and-recovery).
- A synchronous scan borrows the database. For reads spanning commits,
  `MatState::init_query` selects immutable chunk readers and returns a
  `QueryMark`. Call `finish_query` after the last read. A retired source
  page waits for both durable publication and the readers that can
  still reach it. A reader on another thread returns its mark to the
  state owner for completion.

### From an open block to committed state

The Rust engine makes **one MatDB commit per accepted tenant block**.
Only the open block needs an entity delta. Between syncs, MatDB's
committed pages and indexes hold the accepted state. There is no
separate pool of accepted entity changes to consult on reads.

1. The tenant's single writer builds a typed delta for the open block.
   Each operation sees committed state plus earlier changes in that
   block. The block borrows the engine exclusively. MatDB readers that
   already hold a snapshot keep their committed views.
2. The engine computes both stream heads. The caller's `BlockLog` signs
   the proposal and durably appends the block, including any replication
   needed for acceptance.
3. The engine issues one MatDB write covering every affected series.
   The same commit records the applied block and stream heads in the
   file facts and updates the committed indexes.
4. The engine returns the accepted block to the caller for publication.
   The next block starts from that committed state. Publication can
   precede a MatDB sync.

The caller can share one MatDB sync across many commits and run data
compaction just before that sync. The production interval remains open.
Balance replay time and space held by retired pages against sync cost.
[Buffering data pages](state-file-page-buffer.md#deferred-data-page-writes)
is a later optimisation internal to MatDB.

The [tenant log](event-log-storage.md#state-store) provides durability.
If materialisation fails after log acceptance, stop advancing the tenant
and recover from the log. Between syncs, the newer MatDB root exists
only in memory. A crash during sync can leave either root valid. On
open, replay blocks after the position in the selected root. A lost
file can be rebuilt from a verified snapshot and subsequent blocks.
[Recovery](../../rust/crates/engine/src/replay.rs) can start from a new
file or check the log entry at the durable head before applying the
suffix. Divergence stops recovery. Replacing a leader whose state has
advanced past a fork still needs an operational procedure.

## Series query indexes

### Queries and compaction

`Database::create` and `Database::open` build a standard in-memory
`KeyIndex` for each configured series. The only direct database query is
a full scan of live records, delivered one chunk at a time. An index owns
the plan for each more selective query and can use the full `MatState`.

```rust
let keys = &db.indexes[&series];
let exact = keys.get(&db.state, &key)?;
let newest = keys.last(&db.state, &entity_id.to_be_bytes())?;
let history = keys.prefix(&db.state, &entity_id.to_be_bytes())?;
```

`last` selects the greatest matching key. In replay that selects the
newest version because versions use big-endian encoding. `prefix` returns
records in record number order. `range` reads an inclusive range of
record numbers. `find` iterates matching keys and numbers in key order.

Applications can pass a struct with named indexes to `create_with_indexes`
or `open_with_indexes`. The [Indexes trait](../../rust/crates/matstate/src/index.rs)
enumerates the instances for maintenance and identifies the standard key
index for each series that has one. Without one, a write scans the series
once per nonempty batch to resolve removals and check new keys.

The [Index trait](../../rust/crates/matstate/src/index.rs) covers maintenance.
Concrete indexes expose their own query methods.

- `open` loads or rebuilds the index. The standard index scans live
  records and builds an ordered set of keys with record numbers.
- After a commit that changes records, MatDB calls `apply` once per
  index with the whole write. The batch groups resolved adds, prunes,
  replacements and previous values by series in series ID order.
- `compact` receives the affected series and the old and new chunks.
  Every index receives each committed compaction, including forced
  rewrites during a write. The default implementation does nothing.

The caller schedules [data compaction](../../rust/crates/matstate/src/compaction.rs)
separately. Each call to `Database::compact` gives the strategy every
stored series in turn. The strategy can check the series root before
calling `SeriesView::chunks()` to get the chunks in record order,
including the open chunk if present. Only that call walks the chunk
roots. The strategy selects disjoint runs of adjacent chunks. The
writer preserves live record numbers and writes each run in write
order. All selected runs share one commit. An empty plan makes no commit.

Reuse one `DeadShare` instance per open database. It assesses each
series in full the first time it sees it. By default it reassesses
after 20 more removals outside that series' open chunk. Set
`minimum_new_prunes` to zero to assess every time.

The cumulative count is `next_number - 1 - live_records - open_dead_count`.
It includes records replaced by patches and records already reclaimed
by compaction. Removals in the open chunk start counting when it seals
or is dropped. The strategy remembers the count in memory after each
assessment, even when it selects no runs. Until the threshold is reached,
merges of newly appended chunks also wait.

`DeadShare` plans from cached root metadata. It leaves the open chunk
alone and combines sealed chunks from oldest to newest.

- A chunk with at least 50% dead bytes qualifies on its own. A run that
  includes such a chunk can take neighbours up to one full chunk of
  live bytes.
- Other neighbours can merge if their live bytes together fit within
  75% of a full chunk.

All three percentages are configurable. The standard replay harness
syncs each write and runs this strategy just before sync when given
`--compact`. Callers can also supply their own runs with
`begin_compaction`, `run` and `commit`.

### Recovery and persistence of query indexes

Every index must be rebuildable from the live records of its sources.
An index that persists through source record number N can recover from
that snapshot plus live additions above N only while that produces the
same result as rebuilding from scratch.

An index requests persistence at the next sync when this condition
would fail. It can also checkpoint to bound replay cost. For example,
an exact key index saved through record 100 must checkpoint after a
prune of record 80. A prune of record 120 alone needs no checkpoint.
A patch follows the same rule for the record it removes. A change to
the chunk layout can also require a checkpoint for an index that relies
on that layout. There is no separate prune sequence or flush per prune.

`Index::checkpoint` supplies the index ID and root facts at sync.
The same root slot publishes source and requested index updates.
`Index::synced` runs only after successful sync. An index that supplied
a checkpoint can then advance its durable position and clear its request.

An in-memory index has no root on disk. Persisted index IDs have their
own namespace. The `query_index_series` list beside `series` holds only
page numbers. Each referenced root stores its ID in the final four
bytes of its facts. Indexes can be dropped and recreated independently
of their sources.

### Further work on indexes and chunk schemes

- Support index snapshots larger than root facts. Decide when the key
  index should persist, how to store the covered source position and
  whether sealed chunks should carry keys for faster startup. The open
  chunk can remain indexed in memory.
- Add compacted schemes suited to their queries. Options include sorting
  by deployment ID and version, compressing related versions together,
  or storing status history in columns. Decide how a series or write
  selects a scheme, which key ranges or ID sets a chunk should advertise,
  and how to represent ranges for schemes without record number order.
  The current lookup code relies on write-ordered chunks.
- Plan for overlapping key ranges across schemes. A space index could
  retain space-to-deployment membership across the series, map deployments
  to record numbers in the append tail, and search compacted chunks by
  deployment ID. It would merge the results itself. There is no required
  split into separate current and history series.
- Decide whether a current-state index holds values or references, and
  whether to cluster current records for faster startup.
- Define a general chunk editing interface for custom compaction beyond
  the current choice of runs. Decide target sizes, compression, work
  budgets, scheduling around sync and whether to support a whole-file
  rewrite for reclaiming space. Compare compression per type, including
  zstd dictionaries, with the cost of decompressing for a single lookup.

## Tenant data and retention

[State content](../../datamodel/storage/state_content.dm) describes the
tenant's facts and records. [Replay](../../rust/db/replay/src/entity.rs)
uses a series per entity type. Series IDs follow entity type tags.
The normal key is the 8-byte entity ID followed by the 4-byte version,
both big-endian. Each version is an add. A soft delete records a version
without a value. Retention separately decides when to prune.

The record value contains the metadata of the write and the entity bytes.
The stream write sequence stays in the metadata. File facts carry the last
block and a table of data model versions. Replay currently leaves the
version table empty. Series facts carry the group hash, next entity ID
where applicable, and pruned entity and version counts.

[Replay retention](../../rust/db/replay/src/retention.rs) uses simulated
time. A newer version starts the retention period for the one it replaces.
A delete can also expire. Replay combines due prunes with the adds of
the same write and skips records already expired within that batch.
This is a benchmark policy. Production rules still need to account for
entity type, pinned versions, deletion and status history.

### Remaining data work

- Migrate historical logs that reuse an entity ID and version. The
  flippingcopilot sample contains duplicate version 1 keys for asset
  IDs 76–79. Replay appends an 8-byte position to keys in affected
  series. Correcting the log changes the chain from the first affected
  block. Check the other logs before choosing a migration.
- Set the maximum supported element size and decide how to handle values
  beyond the capacity of one sealed root.
- Caller-assigned record numbers and scans by stream write sequence are
  deferred. The current streams resume by block or begin with a snapshot.

## The hash of the minimum materialised state

[Minimum materialised state](../../datamodel/materialised/min_materialised_state.dm)
is a requirement about the existence of information at a block. Given that
information and the applicable encoding and hash rules, a holder must be
able to recompute each stream root from scratch. Retaining just a previous
digest would fail that test. There is no required tree, table, record
order or object graph. MatDB is one implementation. A checkpoint transfer
can use a different physical representation.

Retention selects the inputs. They include each retained identity and
version, its write metadata and original value bytes, including the fact
that a deletion has no value. After pruning, facts such as allocation
high-water marks and counts can no longer be inferred from the remaining
records and must still be available. Cached group sums, lookup indexes,
viewer paths, node assignments and subscriber scopes are derived data.
Rebuilding them leaves the roots unchanged.

The hash scheme alone determines the grouping, ordering and combination
of the inputs.

1. An element identifies an entity version and binds the hash of the
   write metadata and the hash of the value. Hash the original encoding
   at the time of the write. A schema upgrade leaves existing hashes
   unchanged.
2. A group covers one entity type. Maintain its set hash by adding and
   subtracting element contributions as records enter and leave the set.
3. A series digest binds the group hash, next entity ID, pruned entity
   count and pruned version count. These counts describe actual retention.
   Display counts and other derived classifications are excluded.
4. A stream hashes the ordered pairs of type number and series digest.
   A verifier checking one series needs the digests of the others.
5. The core and reported stream roots together identify the state.
   The [block model](../../datamodel/block/block.dm) carries them
   separately in the seal.

The [benchmark](../../rust/db/replay/src/entity.rs) sums SHA-256
contributions modulo 2²⁵⁶ and checks the sum against a fresh scan.
The [engine](../../rust/crates/engine/src/store.rs) uses the same
provisional sum. Each contribution is SHA-256 over the concatenation of
the little-endian 64-bit entity ID, the little-endian 32-bit version,
SHA-256 of the encoded metadata and SHA-256 of the value bytes (empty
for deletion). Interpret each digest as a little-endian integer. Add
within one series modulo 2²⁵⁶ and encode the sum in 32 little-endian bytes.

The [writer](../../rust/crates/engine/src/writer.rs) computes each series
digest as SHA-256 of the following concatenation in order.

| Input | Encoding |
|---|---|
| Retained group sum | 32 bytes as above, or zero bytes when there are no retained elements |
| Next entity ID | Big-endian u64, zero for an absent allocation counter |
| Pruned entities | Big-endian u64 |
| Pruned versions | Big-endian u64 |

The input is 56 bytes for a populated series and 24 bytes for an empty
series with independent facts. A present sum of 32 zero bytes is distinct
from an absent sum. Omit a series only if its sum and next ID are absent
and both prune counts are zero. In ascending tag order, concatenate each
included series' big-endian 32-bit type tag and 32-byte digest. SHA-256
of that concatenation is the changed stream's root. An untouched stream
keeps its previous root, initially 32 zero bytes.

Replay checks both heads before publication. This changes the provisional
Rust seal from the earlier element-only scheme. Existing Rust logs using
those roots require a history rewrite and fresh checkpoints before reuse.
The engine still retains all versions, so normal prune counts remain zero.
The production set hash and signing protocol remain open.
A set hash gives no proof of inclusion
for a single element. See [verification and checkpoints](write-log-state-hash-and-protocol-version.md#state-hash).

### Open hash and version questions

- Choose and specify a fixed-size, incrementally updatable set hash.
  Candidates include LtHash, a multiplicative group hash and a sum of
  curve points. Measure update cost and the space required in series
  facts. Decide whether to retain the provisional series encoding and
  how the block position enters the production commitment.
- Decide which seals carry roots, who vouches for a checkpoint and how
  a receiver authenticates the version table. Replaying the log can
  reconstruct that table. A snapshot receiver needs an independent check.
- Determine when a redacted holder can reproduce an element hash from
  headers and a body hash. A patch or a restated value may not match
  one mutation body. A hash can also reveal a value with few possibilities.
- Decide how a columnar scheme reconstructs original bytes across model
  versions, when conversion occurs, and whether a later write can retire
  the last use of an old encoding.

## The four forms

| Reader | Contract | Go implementation |
|---|---|---|
| Viewer | Snapshot of the user's scope, then a delta per block | `webuihandler/state_stream.go` over `state.Subscribe` |
| Node projection | Snapshot of the node's scope, then a delta per block | `nodepublisher` over `state.Subscribe` |
| Full log | Blocks from a requested position followed by new blocks | `SubscribeBlocks` follows new blocks and `WriteBlocks` reads a stored range. Joining the two without a gap remains work. |
| Redacted log | A node's permitted bodies, with hashes for withheld bodies | The mutation hash separates header and body. The delivery protocol remains open. |

The two views start with a fresh snapshot. The log streams resume by
block and support chain verification. The redacted stream is intended
for small clusters without a distributor.

### The log stream

A caller can start at block 0 and retry from the position it holds.
A holder rejects requests for blocks it lacks. A stream item is a block
or a part containing `block_start`, `block_end`, `compression` and `blob`.
A part carries a run of blocks and can reuse compressed history.

### The snapshot

The planned checkpoint endpoint transfers the information required by the
[minimum materialised state contract](../../datamodel/materialised/min_materialised_state.dm)
at block N. The receiver applies it and separately asks for the log
after N. A snapshot groups chunks by series. Each chunk carries its
scheme, count, key bounds and blob. Assemble stored chunks from pages
without decoding every entity where the scheme permits. The receiver
builds its own query indexes. Redaction, if supported, happens on send.

The snapshot includes a table mapping block ranges to model versions.
An element's write block selects the version. The table sits outside
the state hash. Until a trusted seal commits to the roots, a receiver
must trust the snapshot or verify by replaying the history.

### The catalogue and the signed URLs

The planned catalogue lists local and remote snapshots and bucket block
files. It contains no credentials. A separate endpoint for obtaining
signed URLs is the proposed way for an authorised node to download an
item directly. A redacted reader must never receive access to whole
blocks through the catalogue.

### Open distribution questions

- Define endpoint permissions, resume position and seal, stream
  selection, and catch-up from disk for a slow subscriber. Decide
  whether one log reader with a projection function serves both forms.
- Decide whether a redacted node also subscribes to the node projection
  or builds it locally. A mutation header alone lacks the space needed
  to determine visibility. Define how the receiver knows what it is owed.
- Choose snapshot creator, cadence, retention and reader lifetime.
  Keep enough log to continue from the oldest retained snapshot.
  Decide whether to snapshot only a durable root, how to represent
  dead records and whether to verify chunks as they arrive.
- Decide whether parts use the [backup block file](../engineering/backup.md)
  format, allow overlapping ranges or references, and support raw and
  gzip encodings. Choose between serving closed bucket files and
  compressing local log rows. Define catalogue ownership, checksums,
  final seals and the fallback when a listed file disappears.

## An engine in Rust and the generated data model

The engine and page views are handwritten. The [data model](../../datamodel)
specifies the entities and laws. The [Rust datamodel crate](../../rust/crates/datamodel/src)
contains generated types and codecs for supported encodings. Types have
public fields. Generated files name their source model, and codecs use
explicit tags and encoded lengths. Validation of value laws is separate
from decoding. Keep invariant assertions active in release builds while
the implementation is young. See the [coding style](../engineering/coding-style.md).

The model convention gives inline types their own names, unique within
a module. Where a project tool generates an artifact, keep it aligned
with its source. The [specification](../../datamodel/README.md) also
supports handwritten implementations. Whether E2E will ever provide
partial or full code generation is undecided.

### Entity laws and staged state

The model specifies the required behaviour. We design each index by
hand around the questions its laws ask. Laws share an index when they
need the same facts. A value law can use the proposed entity directly.
An instance law can read the previous version by key.

[TenantIndexes](../../rust/crates/engine/src/lib.rs) combines a key
index for each [entity series](../../rust/crates/engine/src/series.rs)
with in-memory indexes over the newest version of each entity. At open
it selects the highest version by key and reads those records in chunk
order. A tombstone contributes no current claims. Retention can prune
a tombstone when all older versions of that entity are gone or leave
in the same write. Each accepted write releases all superseded claims
before taking any new ones, so ownership can move between series.

| Law or lookup | Committed data |
|---|---|
| [Deployment identity](../../datamodel/entities/core/deployment.dm#L378) | [Deployment names](../../rust/crates/engine/src/deployments.rs) use the space and name across all placement nodes. Volume ownership uses the explicit volume ID or the deployment ID. |
| Scheduling and ingress | Placements, serving ordinals, deployment versions pinned by non-final instances, forwarded ports, ingress listeners, routes, certificate sources and cluster-wide ACME methods. Fetch a pinned version by key when checking its hostnames. |
| Sibling names and directory ancestry | [Files](../../rust/crates/engine/src/laws/files.rs) shares a namespace among secrets, plain values and vault directories. Assets and asset directories share a separate one. Each tree has its own parent links. |
| [Access and policy](../../rust/crates/engine/src/laws/access.rs) | User names, emails and credential IDs, approved users, unrevoked root keys, session IDs, grant and template names, enabled grants and policies. The [grant index](../../rust/crates/engine/src/permissions/index.rs) groups enabled grants by subject. The rules themselves remain available by ID. |
| Other unique fields | Space, node, profile and service account names, node identifiers, repository resets, open issuance hostnames and the three reported chunk keys. |
| Cross-entity checks | [Reverse references](../../rust/crates/engine/src/references.rs) find affected dependants. [Laws](../../rust/crates/engine/src/validation.rs) read the generated records they need by ID or pinned version. |

The [record codecs](../../rust/crates/datamodel/src/records.rs) cover
all 36 series and write metadata. The simulator and the engine share
the [block codec](../../rust/crates/datamodel/src/block_codec.rs).
The simulator uses its own payloads and placeholder roots.

The [generated unions](../../rust/crates/datamodel/src/operations.rs)
represent typed requests. Each handler checks the mutation combination,
authorizes against the pre-operation state and prepares tentative IDs
and versions in a private [delta](../../rust/crates/engine/src/delta.rs).
Each specialist index [stages its own keys](../../rust/crates/engine/src/staging.rs).
Acceptance advances the index's accepted length and records the versions
in the [open block](../../rust/crates/engine/src/writer.rs). Rejection
truncates only the proposed entries. Abandoning a block clears staging.

At commit the MatDB callback clears all provisional entries before
processing the published batch. It reads the previous committed version
by key or from the prune list and takes the final version from the batch.
Each index installs the changes it derives from these records. Replay
uses the same callback. The block carries no index data.

[Authored writes](../../rust/crates/engine/src/submission.rs) cover
ordinary entity writes, node and instance reporting, secret values and
placements, ACME attempt updates, invite requests, viewed updates and user
approval. Once the entire operation is accepted,
its handler calls the relevant operators, including the
[scheduler](../../rust/crates/engine/src/operators/scheduler.rs) for affected deployments. The engine
owns the pending block, node lifecycle and certificate scheduling. The caller
supplies authenticated identities, key operations, the durable log,
node observations and one timer driven by `next_wakeup()`. The runtime
[tracks route withdrawals](route-flips-and-instance-draining.md) and calls
`wake_with_releases(now, instances)` before queued work. The [crate notes](../../rust/crates/engine/README.md#scope)
track the remaining differences from Go.

### Strict decoding and versions

The target encoding has one canonical byte representation across Rust,
Go and JavaScript. Reject unknown, repeated or unordered tags, explicit
zero values where omission is canonical, unknown enum cases and missing
values for unions or enums without a zero case. The current Go service
continues to use protobuf.

An incompatible type change requires a distinct version, codec and
explicit conversion. Adding a field with a zero default preserves old
encodings. Upgrade readers before writing a new tag or encode a version
the receiver supports. Retain codecs for every version still present.

A model version applies to a whole block. Absence means version 0.
The current block definition still needs that field. Decide how the
model language represents multiple versions, whether compatible additions
advance the block version. `BlockMeta` remains the checkpoint envelope
in the materialised module. The logical `State` type is retired. Keep encoding versions distinct from
[protocol versions](write-log-state-hash-and-protocol-version.md#protocol-version)
that select the rules for applying writes.

## The view state and the reconciliation state

The Rust [entity index](../../rust/crates/engine/src/entity_index.rs)
tracks version numbers, tombstones and deployment membership alongside
the committed law indexes. The [projection crate](../../rust/crates/projection)
reads committed records through these indexes. It builds the viewer
forest after replay and refreshes the affected branches on publication.
A second forest serves node connections. Neither forest participates in
the root calculation. The law checks still see earlier accepted changes
in the pending block through the writer's staged indexes.

The [Go implementation](../engineering/api.md#state-trees) has excluded
final instances from the view since v0.0.651. A deployment view includes
the current version, its non-final instances, versions they pin and
their latest statuses. Pending instances appear in the view and stay
out of node projections.

`FINALIZED` is the only final target. `Instance.ending` records
`Confirmed`, `NeverPlaced` or `NodeEvicted`. An eviction of a pending
instance clears its pending resource and records `NeverPlaced`. Existing
final instances and older finalisation writes default to `Confirmed`.
The Go database adds `ending` and removes `scheduled_instances.in_view`
on open. Releases through v0.0.650 cannot reopen that database.

The inspector gets the last instances for a stopped deployment from
`PostV1DeploymentsHistory`. Decide how to bound that response and
whether eviction still needs a closing status. End-to-end verification
on the VMs remains outstanding.

## Performance and scale

[Replay](../../rust/db/replay/src/main.rs) compares the Rust store with
SQLite on real and [simulated logs](cluster-simulator.md#benchmarks).
The `matstate-100` benchmark combines up to 100 blocks per write and
syncs each write. It checks records after reopen, key and history queries,
retention and group hashes. The separate [Go experiment](../../go/db)
uses an earlier format and is outside the current Rust implementation.

A local comparison on format 5 held syncs at every 1,000 blocks. With
242,342 simulated blocks, 16 KiB pages and seven-day retention, the
median write loop over three runs took 2.49 s committing each block,
2.06 s combining 10 blocks and 1.78 s combining 1,000. All runs retained
the same records. The temporary replay harness could combine blocks
without serving intermediate reads or maintaining the tenant engine's
law indexes and state trees. The timings measure only batching in replay.

- Repeat the large workloads on format 5. Measure prune and compaction
  cost, cold and warm opens, allocation, write volume and query latency
  for long histories, sparse versions and current records. See the
  [buffer measurements](state-file-page-buffer.md#further-measurements).
- For many tenants, the planned writer groups submissions for concurrent
  syncs through `io_uring` and acknowledges each tenant after its own log
  is durable. Measure shared-device throughput, choose the batching
  interval and evaluate preallocating log files. Establish whether idle
  clusters produce blocks and how that affects the load.
