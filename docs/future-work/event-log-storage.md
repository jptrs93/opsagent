# Event log storage: blocks, streams, and compaction

This note records a discussion about the storage that replaces SQLite and
Litestream as the source of truth: the shape of a write, the block log that
the leader of a shard writes and sends to its standby, the streams of a
tenant, the compaction of blocks into permanent files, and the path of a write
from a write operation to the log and the state store.

This note extends the write contract in
[../engineering/api.md](../engineering/api.md). The rules of the log and its
state hash are in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md).
Replication, the elector, and the control stream are in
[primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md).
The projection tree that a write edits, and whose root the leader signs, is in
[node-projection-tree.md](node-projection-tree.md).

## Status

The storage that replaces SQLite is not implemented, and no decision has been
made to build it. The write model of this note was built on SQLite on
2026-12-02 (see [The write log](../engineering/api.md#the-write-log)). The note records a discussion held on 2026-11-26 and 2026-11-27. Most of it is
discussion and not an accepted plan. The end state of the state store was
added on 2026-11-28. The block number, the sequence of each stream and the
stream blocks were added on 2026-11-29. The version in place of `replaces`,
the author's signed time and the canonical encoding of what the author signs
were added on 2026-11-30. It was written when the writer nodes
were to run Raft, and was revised on 2026-11-27 for a leader and a standby
(see
[Shard and elector](primary-replication-and-acceptance-rule.md#shard-and-elector)).

| Topic | Section | Standing |
|---|---|---|
| An append-only log is the source of truth; the state store is derived and rebuilt at will | [State store](#state-store) | Agreed |
| A write block is the unit the leader writes, signs, and sends to the standby; a tenant sees only its own tenant blocks | [Model](#model) | Preferred in the discussion |
| A write block has no number and no chain of its own; a tenant block is identified by its tenant and its block number | [Blocks and tenants](#blocks-and-tenants) | Agreed |
| A tenant block has a number, `block_seq`, which is the tenant's one order. It replaces the sequence of each write | [Numbers](#numbers) | Agreed 2026-11-29 |
| Each stream of a tenant has its own `write_seq`, which numbers its writes | [Numbers](#numbers) | Agreed 2026-11-29 |
| The writes of a tenant block are arranged in a block for each stream | [Stream blocks](#stream-blocks) | Agreed 2026-11-29 |
| A write event holds the mutations of one stream. A mutation function that writes several streams produces an event for each, in one block | [Streams and writes](#streams-and-writes) | Agreed 2026-11-29 |
| Core's fold and laws read only core. A reaction of the primary, such as the scheduler, reads the current state of any stream and writes core as the primary, never as the user whose write came before | [Streams and writes](#streams-and-writes) | Agreed 2026-11-29 |
| The scheduler runs as a step before the cut. Until then each mutation function applies its own reconcile | [The scheduler](#the-scheduler) | Agreed 2026-11-29 as the target and the interim |
| The design is stated for one tenant, as a sequence of tenant blocks. The outer block is a practicality of the managed service | [Blocks and tenants](#blocks-and-tenants) | Direction from the user 2026-11-29 |
| A tenant block is complete inside an outer block, which is a header that lists the tenant blocks and then the blocks | [Blocks and tenants](#blocks-and-tenants) | Agreed 2026-11-29 |
| A tenant block holds its seal: the leader's statement of the position of every stream, and the signature | [Model](#model) | Proposed 2026-11-29 |
| The id of a tenant is the hash of its first control entry. It is in the outer header to place a block, and it is under the signature without being a field of the block | [Tenant identity](#tenant-identity) | Proposed 2026-11-29 |
| An event holds no `request_id`. An update or a delete states the version it makes, inside what the author signs, and each request is safe to repeat by its own rule | [Idempotency](#idempotency) | Agreed 2026-11-29. The version in place of `replaces` agreed 2026-11-30 |
| The author states the time of a write and signs it. Two creates of one body are then different writes | [Idempotency](#idempotency) | Agreed 2026-11-30. The window in which a create is accepted, and the set kept for it, are proposed |
| The author signs a write event: one signature for each event, over its author, session and author's time and the hashes of the header and the body of each mutation. It replaces a signature for each mutation over the canonical encoding of the entity, agreed 2026-11-30 | [What the author signs](#what-the-author-signs) | Decided by the user 2026-12-03 as the form the docs and shapes are set up for. Signatures stay future |
| `Block` is the name in code for a tenant block, and a mutation function is passed the block being prepared | [The block a mutation function writes to](#the-block-a-mutation-function-writes-to) | Direction from the user 2026-11-29 |
| One writer for every stream, with the streams prepared in one thread | [Streams and writes](#streams-and-writes) | Agreed 2026-11-29 |
| The marker, the compaction boundary, and the position of the standby refer to a tenant and a number | [Blocks and tenants](#blocks-and-tenants) | Agreed in outline; the details are proposals |
| Old blocks are never rebuilt | [Blocks and tenants](#blocks-and-tenants) | Agreed |
| Streams, with a chain and a retention rule for each | [Streams](#streams) | Agreed |
| Statuses stay in the tenant's one order of writes | [Streams](#streams) | Agreed |
| A control stream signed by the elector or the admin | [Streams](#streams) | Plan |
| No permanent root log | [No permanent root](#no-permanent-root) | Agreed |
| Chunk files for blocks, and compaction into files per tenant and stream | [Storage](#storage) | Preferred in the discussion |
| No separate write-ahead log; the last chunk is scanned from its start | [Torn writes and storage faults](#torn-writes-and-storage-faults) | Agreed |
| SQLite is removed as the state store. Structures in memory, each made to check a law of the data model, replace the tables | [State store](#state-store) | Agreed as the end state 2026-11-28; the structures and the time are open |
| One SQLite file for a shard as the state store, while SQLite is still used | [State store](#state-store) | Agreed for the interim |
| A block is synced at once. The snapshot of a state tree and the indexes for queries are synced at a slower rate, and a start replays the blocks between | [Slower sync of derived state](#slower-sync-of-derived-state) | Stated by the user 2026-12-02 as a possible pattern |
| The node state root leaves the seal. The projection tree is a local concern of the node that distributes | [Model](#model) | Stated by the user 2026-12-02 and written in `datamodel/block_log_proposed/block.dm` |
| Sessions are part of core. A write carries the author's signature and no certificate, since a holder of core holds the sessions | [Streams](#streams) | Decided by the user later on 2026-12-02. It replaces the choice of earlier that day, a certificate of the session key on each write. Built in the code and written in `block.dm` |
| The log as blocks on SQLite: a table of events for each stream, a seal of stream hashes, and the history converted | [The write log](../engineering/api.md#the-write-log) | Built 2026-12-02 without signatures or state roots, and with the epoch fixed at 1 |
| A verifier node consumes the core stream alone, and is not sent a block that writes no core | [Streams](#streams) | Agreed 2026-12-02. `CoreStreamFrame` in `datamodel/wire/core_stream.dm`; its form is proposed |
| The signed value is a hash over two levels: the header, and the hash of each head | [Streams](#streams) | Agreed 2026-12-02 |
| An event is a header and its mutations, and a mutation is a header and a body. The hash of a stream is over the hash of each event, with the body of a mutation hashed apart from its header. Since later on 2026-12-02 the author's signature is a part of its own, hashed apart, so a holder can drop it and keep the chain. Since 2026-12-03 it is a part of the event and not of each mutation. An event has no session certificate since sessions are part of core | [Headers and bodies](#headers-and-bodies) | Agreed 2026-12-02 and written in `block.dm`. It keeps open a verifier that is sent some bodies as hashes, which is not designed |
| A tenant column in that file, and not tables for each tenant, while SQLite is still used | [State store](#state-store) | Agreed for the interim |
| The leader signs once for each tenant block. The signature covers the chain head of each stream and the node state root | [Model](#model) | Agreed; one signature confirmed 2026-11-29 |
| The head of each stream in the seal holds the state root of that stream, and the head of core also holds the node state root | [Model](#model) | Agreed 2026-11-29 as the target. It replaces "a state root is added when a stream is pruned" |
| A node that takes over from a snapshot and the last seal, with the log before it pruned for good | [A start from a snapshot](#a-start-from-a-snapshot) | Raised 2026-11-29. The conditions are an analysis and are not confirmed |
| A block is built in memory and applied in one state store transaction, which commits after the sync returns | [Write path](#write-path) | Agreed |
| A mutation that returns an error has touched nothing, and an error after the first touch stops the process | [Mutation contract](#mutation-contract) | Agreed as the pattern |
| Checks under the lock reduced to the staged state | [Validation against staged state](#validation-against-staged-state) | A stated direction; not for now |
| The leader's clock is stated once in a block and not in the header of each event | [The time of a block](#the-time-of-a-block) | Stated by the user 2026-12-07 and built that day, with the choices of the assistant listed there |
| What cuts a block | [What cuts a block](#what-cuts-a-block) | Open |
| The order at a cut; the process stops on a sync error | [Order at a cut](#order-at-a-cut) | Agreed |
| One code path for a self-hosted cluster and the managed service | [Tenancy](#tenancy) | Proposed |

The sizes and timings in this note are estimates. Nothing was measured. The
statements about other systems are from memory or from a web search on
2026-11-26.

## Model

```text
type Block                   // one block of a tenant, complete with its seal
  block_seq: u64             // the tenant's one order
  epoch:     u64             // the control entry the leader writes under
  time:      i64             // the leader's clock at the block; the time of every write of it
  core:      ?StreamBlock    // absent when the block writes nothing to the stream
  reported:  ?StreamBlock
  seal:      BlockSeal

type StreamBlock             // the unit of a stream's chain
  events: []WriteEvent       // each takes the next write_seq of the stream

type WriteEvent              // the mutations of one author to one stream
  header:    EventHeader
  mutations: []Mutation      // all of one stream

type EventHeader
  author:      u64           // with its kind and its session
  author_time: u64           // the author's clock at the write

type Mutation
  header: MutationHeader     // what every holder of the stream is sent
  body:   MutationBody       // what a holder may be sent as a hash

type MutationHeader          // flat: a field that does not apply is 0
  entity_type: u32
  kind:        Create | Update | Delete | Clone
  entity_id:   u64
  version:     u32           // the version the write makes; 1 in a create; required in core
  source_id:   u64           // in a clone, the entity it is made from

type MutationBody
  payload?:    bytes         // the entity; a delete has none
  author_sig?: bytes

type BlockSeal               // the leader's statement of where the tenant is after the block
  core:      StreamHead      // (write_seq, hash, state_root); every stream, written by the block or not
  reported:  StreamHead
  signature: bytes           // the leader's, over the tenant id, epoch, block_seq and the fields above

type ControlEntry            // the control stream; never written by the leader
  epoch:     u64             // the sequence of the control stream
  prev:      hash            // the entry before; the hash of the first entry is the tenant id
  leader:    u64
  standby:   u64
  fork_block: u64            // the leader continues from here
  fork_head: { core, reported: hash }   // the head of each stream at fork_block
  signature: bytes           // the elector's or the admin's
```

- The full definition of a block is in
  `datamodel/block_log_proposed/block.dm`.
- `Block` is the name in code for the block of one tenant. This note calls it
  a tenant block where it must be told from an outer block.
- A block is complete. It holds its events and its seal, and it can be checked
  with the block before it and the control stream.
- A block does not name its tenant (see [Tenant identity](#tenant-identity)).
- Each stream is a field of the block and of the seal. The streams are fixed
  by the protocol, and a new one is a new field under a new protocol version.
  A list of streams with a tag for each was the first form. It needed rules
  for order and for one entry a stream, and it could not give a stream a
  field of its own, such as a state root in its head.
- The seal lists every stream of the tenant. A stream the block did not write
  has the head it had before. The seal is the position of the tenant, and it
  binds the order of the blocks without a chain of blocks.
- A `WriteEvent` never crosses streams. A wrapper that held one write across
  streams was considered and dropped. The block groups the events of an
  operation.
- Until 2026-12-02 the kinds held an `Append`: a row that is only added,
  such as a status history row, with no entity id to update. No entity is
  written that way, and a status report is logged as an update of the
  status entity. The kind is dropped from the model, which the user agreed on
  2026-12-02. Its number, 4, is reserved.
- An event holds no request id. An update or a delete states the version it
  makes, and a repeat is refused because the entity is no longer at the
  version before (see [Idempotency](#idempotency)).
- `author_time` is the author's clock at the write. Where the author's time
  and the version sit in the block is chosen here and not confirmed: the time
  on the event, which has one author, and the version on the mutation.
- The signatures are described in
  [Proof](primary-replication-and-acceptance-rule.md#proof).
- The leader signs each tenant block separately, with one signature in its
  seal. It covers the tenant id, the epoch, the block number, the head of
  each stream of the tenant, and the node state root (see
  [Two roots](node-projection-tree.md#two-roots)).
- A head holds two kinds of hash. The hash of a head is over the log of the
  stream: every event, in order. It is checked by a holder of the events,
  such as the standby. A root is over state: it is checked by a holder of a
  part of the state and the hashes beside it, such as a worker, without the
  log.
- `node_state_root` is the root of the node projection tree. Other notes
  call it the projection root. It is in the head of core. The projection tree is derived
  from core entities alone: the fold in `lib/projection` reads deployments,
  instances, nodes, network policies and the system config. A status sets a
  watermark that is sent beside the tree and is not hashed. A block that does
  not write core leaves the head of core as it was.
- Stated by the user on 2026-12-02: the node state root leaves the seal, and
  the head of core is `(write_seq, hash, state_root)`. The projection tree
  has no hashes and is built from core state by the node that distributes it
  (see
  [The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern)).
  The watermark moves to the write connection of a worker. The model above
  and the data model files state this. The two points before this one
  predate it.
- The state root of a stream is a field of that stream's head. Agreed on
  2026-11-29: the model is of the target, and the state trees for users are
  the direction. It was the root of the stream's state tree until
  2026-12-06. Since then it is the result of a hash scheme over the entities
  of the stream that are not pruned, independent of the structure of the
  state trees (see [The state root](entity-state-trees.md#the-state-root)).
- A block that does not write a stream leaves the head of that stream as it
  was.
- An earlier form stored the signature beside the block as a `BlockSignature`.
  A seal inside the block signs the rest of the block, so it is not inside
  what it signs.
- The author's signature is a field of the write event. It covers the
  author, the session, the author's time and the hashes of the header and
  the body of each mutation (see [What the author signs](#what-the-author-signs)).
  Until 2026-12-03 it was a field of each mutation.

### Tenant identity

Proposed on 2026-11-29 and not confirmed.

| Option | Statement | Standing |
|---|---|---|
| A number given by the managed service | It needs one party that hands out numbers, and a self-hosted cluster has none. Two clusters can hold the same number | Set aside |
| A random id | It needs no such party. Nothing ties it to who may sign for the tenant | Possible |
| The hash of the first control entry | It needs no such party, and it commits to the key that signed that entry. A holder of the id can check the control stream from its start | Proposed |

- The first control entry is signed by the cluster admin. It holds a random
  value, so two tenants made with one key differ.
- A tenant keeps its id when it moves to another shard or to a self-hosted
  cluster.
- The id is not a field of a block. It is an input of the signed value and
  of nothing else. The first form also made it an input of every stream hash,
  which added nothing.
- The reason is that one leader key signs for every tenant of its shard. A
  holder of the log is protected without the id: a block of another tenant
  does not continue its chains. A reader that holds a seal and no log is not:
  a worker that takes a snapshot frame, a user with a part of a state tree,
  and a node that starts from a snapshot check a signature and a root, and a
  seal of another tenant at the same epoch number passes both.
- The id in the signed value costs no bytes. The reader knows its tenant and
  supplies the id when it checks.
- With a leader key for each tenant the id would not be needed at all. A
  self-hosted cluster is in that position: its leader signs for one tenant.
  A key for each tenant was not explored.
- The id is in the header of an outer block, to place each block. That copy
  is not signed. A wrong one sends a block to a tenant whose checks it fails.
- The state store can key its rows by a short number that is local to the
  process, with a table from that number to the id. The first form of this
  note had `tenant_id: u64` as the id itself.

### Blocks and tenants

Direction from the user on 2026-11-29: the design is stated for one tenant, as
if the sequence of tenant blocks were all there is. The outer block and
several tenants in one process are a practicality of the managed service. This
section is where that practicality is recorded. A self-hosted cluster is one
tenant, and its outer block holds one tenant block.

An outer block is a header and the tenant blocks. The header lists, for each
block, the id of its tenant, its block number and its length. Each tenant
block is whole, with its seal. The definition is in
`datamodel/block_log_proposed/outer_block.dm`. Earlier text calls the outer
block a write block.

- A block is the unit the leader writes with one sync and sends to the
  standby. It holds the writes of several tenants. The leader signs each
  tenant block in it separately.
- A block is atomic in three places. On disk it is one write and one sync
  under one checksum. On the connection the standby stores it whole. In the
  state store it is one transaction.
- A block has no number and no hash chain of its own. Grouping tenants into a
  block is a concern of the write and of replication. Nothing outside the
  block log and the connection between the leader and the standby refers to a
  block.
- A tenant block is identified by its tenant and its block number.
  The identity of a write
  block is the list of those pairs. It is implied by the content and is not a
  field.
- The tenant blocks of a block are independent. Each has its own writes,
  extends the stream heads of its tenant only, and carries its own signature
  entry. Each is valid or void by the rule for its tenant, and is compacted
  into the files of its tenant.
- The epoch is a field of a tenant block. A control stream belongs to a
  tenant, and a tenant that moved from another shard has a different count of
  control entries.
- A tenant sees its own tenant blocks. It does not see write blocks.
- A chain is copied to another shard, or to a self-hosted cluster, by wrapping
  its tenant blocks in new write blocks. Digests and signatures sit on stream
  blocks and tenant blocks, so nothing in the chain changes.
- Old write blocks are not rebuilt from permanent storage. Which tenants
  shared a write block depends on timing in one host, one tenant's files
  cannot rebuild it, and pruning removes part of it.
- The tenant blocks are kept. Their boundaries are part of the history of a
  tenant (see [Numbers](#numbers)).

A block for each write of each tenant was also discussed. Blocks that hold
several tenants are preferred because one block is one sync.

A number for each write block, shared by the leader and the standby, was the
first design. It was set aside because tenants never share a transaction, so
no order across tenants needs a record. Each use of the number refers to a
tenant and a number of that tenant instead.

| Use | Refers to |
|---|---|
| Applied marker | The row of each tenant: its last block number and its stream heads (see [State store](#state-store)) |
| Replay after a crash | A tenant block is applied when its block number is past the row of its tenant |
| Void blocks on a leader that was replaced | A tenant block past the fork point of its tenant, under an older epoch, is void. A worker applies the same rule |
| Boundary of a compacted file | The `write_seq` of the stream |
| Position of the standby | The block number it holds for each tenant |
| Binding a record to its place | A tenant block continues the block number of its tenant, and its signed stream heads follow from the heads before it |

- The compacted files of a tenant are a function of its chain alone. A tenant
  that moves to another shard, or to a self-hosted cluster, has identical
  files.
- Recovery is for one tenant. A mismatch in the state of one tenant is
  repaired by deleting and replaying the rows of that tenant.
- No single number gives a position in the log. The standby sends a block
  number for each tenant when it connects, about 16 bytes for each. During a
  connection it acknowledges by a counter local to the connection.
- The standby holds whole blocks, so the blocks that a replaced leader has
  beyond the standby are whole blocks. The tenant blocks of one block are
  void together, although the rule is checked for each tenant.

A tenant's next write is validated against state that includes its previous
write. With one state store file and one open transaction, the writes of a
shard are serial (see [Commit and the block](#commit-and-the-block)).
Validation before the lock and reads run in parallel. More shards carry more
writes.

### Numbers

Agreed on 2026-11-29. A tenant has two kinds of number.

| Number | Counts | Used for |
|---|---|---|
| `block_seq` | The tenant blocks of the tenant | The one order of the tenant: the applied marker, the standby's position, the fork point, the stamp of a frame, the merge of stream files |
| `write_seq` | The writes of one stream of the tenant | The identity of a write, the boundary of a compacted file, the point a stream is pruned to |

The first design numbered each write with a `seq` of the tenant. It is
replaced, because the state of a tenant moves in tenant blocks.

- The trees are hashed once at the cut, and the leader signs a tenant block.
- The state store commits a block in one transaction.
- Workers and browsers are sent the state after a block.
- A reader never sees the state between two writes of a block. A number for
  that state names something no holder can observe or check.

| Use of the old `seq` | With the numbers |
|---|---|
| The `expected_seq` token of a write | A number of the block that last wrote the entity. A writer can only have read state at a block boundary |
| The stamp of a frame, `node_changed_seq`, the barrier | The block number. One frame is sent for a block and not for each write |
| A reference to one write | The stream and the `write_seq` |
| A retry | The write states the version it makes (see [Idempotency](#idempotency)) |

- The order of the writes of a stream within a block still matters. A write
  is validated against the writes before it, and the list of a stream block
  is that order. The order of two writes of different streams within a block
  is not recorded (see [Stream blocks](#stream-blocks)).
- The boundaries of the tenant blocks are permanent. The first design kept
  the writes and not the blocks they arrived in.
- `block_seq` belongs to a tenant. A write block still has no number.
- `write_seq` has no gaps within a stream. A stream that is pruned starts at a
  known number.

The write metadata of an entity holds both, as the user set out on
2026-11-29: the `block_seq` of the tenant block that wrote it and the
`write_seq` of the write in the entity's stream. The first places the entity
in the order of the tenant's state. The second names the write. A pair held as
`[2]u64` was raised as a saving in storage. Two named fields are recommended
here: as varints they are no larger, and each is a column of its own in a
columnar store.

`block_seq` and `write_seq` are the user's names. A first form of this section
had the number of a stream count its blocks, with a write named by a block and
an index.

### Stream blocks

Agreed on 2026-11-29. The events of a tenant block are arranged in one block
for each stream it writes.

- It is the unit a stream's chain hashes.
- It does not state a `write_seq`. Its first event takes the number after the
  head of the stream in the seal of the block before, and each event takes
  the next. The seal of its own block states the last. A `first_write_seq`
  field was in the first form and was redundant with the seal.
- It is what compaction writes for each stream, so compaction copies it.
- It is what a prune removes.
- It is the block a stream would write alone if the streams were written
  apart.
- Folding the mutations of a block needs no order across streams. A stream is
  a function of the entity type, so two streams never write the same entity.
- Within a block the streams have no order between them. Agreed on
  2026-11-29. The events of one stream are ordered by their list, and blocks
  are ordered by `block_seq`.
- An event had an `index`, its place among the events of the block across
  streams. It is removed.
- The log built on SQLite on 2026-12-02 follows this. A mutation row holds
  its position in its event, and a replay folds the core events of a block
  and then its reported events. The first build of that day held a position
  among all the mutations of a block. The second pass removed it.
- Nothing that builds state read it. The fold needs no order across streams,
  and core is replayed and checked without another stream.
- It made the bytes of a stream block, and so the hash of the stream, depend
  on what the other streams wrote in the block.
- What is given up: a law of the node-reported stream that reads
  core cannot be checked again exactly when core changed the same entity in
  the same block. A status for an instance that the block also created is
  one case. A verifier checks such an event against core before the block or
  after it.
- The leader chooses the order of a block. An index was the leader's own
  statement of it, so it did not bind the leader to anything.

### Streams and writes

Agreed on 2026-11-29.

| Rule | Statement |
|---|---|
| A stream | A class of entity types with one retention rule and its own chain |
| A write event | The mutations of one author to one stream. It has a time and a `write_seq` |
| An operation | One mutation function. It produces an event for each stream and each author it writes for. All of them are in one tenant block, so the operation is atomic |
| Core is closed | The fold of core and the laws of core read only core. Core is replayed, and a core write is checked as a transition, without another stream |
| Other streams read core | The fold and the laws of the node-reported stream may read core |
| A reaction of the primary | A component that reads the current state of any stream, the staged state of the open block included, and writes core. Its write is an event of its own, authored by the primary |

Core is closed for what replay and verification read. It is not closed for
what decides a write: the scheduler reads statuses.

The mutation functions that write more than one stream today:

| Operation | Core | Other stream |
|---|---|---|
| A status report | The instances the scheduler's `reconcile` changes | The status, in node-reported |
| An enrolment request, until 2026-12-06 | The node row | The node status, in node-reported. Since that day the request writes core alone, and the primary writes the observed status in a block of its own |
| The eviction of a node | The deployments, the finalised instances, the keyslots, the node | The removal of the instance and node statuses and the release of the chunk records, in node-reported |

Each becomes two events or more in one block. The first full session of a
pending user wrote `User.activated_at` in core and the session in sessions
until 2026-12-02. Both are core now.

Three arrangements of the writer were compared.

| Arrangement | Statement | Standing |
|---|---|---|
| One writer | One thread writes blocks that hold the events of every stream | Chosen |
| A writer for each stream | Each stream is a chain of its own. The position of a tenant is a tuple of the `write_seq` of each stream | Not planned |

- A writer for each stream gives little more throughput. A block is one sync
  for every stream in either case, and the limit is one mutation function at
  a time. The volume is in status reports.
- Compaction does not favour either. It is for one tenant and one stream
  already.
- The streams are prepared in one thread, and a write sees the staged changes
  of every stream.
- A rule that a write of one stream reads the others as they were at the last
  block was recorded first and is set aside. It delayed the scheduler by a
  block and left core dependent on statuses.

### The scheduler

The scheduler is a reaction of the primary.

- Some status writes produce a state that needs a scheduler action. Which do
  is a fixed rule.
- The scheduler's write is an event of core, authored by the primary. It is
  not linked to the status write that preceded it. The cause is implied by
  the rule and by the block the two share.
- The same holds when a user's write, such as a change to a deployment,
  produces the state the scheduler acts on. The user is the author of that
  write and not of the scheduler's. Until 2026-12-02 the commit carried the
  user as the actor of every row. Since then the scheduler's rows are a
  second event of the block, authored by the primary's node.
- The scheduler reads the current status of an instance and never its
  history. Dropping the blocks of a stream leaves the current state, and a
  rule that prunes old statuses from the state would leave the latest one,
  so a status the scheduler needs is never removed.

| | Statement | Standing |
|---|---|---|
| Target | A write marks what the scheduler must look at. One scheduler step runs over the marked set before the cut | Agreed as the end state |
| Interim | Each mutation function applies the reconcile that applies to it, as `reconcile` does today | Agreed, and not what was built |
| Built 2026-12-02 | The scheduler is part of the store, and the engine runs `reconcile` over the deployments the write names, after the events of the operation are closed. What it writes is an event of core authored by the primary's node, in the same block and at the same time as the event of the operation. With a block cut after every operation that wrote, this is the target's step before the cut. An operation with no write of its own marks the deployments the step must look at on the block (`Block.Schedule`). The pass at the primary's start, the sweep and a node's applied report are such operations, each an ordinary queued operation. The scheduler's state is built with the engine, and there is no start of the scheduler | Chosen by the user on 2026-12-02 |
| A reaction in the block after | Allowed by the rules. Nothing forces it | Not planned |

- A step before the cut runs one reconcile for a deployment in a block, and
  not one for each status write.
- A step before the cut still works if the streams are prepared apart: it
  runs after their events are joined.
- Whether a mutation function or a step applies the scheduler is an
  implementation choice. The log is the same: a status event and an event of
  core by the primary in one block.

See [Scheduler work in the mutation](node-projection-tree.md#scheduler-work-in-the-mutation)
for what the scheduler costs today.

### Streams

A stream is a class of entity types with one retention rule. The stream of a
mutation is a fixed function of its entity type, defined by the protocol
version. It is not a field.

| Stream | Entity types | Retention |
|---|---|---|
| Core | Deployments, instances, nodes, spaces, policies, users, secrets, plain values, assets, user sessions and agent sessions | Kept |
| Node-reported | Statuses, log and metrics chunk records | Snapshot and prune |
| Control | Control entries: the leader, the standby, and the fork point | Kept |

- In this note a stream is pruned when its blocks before a point are no
  longer kept. Since 2026-12-03 the project uses "pruned" for an entity that
  a rule of the fold removed from the state tree
  ([State trees](../engineering/api.md#state-trees)). The two are separate.
  Every status an instance or a node had is state since that day, so
  dropping the blocks of the node-reported stream removes no status, and a
  rule that prunes statuses from the tree is not designed.
- Until 2026-12-02 the sessions were a third stream, pruned on expiry. The
  user decided that day that they are part of core: every holder of core
  then holds the sessions, and a write needs no certificate of its session
  key. What it costs is that session rows are in the stream kept longest and
  are not pruned as a prefix.
- Agreed on 2026-12-03 as the final form, not built: the session in core is
  the write session, which holds the key that signs and is created at the
  first write. A sign-in creates a read session, which is in no stream that
  a verifier consumes. Where read sessions are stored is open. See
  [Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions).
- `block_seq` is one counter per tenant, shared by its streams. `write_seq` is a
  counter per tenant and stream. A write block has no counter (see
  [Numbers](#numbers)).
- Each stream of a tenant has its own hash chain. The hash after a stream
  block covers the previous hash of that stream, the block number, and the
  hash of each event of the stream block (see
  [Headers and bodies](#headers-and-bodies)). The previous hash fixes the
  place of the stream block, so its `write_seq` is not an input.
- A write event belongs to one stream (see
  [Streams and writes](#streams-and-writes)).
- The chains of a tenant's streams are not combined into one head. The
  leader's signature covers every head at one block.
- The hash of the block before is not a separate field. The previous hash of
  a stream is the first input of the next hash of that stream.
- A stream is pruned only as a prefix. A checkpoint records the `write_seq` it
  was pruned to and the state root of the stream at that point.
- A holder of the full history of a stream replays it and needs no state
  root. A state root is needed when a stream is pruned, when a holder starts
  from a snapshot, and when a user checks a part of the state. The head of
  each stream holds one (see [Model](#model)). Pruning of the node-reported
  stream is deferred.
- Agreed on 2026-12-02: a verifier node consumes the core stream alone. It
  follows the chain of core, checks the signature of the leader with the
  heads of the other streams given as hashes, and does not see the statuses.
  A core write names its session, and the session is an entity of core, so
  core needs no other stream to be checked. See
  [What a verifier consumes](user-signed-mutations-and-two-key-secrets.md#what-a-verifier-consumes).
- Agreed on 2026-12-02: a holder of the core stream alone is not sent a block
  that writes no core. Each seal stands alone, and the hash of a core stream
  block covers the core hash before it and not the blocks between. For a
  block that writes core it is sent the events, the head of core, the hash of
  each other head and the signature. No stream is signed apart from the
  others: the signed value is a hash over the header and the hash of each
  head, so the holder needs two hashes beside its own head.
- While core is quiet such a holder cannot tell a quiet core from a leader
  that withholds. The leader sends it a seal with no events at an interval,
  which shows that core is unchanged as of that block.

### Headers and bodies

Agreed on 2026-12-02. An event is a header and its mutations. A mutation is a
header and a body. The hash of a stream is over the hash of each event, and
the body of a mutation is hashed apart from its header.

Changed later on 2026-12-02: the author's signature leaves the body and is a
part of the mutation, hashed apart. The separation was agreed by the user.
The form below is my choice (see
[Signatures apart from what they sign](#signatures-apart-from-what-they-sign)).

Changed on 2026-12-03, decided by the user: the signature is a part of the
event, one for each event, and a mutation is a header and a body (see
[What the author signs](#what-the-author-signs)). The built chain still
hashes an empty signature in each mutation, in the form of 2026-12-02 (see
[The write log](../engineering/api.md#the-write-log)).
For a few hours an event also had a session certificate, hashed apart in
the same way. It went when the user decided that sessions are part of core.

```text
mutation hash = H( H(header bytes), H(body bytes) )
event hash    = H( header bytes, mutation hash of each mutation,
                   H(signature bytes) )
stream hash   = H( stream hash before the block, stream tag, block_seq,
                   event hash of each event )
```

A signature that is absent is hashed as the empty byte string. The log on
SQLite computes the chain of 2026-12-02 with SHA-256, with the signature in
each mutation hash and absent, the stream tag as the number of the stream's
field in `Block` and `block_seq` as 8 bytes (see
[The write log](../engineering/api.md#the-write-log)).

| Part | Holds |
|---|---|
| Event header | The leader's time, the author with its kind, the session, the author's time |
| Event signature | The author's signature |
| Mutation header | The entity type, the kind of change, the entity id, the version the write makes, the source of a clone |
| Mutation body | The payload |

- The earlier rule was one hash over the bytes of the events of a stream
  block.
- A holder that is sent the hash of a body in place of the body computes the
  same mutation hash, and checks the chain as a holder of every body does.
- This is the purpose: a verifier node that is sent the bodies of some
  entities as hashes can be added later with no change of the chain (see
  [A verifier that holds some bodies as hashes](user-signed-mutations-and-two-key-secrets.md#a-verifier-that-holds-some-bodies-as-hashes)).
  That verifier is not designed and not planned. The split is made now
  because the rule of the chain cannot change for blocks already written.
- Each hash is over bytes as stored. A header and a body are each one stored
  byte string, and nothing is encoded again for the chain.
- What the author signs is unchanged (see
  [What the author signs](#what-the-author-signs)).
- A holder that is sent the hash of a body is sent the hash of its signature
  as well. A signature beside a hidden payload would let a holder confirm a
  guess of the payload. Until 2026-12-02 the signature was in the body for
  this reason.

| Cost | Size |
|---|---|
| Hashing | About four more hashes of a few dozen bytes for each mutation and one more for each event. The bytes of a body and of a signature are hashed once |
| Storage | None. The hashes are computed from the stored bytes |
| Format | A mutation is stored as three byte strings in place of one |

#### Signatures apart from what they sign

Raised on 2026-12-02 from the size of post-quantum signatures and from what
Hyperliquid keeps (see `reports/Blockchain state tree internals.md`): its
blocks hold the signature of every user action, a node deletes blocks after
two days, and a node starts from a snapshot that the validators' signed
state hash vouches for.

| Scheme | Signature | Certificate (a key and a signature) |
|---|---|---|
| Ed25519 | 64 B | 96 B |
| ML-DSA-44 | 2,420 B | 3.7 KB |
| ML-DSA-65 | 3,309 B | 5.3 KB |

- A signature proves the author of a write. A fold does not read it, and it
  changes no state.
- It is checked when the leader accepts the write, and by a verifier that
  consumes the stream. After that the seal vouches for the block.
- With it hashed apart, a holder that drops one keeps 32 bytes in its
  place and computes the same chain. With the signature inside the body, a
  holder that dropped the signature dropped the payload.
- The signature of the write that made the current version of an entity is
  also in the state, in the write metadata of the entity
  (`state_trees/write_metadata.dm`). Dropping it from the log does not
  remove it there.
- A certificate was separated with the signatures while an event had one.
  Since sessions are part of core an event has none.

| Cost | Finding |
|---|---|
| The body hash loses its salt | The signature made the hash of a body unguessable. A body is now the payload alone, and the hash of a payload of few possible values can be guessed. It matters to a verifier that is sent a body as a hash, which is not designed. Such a body would hold a salt |
| A holder that dropped signatures | It cannot show a later verifier who wrote an old event. That verifier starts from a snapshot and a seal, or reads the signatures from a holder that kept them |

Set aside:

| Option | Why |
|---|---|
| One witness for an event, holding the certificate and the signature of each mutation, under one hash | One hash for an event in place of one for each mutation. A holder with one hidden body of an event could then check no signature of that event. Not the form chosen on 2026-12-03: that signature is over the hash of each body, which such a holder holds |
| Signatures outside the hash of the stream | Which signature the leader accepted would not be committed |

Open:

- When a holder may drop a signature. Candidates: once the
  block is sealed and older than a period the cluster sets; never on a
  holder the cluster names as an archive. Raised by the user on 2026-12-03:
  drop the signatures of state that is no longer live. The view given in
  reply, not confirmed, is to drop with the log and not by liveness (see
  the open points of
  [Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions)).
- Agreed on 2026-12-03: the key of a session need not be post-quantum, so
  the signature of a write is 64 bytes with Ed25519. The sizes above for
  ML-DSA apply to a certificate the user key signs, once for a write
  session.

Open:

- Does the header of a mutation hold the space of its entity? A holder that
  takes the bodies of its own spaces needs it there. The payload holds it
  today. A field added to the header later does not change the rule of the
  chain, and a write stored before the field exists cannot be told apart by
  space. It is decided before the block log is built.
- The hash of a body with a payload of few possible values can be guessed.
  Since the signature left the body, signing does not prevent it. The body
  holds a salt before a body is sent as a hash.
- The header of a mutation is flat, with a kind and no union. Stated by the
  user on 2026-12-02. The version and the source are 0 where they do not
  apply. A create and a clone state version 1, which was chosen while writing
  the file.

### A start from a snapshot

Raised on 2026-11-29. What follows is an analysis and is not confirmed.

A node can take over a tenant from a snapshot and the last block, with the
log before that block removed for good. It needs:

| Input | Checked against |
|---|---|
| The state of each stream at one block | The state root in the head of that stream |
| The block number, the epoch and the seal of that block | The leader's signature. The events of the block are not needed: the signed value covers the seal and not the events |
| The control stream, from its first entry | The id of the tenant, and the signature of the elector or the admin on each entry |

The node then rebuilds the projection tree from the core state and compares
its root with the node state root. It continues each chain from the hash in
the head. Since 2026-12-02 the seal holds no node state root, and the node
rebuilds the projection tree with nothing to compare it against.

The conditions:

| Condition | Statement | Today |
|---|---|---|
| The state root covers everything the fold and the laws read | A block is then a function of the state and the block. No law may read history | The id counters (`entity_ids`) are state and are in no tree. An id of a deleted entity is otherwise given again |
| Nothing a later write depends on is only in the log | What stops the replay of a write must be state or must expire | An update or a delete states the version it makes, and the version of an entity is state. A create expires: it is accepted inside a window of time, and the creates of the window are state until they leave it. The window is proposed (see [Idempotency](#idempotency)) |
| The control stream is never pruned | The id of the tenant is the hash of its first entry | Agreed already |
| The control entry binds the state the node starts from | `fork_head` names the hash of each stream, which is over the log. It does not bind a state root. A leader that signed two seals with one log and two states is not caught | Open. A candidate is that the entry names the hash of the seal |
| The snapshot is whole | Every leaf, with history that is behind a handle | Open: a node could start with hashes alone for history |

What changes is what the node has checked. With the log it can check every
transition. With a snapshot it checks that the leader of the epoch signed this
state, and trusts that leader for how the state was reached. A worker is in
that position today for its part of the projection tree. The design that
reduces trust in the primary has nodes hold the authority chain in full (see
[User-signed mutations](user-signed-mutations-and-two-key-secrets.md)), so
that chain is kept whole or kept as state.

What is lost is the record. Core keeps every version of a deployment in its
tree. The past states of an entity with no versions, an entity that was
deleted, and who deleted it are gone. For the node-reported
stream that loss is the purpose of the prune.
- The control stream is the exception to both. Its entries are signed by the
  elector or the cluster admin and not by the leader, it has its own counter,
  the epoch, and an entry is placed in the tenant's order by its fork point
  (see
  [Control stream](primary-replication-and-acceptance-rule.md#control-stream)).
- Statuses stay in the tenant's order of writes. They are ordered against
  desired state by block number, and an operation can change core
  and status atomically, as two events of one block. A signed stream per worker outside this order remains a later
  option (see
  [Aggregates with other rules](primary-replication-and-acceptance-rule.md#aggregates-with-other-rules)).

### No permanent root

No permanent file lists every block. The order of a tenant's writes is
composed by merging its stream files on `block_seq`.

- After a prune, a block that wrote only the pruned stream appears in no
  file. A replay skips it.
- A gap is told from lost data by the chain of each stream and by its
  `write_seq`. A missing record breaks the chain of its stream, and the chain
  ends at the head that the acceptance proof signs.
- Each event holds its own time and author.

A permanent root log with one record per write and a digest of each stream's
part was discussed and set aside. Its record is about 40 to 45 bytes, most of
it a digest that does not compress. At 100 writes a second that is over
100 GB a year, kept after the content is pruned.

### Idempotency

Agreed on 2026-11-29: `WriteEvent` holds no `request_id`, and each request is
safe to repeat by its own rule.

Agreed on 2026-11-30: the rule of an update or a delete is a version of the
entity, stated and signed by the author. It takes the place of `replaces`,
the `write_seq` of the replaced write, which was the form of 2026-11-29 (see
[The write facts of an entity](entity-state-trees.md#the-write-facts-of-an-entity)).
The author also states the time of the write and signs it.

| Rule | Statement | Standing |
|---|---|---|
| An update or a delete states the version it makes | Version 1 is the create. A write of version n is accepted only when the entity is at version n - 1 | Agreed |
| It is required | In core, for every author, the primary included. The `expected_block_seq` of today is optional, and 0 skips the check | Agreed |
| It is inside what the author signs | The signature covers the version with the entity. A signed update or delete cannot be applied twice or applied later | Agreed |
| The author states the time of the write | `authorship.time`, on every write, inside the signature. Two creates of one body, minutes apart, are different writes | Agreed |
| A create is accepted inside a window of time | Its author time is within a window of the leader's clock. The leader keeps the hash of each accepted create until it leaves the window, and refuses a create whose hash it holds | Proposed. Not confirmed |
| A create is unique by a name | A deployment, a user, a value, an asset, a directory, a policy, a grant template. A repeat is refused while the first object exists | In force today |
| A request that sets a state needs nothing | A rename, a move, a revoke, a status report, the chunk sync | Agreed |

- The version and the author's time are write facts of an entity. They are in
  the `authorship` of `WriteMetadata` in a state tree (see
  [The write facts of an entity](entity-state-trees.md#the-write-facts-of-an-entity)).
  The author's signature is not: a consumer of a state tree does not check
  it (decided 2026-12-03).
- The version is in the write metadata. It is not a field of each entity
  type.
- `acceptance.time - authorship.time` is the lag of a write: the time from
  the author's statement to the leader's acceptance. It is a statistic and no
  rule reads it, apart from the window of a create.
- The node-reported stream needs no version. A status is a report
  of current state and carries the node's own clock.
- A caller that lost the reply reads the entity. The write facts tell it
  whether its write is the one in force: the author, and the signature once
  mutations are signed. No reply is stored.

#### The replay of a create

A create has no earlier version to follow, so the version does not refuse its
replay. The name rule refuses a repeat while the first object exists. It does
not refuse one after a delete: a create, a delete and a create of the same
body is a valid history, and a replay of the first signed create looks the
same as the second create. The candidates were explored on 2026-11-30.

| Candidate | Result |
|---|---|
| The signature as the key of a create | With the version alone under the signature, two creates of one body have the same signed input, and under a deterministic scheme the same signature. A set of every signature seen is the stored request id |
| An id the author takes before it signs | A create is then version 1 of a known entity, and a used id is refused. The id must stay refused after a delete, by a high-water mark for each type or by a tombstone. Set aside: the user did not want ids authorised ahead of the write |
| A `create_id` on a create alone | It makes two creates differ. To refuse a replay it must be remembered. Held on the entity it is forgotten at the delete. Held for ever it is the stored request id. It needs an expiry beside it and adds nothing to the time |
| The author's time, signed | Chosen as the value that differs. With a window it also bounds what is remembered. The hash of the signed create is the key, so no further id is needed |

The window, proposed and not confirmed:

- A create is accepted only when its author time is within a window of the
  leader's clock. After the window a replay is refused by the time alone.
- Inside the window the leader holds the hash of each accepted create and
  refuses one it holds. Two creates by one author with one body and one time
  are one create.
- The set is bounded by the window. It is part of the state a start from a
  snapshot is checked against.
- A client whose clock is outside the window has its creates refused. A
  client can take the time of the server from its last reply.
- The check leans on the leader's clock. A leader that holds its clock still
  keeps the window open. That is one of the freshness limits (see
  [Freshness](user-signed-mutations-and-two-key-secrets.md#freshness)). A rule
  on ids would not lean on the clock.
- The length of the window is not chosen.

The trace behind the decision. `request_id` existed in no code. The 80 calls
of `Commit` under `app/primary` were read on 2026-11-29 for what a repeated
request does. The table states the code of that day: `expected_seq` is named
`expected_block_seq` since 2026-12-02, and a write is `state.Write` and no
longer `Commit`.

| Class | Operations | A repeat today |
|---|---|---|
| A change that states the version it replaces | Updates and deletes of a deployment, a network policy, a domain policy and a node access policy. The update of a grant. Drain, evict and the acceptance of an enrolment. A value set that rolls deployments | Refused as a conflict. `expected_seq` is optional on each of them |
| A create under a unique name | A deployment, a user, a grant template, a secret, a plain value, an asset, a directory, a policy. Since 2026-12-06 the node of an enrolment request, by its identifier | Refused: the name exists |
| A change that sets a state | A rename, a move, a delete, a revoke, the upload of the same content to an asset, a status report, a node's observed meta, the chunk sync, a chunk marked archived | The same state |
| A write of the primary | The scheduler, the seeds and built-ins | No client and no retry |
| A create with no name | A grant without a name, a user session, an agent session, an enrol or recovery link | A second row. A second grant is redundant. A second session or link is unused and expires |
| A new version with no stated version | A secret or plain value set without deployments, a generated secret, the cluster settings | A second version. For a generated secret it has another value, and the last one is current |
| A counter | The restart of a deployment sent with `expected_seq` 0. The reset of a nix store, which was not read in full | Applied twice |

The changes to requests that follow. None is built.

| Request | Change |
|---|---|
| Every update and delete of a core entity | The version it makes is required |
| A secret or plain value set, the cluster settings | The same: the set states the version it makes |
| A grant | A create equal in content to a live one is refused |
| The restart of a deployment | Covered by the required token. The request can also name the generation it moves to |
| The reset of a nix store | To be read, then the same treatment |
| A session, a link, a root key | Left as it is. The reply holds a secret. The reply was lost, so the client needs a new one, and a stored reply would be a stored secret |

The replay of a signed create has no earlier write to name. Its rule is in
[The replay of a create](#the-replay-of-a-create).

| Mechanism | Where it is used | Standing here |
|---|---|---|
| The write names the version of what it replaces | Kubernetes and etcd (`resourceVersion`, a name as the id), Sui owned objects, Bitcoin outputs | Chosen. The form was `replaces` on 2026-11-29 and is the version of the entity since 2026-11-30 |
| A counter for each identity or session | Ethereum, Stellar and NEAR account nonces; Raft client sessions; the Kafka idempotent producer; TigerBeetle client sessions | Not chosen. A user writes from several tabs and agent sessions at once, each write must take the next number, and a gap blocks the writes behind it |
| A random id and an expiry, with the ids kept until they expire | Solana (a recent blockhash, about 60 to 90 seconds), Aptos orderless transactions (60 seconds), Cosmos unordered transactions (10 minutes by default), FoundationDB automatic idempotency | The form proposed for a create, with the author's signed time as the expiry and the hash of the create as the id. The state is bounded by the window, and it is part of the state a snapshot start is checked against |
| A random key and the stored reply | Stripe-style APIs, the IETF `Idempotency-Key` draft | What `request_id` was. Removed |

- The other candidate for a signed create was an id chosen by the client,
  with a rule that an id is never used twice. It was set aside on 2026-11-30.
- The chains that began with a counter for each account have added a form
  without order: Aptos and the Cosmos SDK in 2025. Solana had none from the
  start.
- The statements about other systems are from a web search on 2026-11-29 for
  Aptos, Cosmos, Solana, FoundationDB and the IETF draft, and from memory for
  the rest.

### What the author signs

Decided by the user on 2026-12-03: the author signs a write event and not
each mutation. The docs and the data model shapes are set up for this form.
Signatures are not built. See
[Signatures](one-write-endpoint.md#signatures) for the reasoning.

```text
signed input = H( author kind, author id, session, author time,
                  for each mutation: H(mutation header), H(mutation body) )
```

| Point | Statement | Standing |
|---|---|---|
| The unit | One signature for each write event. A write is one decision of one author: a move is a clone, its referrers and a delete, and no subset of them is a signed statement | Decided 2026-12-03 |
| Over hashes | The input holds the hash of each header and each body, so a holder sent the hash of a body in place of the body checks the signature | Decided 2026-12-03 |
| Placeholders | Every id that a create in the event assigns is replaced by the position of that create, wherever it occurs in the event. The leader assigns the ids and a checker reverses the substitution | Agreed 2026-12-03 |
| Who checks | A consumer of blocks: the leader at acceptance, a verifier, a distributor. A consumer of a state tree does not, and a leaf holds no signature | Decided 2026-12-03 |
| The bytes | The stored header and body are the bytes the author sent, with placeholders unresolved and no field the server fills. The signed bytes and the stored bytes are then the same, and no canonical encoding is needed for signing | Proposed in [Stored bytes as signed bytes](one-write-endpoint.md#stored-bytes-as-signed-bytes). Not confirmed |

The form agreed on 2026-11-30, a signature for each mutation over the entity,
follows. It is kept as the record of the previous form.

| Point | Statement |
|---|---|
| The signed input | The version, the author's time and the canonical encoding of the entity |
| The encoding | One canonical encoding on every side: the client that signs, the leader, and a node that checks. It is part of the protocol |
| Prune rules | A few rules name what the server sets, and that is left out of the signed input. The rules are part of the protocol |
| The id | Left out at version 1. The leader assigns the id of a create. From version 2 the author knows the id and it is inside the signed input |
| `volume_id` | Inside the signed input. A create leaves it absent, and the author of a clone states it (see [Clone](../engineering/api.md#clone)) |

- A checker builds the signed input from the entity it holds: it applies the
  prune rules and encodes. The logged bytes are not the signed bytes, and a
  leaf of a tree can hold an entity as a typed value.
- The leader can write a field the author did not send, where a prune rule
  names it. The id of a create is the one case known. The user expects there
  may be others for data the server adds, which only the leader's signature
  then covers.
- This replaces the position of 2026-11-23, that the stored bytes are the
  signed bytes and are never encoded again. That position rested on protobuf
  encoding not being canonical.

What it costs, not worked through:

- The encoding is fixed by the protocol: the order of fields, what is left
  out when it is a default, and what happens to a field a build does not
  know. A checker on an older release that drops an unknown field fails the
  check, so unknown fields are kept or the encoding is named by the protocol
  version.
- A change of the encoder or of a prune rule is a change of the protocol.
- Proposed here: the rules stay few and general, such as the id at version 1.
  A list of server-set fields for each type is avoided.

### The time of a block

Until 2026-12-07 the header of every event stated the leader's clock, and
the time of a block was read from its last event. The user stated the
change that day: the time is at the level of the block alone, the write
metadata of an entity may still carry it as a copy, the same for every
write of a block, and the engine gives the metadata of the last block as
one struct through one method, as a step towards the minimum materialised
state of `datamodel/state_trees/min_materialised_state.dm`. It is built as
part of storage format 7 ([api.md](../engineering/api.md#a-block)).

| Decision | Standing |
|---|---|
| `Block.time`, no time of the leader in the header of an event, `acceptance.time` and `created_time` as copies of it | Stated by the user |
| `BlockMeta {block_seq, epoch, time, seal}` and one method, `Engine.Head()`, in place of `LastBlockSeq`, `LastBlockTime`, `LogBytes` and `Heads` | Stated by the user. The name `Head` and the fields were chosen by the assistant |
| The size of the log is beside the block in `state.Head` and not in `BlockMeta`: it depends on the encoding of a block file and no hash is over it | Chosen by the assistant |
| The time of a block is an input of the hash of each stream the block writes, after `block_seq` | Chosen by the assistant. Without it nothing would hold the time, since no header states it |
| The conversion is part of the one to format 7, which sealed every block again already. A block whose events are of different times refuses it | Chosen by the assistant. The flippingcopilot log holds no such block |
| The clock is read once when a block is opened, so the operations of a block of several operations read one time | Chosen by the assistant. A block holds one operation in production |
| A `BlockFrame` states its block as a `BlockMeta`, and `CoreFrame` and `ReportedFrame` state no `write_seq` | Chosen by the assistant and not confirmed. The assistant had said it would leave the frame and then read "the full refactor" as including it |
| The seal in a frame sends the hash of the log of each stream to every viewer and in the JSON form an agent reads | A consequence of the row above, not confirmed. A viewer checks nothing against it |
| `state.Trees` hold no block number: the head of the engine is the block they are at | Chosen by the assistant |
| `author_time` stays in the header and equals the time of the block | Unchanged. No author states a time of its own yet |
| No law that the time of a block is at or after the time of the block before | Not adopted. The assistant proposed it, and the flippingcopilot log has 93 blocks (among blocks 1562 to 2773) whose time is before that of the block before, two of them at time 0, from the conversions of earlier releases. A law from a later block on, or a clock that never goes back in the engine, is open |

## Storage

### Block log

The block log holds recent blocks. On the leader these include blocks the
standby has not yet received.

- Blocks are appended to chunk files. A chunk is named by a counter that is
  local to the node. The leader and the standby do not need the same chunk
  files.
- A chunk holds about a day of writes. A size cap as well is proposed, so that
  the scan at start stays short on a busy shard.
- A block is one write call and one sync, for every tenant and stream in it.
  It is the only synchronous write.
- The leader sends a block to the standby after its own sync returns. The log
  of the standby is then a prefix of what the leader has written durably.
- A new chunk is created and its directory synced before the first block goes
  into it. A chunk that was rolled is not appended to again. The first version
  does not preallocate or reuse files.
- A leader that was replaced removes the blocks that hold a void tenant block
  and keeps them aside. They are whole blocks at the tail. Only the block log
  is ever truncated.
- A chunk is finalised once the standby has reported the blocks in it. A chunk
  is deleted once every tenant block in it is in a compacted file.
- The scan at start builds an index in memory from a tenant to the place of
  its recent blocks.

### Record layout

Raised by the user on 2026-11-29: the frame is around each tenant block, and
the version is at the level of a tenant block. The details are proposed and
not confirmed. The note fixed before only that a record is a header, a payload
and two checksums (see
[Torn writes and storage faults](#torn-writes-and-storage-faults)).

```text
record                               one tenant block
  version      u16                   the protocol version of the tenant at this block
  length       u32                   of the payload
  header_crc   u32                   over version and length
  payload      length bytes          the encoded Block
  payload_crc  u32                   over the payload

the log of a tenant                  record*

outer block                          one write call, one sync; the managed service
  outer header                       in a frame of the same form
    entries: [](tenant, block_seq)   the records that follow, in order
  record*                            one for each entry, unchanged
```

- A record is the unit that is stored, sent to the standby, moved to another
  shard and copied by compaction. Its bytes do not change on the way, and
  each holder checks the same checksum.
- The log of a tenant is a sequence of records. The design of the format is
  stated for one tenant.
- The framing fields are fixed width and are not in the encoding of the data
  model, so the version and the length are read before anything is decoded.
- The checksums do not repeat the seal. A stream hash is checked with the
  head before it. A checksum is checked alone, which is what the scan at
  start needs.
- A record names no file, offset or number. Its place is bound by what it
  holds: the block continues the `block_seq` and the chains of its tenant.
- Damage to one record is damage to one tenant.

The version:

- One number is proposed. It names the encoding of a block and the rules the
  block was built under, which is the protocol version of
  [the write-log note](write-log-state-hash-and-protocol-version.md).
- It is for each tenant block because tenants of one shard upgrade apart, and
  a record moves between files and shards. A version in a file header cannot
  describe a file of several tenants.
- It is in the frame so that a reader stops on a version it does not know
  before it decodes.
- A version is activated by position: the first block that carries the new
  number.
- It is proposed as an input of the signed value, as the tenant id is. The
  frame is outside the signature, and the leader should be bound to the
  rules it states.
- A node that starts from a snapshot reads the version from the record of the
  last block.

The outer block:

- It is a header and the records. The header has its own frame and checksum.
  No checksum covers the whole.
- An outer block is whole when its header and every record it lists are
  valid. A torn outer block is truncated at its header, with the records of
  it that are whole. None of them was acknowledged, and the state store holds
  one transaction for the outer block.
- The header is needed for that rule. Pages of one write call can reach the
  disk out of order, so a bad record followed by a good one inside the last
  write call is a torn write and not damage. The header marks where the call
  began and how many records it held.
- An entry holds the tenant and the block number, to place a record without
  decoding it. Both are checked against the record: the block number against
  the block, and the tenant against the signature.
- Whether a self-hosted cluster writes an outer header with one entry or
  records alone is open. Records alone need no header: each write call holds
  one record.
- The checksum function, a magic number for a record or a file, and the
  format of a compacted file are open.

### Compaction

A separate process compacts finalised chunks into permanent files for each
tenant and stream.

- The compacted format is free to regroup, index, and compress. It must
  reproduce the stream blocks of each chain exactly, with their boundaries.
  The chain and the author's signature are over the hashes of the stored
  headers and bodies, so compaction keeps those bytes (see
  [What the author signs](#what-the-author-signs)).
- Compaction is deterministic. The boundary of a file is a function of the
  stream blocks of its tenant alone, such as a count of `write_seq` or a total
  of bytes. Time and the write block a tenant block arrived in have no part
  in it. The files
  are identical on every replica. Replicas compare file hashes, and one upload
  to a bucket serves all of them.
- A compacted file is the unit for checksums, compression, archiving, and
  pruning. It carries the `write_seq` range, the block range and the entity
  types it holds, so a scan for one type skips files.
- The end of the compacted files of a tenant is the point it is compacted to.
  No separate record holds it.
- An index by entity is a derived structure. It is not part of the format.
- Sealed files are compressed with zstd. A columnar layout is not used for the
  source of truth, because it re-encodes payloads and makes ordered replay and
  point reads worse.

A spare, or a standby that is too far behind for the block log, receives the
compacted files of each tenant and the chunks that follow. It applies a tenant
block only when its block number is past what it holds for that tenant, so
the cut needs no alignment and nothing is frozen or copied.

### Torn writes and storage faults

An append-only log needs no separate write-ahead log. A torn write cannot
damage data that was already written. The block log is in effect the
write-ahead log of the state store.

A record is a header, a payload, and a checksum of the payload. The header
holds the length of the payload and a checksum of the header.

| Rule | Statement |
|---|---|
| Each record has a length and a checksum | On start the last chunk is scanned from its beginning and truncated at the first record that fails. A write is acknowledged after the sync returns, so a torn record was never acknowledged |
| The header and the payload are checked separately | A damaged length is found before that many bytes are read |
| A torn tail is told from damage | A bad record that is followed by good ones is disk damage. So is a log that ends before the block number the state store holds for a tenant, when no control entry voids the difference. Damage is repaired from the standby or the backup, or the node stays down. It is never truncated |
| A record is bound to its place | A tenant block continues the block number of its tenant, and its signed stream heads follow from the heads before it. Bytes left from another place do not pass |
| A failed sync is fatal | The process stops and start decides. The bytes can be partly or fully on disk, and a second sync can report success without writing them |
| The last block is written again at start | After a restart of the process alone, the page cache can show bytes that never reached the disk. The last block is written again and synced before it is treated as accepted |
| The directory is synced | After a file is created or renamed |
| A compacted file is checked by its hash | It is written under a temporary name, synced, and renamed, so it exists whole or not at all. A damaged file is fetched again |

Start runs these steps.

1. Scan the last chunk from its beginning.
2. Stop at the first record that fails. If no valid record follows it,
   truncate there and sync.
3. Write the last good block again and sync.
4. Apply each tenant block whose block number is past the row of its tenant
   in the state store.

A scan backwards from the head, and an offset in the marker to start the scan
from, were discussed and set aside. The bytes at the end are the ones that
cannot be trusted after a torn write, and a scan of a day of writes is cheap.

An in-process retry after a failed sync was discussed: write the block again
and sync again. It is set aside for the first iteration. It is a second
recovery path that runs only when a disk misbehaves, and start has to handle a
crash during a sync in any case. The behaviour after a failed sync differs
between filesystems and was not verified.

### State store

The state store is derived from the log and can be dropped and rebuilt.
Litestream is not needed, because the backup is the stream of events.

Agreed on 2026-11-28: SQLite is not the state store in the end state. The
tables are dropped completely. The state is held in materialised data
structures in memory, each made to check efficiently that one law or
constraint of the data model is not violated. The projection tree is already
a structure held in memory beside the tables.

- SQLite remains the state store until those structures exist. Everything in
  this section that names a SQLite file, a tenant column, a table or a row is
  agreed for that interim and for no longer.
- What does not depend on SQLite stays: the append to the block log is the
  commit point, state is applied when a block is committed, and the state can
  be dropped and rebuilt from the log.
- The structures, the order in which the tables go, and the time are not
  decided.

Not discussed, and open:

- A start is then a load of a state snapshot and a replay of the log after
  it. The snapshot needs a format. A snapshot is checked against a state root
  (see [Streams](#streams)).
- Everything that is read from the tables today is held in memory or read
  from elsewhere: the version history, the status history rows, the chunk
  records, and the snapshot that opens a browser's event stream. Bodies behind
  handles are one way to keep what is seldom read on disk (see
  [Bodies behind handles](node-projection-tree.md#bodies-behind-handles)).
- What takes the place of the applied marker, the row of each tenant.

The interim, while SQLite is used:

- The append to the block log is the commit point.
- State is applied when a block is committed. A read or a validation sees no
  lag.
- There is no transaction across the log and the state store.
- A shard has one SQLite file for all its tenants. A file for each tenant was
  set aside, because each file is a separate sync.
- The file runs in WAL mode with `synchronous=NORMAL`. SQLite then syncs at a
  checkpoint and not at each commit. After a power loss the file is consistent
  and can lack its last commits. With `synchronous=OFF` a power loss can
  corrupt the file, and the marker in it cannot be trusted. This is SQLite's
  documented behaviour and was not tested here.

The tenants share tables through a tenant column. Tables for each tenant were
set aside.

- SQLite loads the whole schema on every connection. About 30 tables for each
  of 10,000 tenants is several hundred thousand entries to parse and hold.
- A new tenant would be a schema change, which makes every connection prepare
  its statements again.
- A table name cannot be a bound parameter, so each query would be a string
  for each tenant.

With the column:

- `tenant_id` leads every primary key and every index. The rows of a tenant
  are contiguous.
- The tenant is bound inside `*pq.Queries`. A `Queries` value serves one
  tenant and adds the id to every statement, so domain code has no tenant
  argument.
- Id counters are for each tenant.
- A self-hosted cluster uses one fixed tenant id and the same schema.
- An existing cluster converts by a rebuild from its log.
- A test scans every statement in `pq` for the column, and the suites run with
  a second tenant that holds different data.

The applied marker is the row of each tenant.

- A tenants table holds, for each tenant, its last block number, its epoch,
  and the `write_seq` and the head hash of each of its streams.
- The row is written in the same transaction as the rows of the block. It
  was to replace the `global_seq` table. That table is gone since
  2026-12-02: the last row of `blocks` is the position of the log.
- At start a tenant block is applied when its block number is past the row. The
  apply step folds the logged mutations. It does not run an operation or the
  scheduler. The standby uses the same step.
- A single row with a block number, an epoch, and a hash was agreed first. It
  was replaced when the block lost its number. The hash was kept as a guard
  against a log and a state file that do not belong together, and the stream
  heads of the row now serve that purpose.

The state store can be ahead of the log in one case. SQLite cannot undo a
committed transaction, so a leader that was replaced holds void blocks in its
tables after it has removed them from its log.

- A row that is past the fork point of its tenant, or whose heads differ from
  the log at that block, means the rows of that tenant are deleted and
  replayed.
- A periodic copy of the file, to shorten a rebuild of the whole store, is
  proposed.

### Slower sync of derived state

Stated by the user on 2026-12-02 as a possible pattern.

- A block is synced to disk at once.
- A state tree is held in memory. Its snapshot is synced at a slower rate
  than blocks.
- The indexes that serve queries over the stored data are synced at a slower
  rate as well. Until a sync, the changes to the tree and to the indexes are
  held in memory alone.
- A start loads the snapshot and replays the blocks after it. An index that
  is behind catches up by the same replay.
- Throughput is then bounded by the sync of blocks.

Two limits were noted in the discussion.

- The time of a start grows with the number of blocks since the snapshot. The
  interval between snapshots bounds it, and a standby has to replay as fast
  as the leader writes.
- The work of the fold on one thread is the next bound after the sync. The
  snapshot is the lesser cost, because a leaf written many times between two
  snapshots is written to disk once.

Databases defer the write of an index in the same way. They differ in whether
the change to the index is in the log or is derived again on replay. The
statements are from memory and were not checked against sources.

| System | Synced at commit | The index on disk | After a crash |
|---|---|---|---|
| PostgreSQL | The log, which holds the row change and each change to an index page | Written later by the checkpointer | Replays the logged index changes since the last checkpoint |
| MySQL InnoDB | The same | The same. Changes to secondary index pages that are not in memory are queued and merged later | The same |
| Stores built on a log-structured merge tree | The log | Rows and indexes are in a table in memory that is written out in bulk | Replays the log into memory |
| SQL Server tables held in memory | A log of row changes | Never written | Rebuilds every index from the data and the log |
| VoltDB, Redis | A log of commands, with snapshots at intervals | Written with a snapshot alone | Loads the snapshot and replays the commands |
| Datomic | The log | Index trees are rebuilt at intervals. Recent changes are in an index in memory that a query merges in | Rebuilds the index in memory from the tail of the log |
| Elasticsearch | A log for each request | Index segments are committed rarely | Replays the log |

PostgreSQL makes a row and its index changes one unit in the log and not in
the data files. The pattern above is that of the last four rows: the log holds
the logical change and everything else is derived.

### Replay

1. Read, decompress, and verify the checksums and the chains, in order.
2. Filter on the fixed header of a record.
3. Decode payloads in parallel, keeping the order.
4. Apply in order on one thread.

A full rebuild folds in memory and writes the state in bulk at the end.

## Write path

`*pq.Queries` remains the seam between domain code and the state. Domain code
calls its methods to read, and writes through the block it is passed. What is
behind it can change from SQLite to other structures without a change to a
call site.

### The engine and a write operation

Sketched by the user on 2026-12-02 and built the same day on SQLite.
[The engine and a write](../engineering/api.md#the-engine-and-a-write)
describes it. Not built from the sketch:

- A block does not hold the writes of several operations in production. The
  decision is `Block.shouldFinalise`, which cuts a block after every
  operation that wrote. Agreed by the user on 2026-12-02: a block can hold
  the events of several operations, and the one change needed for that in
  production is the decision in `shouldFinalise`. The tests cut a block
  after several operations through a test seam (`Engine.HoldCut`).
- An operation still reads through `*pq.Queries` on SQLite and not from the
  trees.
- The error on the channel of `QueueOperation` is kept for a failure of the
  store that is reported and not fatal, such as a full disk. Today a storage
  error stops the process.

### Commit and the block

- A write returns to its caller once the block that holds it is durable and
  published.
- A block is one transaction in the state store. Built: the engine's block
  holds its `*sql.Tx`, opened by its first operation and committed at the
  cut, after the row of the block is written. A write whose operation
  rejects has touched nothing (see
  [Mutation contract](#mutation-contract)), and the write is left out of the
  block. No savepoint is needed for a write.
- A write edits the projection tree of its tenant in memory as it writes the
  tables.
- The bytes of a block are built in memory. Before the append the log has
  nothing to roll back. A block that is abandoned is a rollback of the
  transaction.
- A reader on another connection sees the state before the open block.
- A write is validated against state that includes the earlier writes of the
  same block. A block is atomic, so a write never survives without the writes
  it was built on.
- Validation before the lock runs against committed state, with the cheapest
  checks first.
- One transaction is open on one connection, so one operation runs at a time
  in a shard. At half a millisecond for each, a shard carries about 2,000
  writes a second. The figure is a guess.

### The block a mutation function writes to

Direction from the user on 2026-11-29. The details are proposed.

- A mutation function is passed the `Block` of its tenant while the block is
  being prepared.
- The block gathers the write events of the functions that run before the
  cut. It holds them by stream, in the stream blocks it will be written as.
- A mutation is placed by its entity type. The stream of a mutation is a
  fixed function of that type, so a mutation function does not name a stream.
- The mutations a function writes to one stream as one author form one event.
  A function that writes two streams, or that also applies a reaction of the
  primary, leaves two events or more.
- Nothing in the log groups the events of one function. They are in one
  block, and a function that returns an error leaves none (see
  [Mutation contract](#mutation-contract)).
- A cut falls between two mutation functions and never inside one.
- The earlier statement that `Commit` keeps its signature, with `q.Apply` as
  the one call of domain code, no longer holds. Since 2026-12-02 an operation
  is passed the block and calls `b.Apply` (see
  [The engine and a write operation](#the-engine-and-a-write-operation)).
- Built on 2026-12-02 as `pq.BlockWriter`: the block holds its events by
  stream, a mutation is placed by its entity type, and the mutations one
  author writes to one stream in one operation form one event.

### Mutation contract

A mutation is a write operation of the engine, named the `mutate` function of
a commit until 2026-12-02. Until that day an update trigger was one as well;
triggers are removed, and the scheduler is a step of the engine's cut.

| Rule | Statement |
|---|---|
| A rejection means no touch | An operation that rejects has not written a table, staged a change, or edited a tree |
| Validation is first | Every check runs before the first touch |
| The operation updates the state | Stated by the user on 2026-12-02: the contract is that an operation leaves the state trees updated. That every operation does it through `b.Apply` is an implementation detail and not a boundary |
| Constraints are a backstop | A UNIQUE or CHECK constraint in the schema is never the check that rejects a request |
| No error after a touch | Nothing after the first touch of an operation returns an error. The scheduler has no error return. A storage failure stops the process |
| A storage error is fatal | Stated by the user on 2026-12-02 and built: any storage IO error stops the process, on a read as well as on a write. An error an operation reports therefore means the write is rejected |
| No cancellation | Until 2026-12-02 the first `q.Apply` checked the caller's context. A queued operation now runs whether or not its caller still waits |

- The pattern is agreed for the current code and for the store that replaces
  SQLite.
- Most operations have this shape today. They validate and end with
  `b.Apply`.
- The engine has no check that detects a violation, and it does not see a
  rejection. An operation that reports a rejection after it wrote has its
  write kept and published. Until 2026-12-02 the tables rolled back and the
  trees kept the edit. Tests cover the contract.

- The scheduler's trigger returned storage errors and "scheduler did not
  stabilize deployment", and either stopped the process. Since 2026-12-02 the
  scheduler returns no error and the guard is removed. The user's reasoning:
  the scheduler's logic is deterministic and cannot be rejected.
- With SQLite as the state store, a storage call can fail at a validation
  read, inside `b.Apply`, in the scheduler and at the commit. With the state
  held in memory the sync of a block is the one storage call.
- State held in memory, such as the projection tree, can then be edited by a
  mutation with no undo record. A process that stops rebuilds it at start.

### Validation against staged state

This is a stated direction and not planned work.

- Validation before the lock runs against the committed state at a block S.
- A check under the lock then reads only the staged state of the open block.
  A value that must be unique, and that passed the check before the lock,
  needs a lookup in the staged state alone.
- The staged state needs a formal definition first.
- Blocks can commit between the read at S and the lock. The check under the
  lock therefore also covers the writes committed after S. A window in memory
  of the keys that recent blocks touched, indexed by block number, would serve
  that. A write whose S has left the window validates again in full. This
  point was raised in the discussion and is a proposal.

### What cuts a block

No choice is made. Three triggers were listed first.

- A time after the block was begun, such as 10 ms.
- A write that could conflict with a write already in the block, such as a
  second update to one deployment. It cuts the block and is rejected.
- A count of writes.

A pending block would be started only by a write that passed validation, so a
block holds at least one valid write.

A second proposal followed.

- A block is cut when the previous sync returns, or at a size cap. A write to
  an idle log forms a block at once, and a batch grows with load. A fixed time
  adds that time to a lone write.
- No conflict rule. A second write to one deployment is valid or not against
  state that includes the first, and `expected_block_seq` catches a conflict
  between users. A rule on overlap would reject two status reports for one instance.
- Validation before the lock is advisory, because state can change before the
  lock. A block with no writes is not written.

### Order at a cut

0. Run the scheduler step over what the block marked. This is the target.
   Until it is built the mutation functions have already applied their
   reconcile (see [The scheduler](#the-scheduler)).
1. Hash the projection tree of each tenant in the block and sign each tenant
   block.
2. Append the block and sync.
3. Commit the state store transaction, with the rows of the tenants.
4. Send the block to the standby. In the withheld mode, wait for its reply.
5. Publish to workers and release the callers.

A write marks what it changed in the projection tree. The hashes are computed
once at the cut.

The state store commits before the standby replies, because the block is
accepted locally once the sync returns.

| Failure | Standing of the block | Action |
|---|---|---|
| Before the append | It does not exist | Roll back the transaction, fail the callers, continue |
| During the append or the sync | Unknown | Stop the process |
| After the sync returned | Accepted | Never roll back. Stop the process and replay at start |

- A block that is abandoned before the append has already edited the
  projection trees of its tenants. Rolling back the transaction does not undo
  those edits. Whether the trees are rebuilt or the process stops is open.
- The standby cannot hold a block whose sync failed on the leader, because
  the leader sends after the sync.
- A caller of a block that was in the second row gets an unknown outcome, and
  not a failure. The caller reads the entity, or sends the request again and
  is refused if the first attempt was applied (see
  [Idempotency](#idempotency)).
- At start a complete block is kept. A failed sync whose bytes reached the
  disk looks the same as a sync that returned before a crash, and that block
  can have been sent on.
- A failed commit of the state store, such as a full disk, leaves the log
  right and the tables behind. The log is never truncated to match the tables.
- A failed sync usually means a failing disk. The elector will often promote
  the standby while the node is down, and the control entry then decides which
  blocks stand.

## Tenancy

| Layer | Self-hosted | Managed | Shared code |
|---|---|---|---|
| Tenant runtime: fold, state, handlers, compacted files | One instance | One for each tenant | Yes |
| Host: block log, replication to the standby, apply | One tenant with a fixed id | Many tenants | Yes |
| Tenant management: provisioning, moving a tenant, routing, quotas, billing | Absent | Present | No |

- The replication and storage path is the code with the most risk. One
  implementation is tested by both kinds of deployment.
- The tenant runtime does not know that other tenants exist. The host hands it
  only its own committed writes, and a `Queries` value that is bound to its
  tenant.
- Tenant management is a separate binary that links the same packages.
- The shared layers differ in who signs the control stream. A self-hosted
  cluster with no elector has only the admin's signature.

## Implementation

Go has what the design needs: SHA-256 and Ed25519 in the
standard library, a full sync through `os.File.Sync`, `klauspost/compress` for
zstd, and `testing/synctest` for tests with a simulated clock. A replicated
elector can embed `etcd-io/raft`. The work is in correctness and not in the
language.

### Testing

- The custom parts are written as state machines driven by messages and
  ticks, as `etcd-io/raft` is. A whole node then runs under a simulator that
  injects network, clock, and disk faults from a seed.
- A model checker checks the design. The simulator checks the code.
- Replicas compare the state hash at checkpoints. A difference shows damage
  or a fold that is not deterministic.

### Prior art

TigerBeetle uses Viewstamped Replication, a deterministic simulator for its
whole cluster, handling of storage faults in the manner of protocol-aware
recovery, and upgrades that the primary coordinates through consensus. Its
consensus is not a reusable library. The techniques that apply here are the
storage fault rules above, the simulator, the upgrade through the log (see
[Protocol version](write-log-state-hash-and-protocol-version.md#protocol-version)),
and a request number that makes a retried request apply once.

## Options set aside

| Option | Reason |
|---|---|
| A sequence counter for each stream and no counter of the tenant | A single order orders streams against each other without a reference from one to another. Both counters are kept (see [Numbers](#numbers)) |
| A number for each write of a tenant | The state moves in tenant blocks (see [Numbers](#numbers)) |
| A permanent root log | See [No permanent root](#no-permanent-root) |
| One stream for each operation | An operation that spans streams produces an event in each, in one block |
| Segment files for each stream written at commit | A block that touches several files needs several syncs that are not atomic together |
| A paged single file for the log | An append-only log in a paged file needs its own allocator. Paged storage suits the state store |
| A columnar source of truth | See [Compaction](#compaction) |
| A number and a hash chain for the write block | See [Blocks and tenants](#blocks-and-tenants) |
| A SQLite file for each tenant | Each file is a separate sync |
| Tables for each tenant in one SQLite file | See [State store](#state-store) |
| An in-process retry after a failed sync | See [Torn writes and storage faults](#torn-writes-and-storage-faults) |
| A savepoint for each write of a block | See [Mutation contract](#mutation-contract) |
| One head that combines the chains of a tenant's streams | The signature covers every head at one block, and a stream is pruned without the others |

## Open questions

- Is the log of a tenant one file or a directory of files? One file for each
  tenant was a stated preference.
- What cuts a block (see [What cuts a block](#what-cuts-a-block))?
- What is the size cap of a chunk, and which function of a tenant's stream blocks
  sets the boundary of a compacted file?
- Which entity types use `Append`? Answered on 2026-12-02: none. The kind is
  dropped from the model, which the user agreed.
- How long is the block log kept after compaction, for a standby that is
  slightly behind?
- What finalises a chunk while a shard has no standby? A manual promotion of
  a copy that is further behind can void blocks that were already compacted.
- Does a block hold one write in a self-hosted cluster, or are status writes
  batched there too?
- What replaces SQLite as the state store, and when? Answered in part on
  2026-11-28: structures in memory made for the laws of the data model. The
  structures and the time are open (see [State store](#state-store)).
- What abandons a block before the append, and is the projection tree then
  rebuilt or does the process stop?
- How does the author's signature name the key that made it?
- Is the window for a create confirmed, and how long is it (see
  [The replay of a create](#the-replay-of-a-create))?
- Which fields does the server set, beyond the id of a create, and is a prune
  rule needed for each (see [What the author signs](#what-the-author-signs))?
  The survey of 2026-12-03 lists them in
  [Normal form](one-write-endpoint.md#normal-form).
- Where does a signature on a request, as opposed to an entity, go?
- Is the `Block` passed to a mutation function beside `q`, or does `q` hold
  it (see
  [The block a mutation function writes to](#the-block-a-mutation-function-writes-to))?
- Does a scheduler step before the cut run for every tenant block, or only
  for one that marked something?

## Sources

- [TigerBeetle docs: architecture](https://docs.tigerbeetle.com/about/architecture)
- [TigerBeetle docs: safety](https://docs.tigerbeetle.com/concepts/safety/)
- [TigerBeetle docs: upgrades internals](https://docs.tigerbeetle.com/about/internals/upgrades)
- [Jepsen: TigerBeetle 0.16.11](https://jepsen.io/analyses/tigerbeetle-0.16.11)
