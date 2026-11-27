# Event log storage: blocks, streams, and compaction

This note records a discussion about the storage that replaces SQLite and
Litestream as the source of truth: the shape of a write, the block log that
Raft works on, the streams of a tenant, and the compaction of blocks into
permanent files.

This note extends the write contract in
[../engineering/api.md](../engineering/api.md). The rules of the log and its
state hash are in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md).
Replication and the acceptance rule are in
[primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md).

## Status

Nothing in this note is implemented. No decision has been made to build it.
The note records a discussion held on 2026-11-26 and 2026-11-27. Most of it is
discussion and not an accepted plan.

| Topic | Section | Standing |
|---|---|---|
| An append-only log is the source of truth; the state store is derived and rebuilt at will | [State store](#state-store) | Agreed |
| A write block is the unit Raft works on; a tenant sees only its own events | [Model](#model) | Preferred in the discussion |
| Old blocks are never rebuilt; a block number is local to the host | [Blocks and tenants](#blocks-and-tenants) | Agreed |
| Streams, with a chain and a retention rule for each | [Streams](#streams) | Agreed |
| Statuses stay in the tenant's one order of writes | [Streams](#streams) | Agreed |
| No permanent root log | [No permanent root](#no-permanent-root) | Agreed |
| Chunk files for blocks, and compaction into files per tenant and stream | [Storage](#storage) | Preferred in the discussion |
| One code path for a self-hosted cluster and the managed service | [Tenancy](#tenancy) | Proposed |

The sizes and timings in this note are estimates. Nothing was measured. The
statements about other systems are from memory or from a web search on
2026-11-26.

## Model

```text
type WriteBlock              // the Raft entry; local to the host
  block_no: u64
  tenants:  []TenantBlock    // ordered by tenant_id

type TenantBlock
  tenant_id: u64
  events:    []WriteEvent    // ordered by seq

type WriteEvent
  seq:        u64            // per tenant, shared by all its streams
  time:       u64
  actor:      u64
  request_id: bytes          // idempotency key
  mutations:  []Mutation

Mutation =
  Create { entity_type: u32, entity_id: u64, payload: bytes, author_sig?: bytes }
  Update { entity_type: u32, entity_id: u64, payload: bytes, author_sig?: bytes }
  Delete { entity_type: u32, entity_id: u64, author_sig?: bytes }
  Append { entity_type: u32, payload: bytes }

type AcceptanceProof         // stored beside a TenantBlock, not inside it
  tenant_id, term, seq       // seq of the last event of the block
  stream_heads: [](stream, hash)
  state_root:   hash         // when the state tree exists
  signatures:   [](signer, sig)
```

- A list holds the tenants of a block, not a map. A map has no defined order,
  and the bytes of a block are deterministic.
- `Append` is a row that is only added, such as a status history row. It has
  no entity id to update.
- `request_id` lets a retried write be applied once. A client that times out
  during a change of leader does not know whether its write was accepted.
- The signatures are described in
  [Proof](primary-replication-and-acceptance-rule.md#proof).

### Blocks and tenants

- A block is the unit Raft agrees on. It holds the writes of several tenants.
- A tenant sees its sequence of write events. It does not see blocks.
- `block_no` is local to the host and has no meaning to a tenant's chain. A
  chain is copied to another host, or to a self-hosted cluster, by wrapping
  its events in new blocks. Digests and signatures sit on events and tenant
  blocks, so nothing in the chain changes.
- Old blocks are not rebuilt from permanent storage. Which tenants shared a
  block depends on timing in one host, one tenant's files cannot rebuild a
  block, and pruning removes part of it. Raft needs recent blocks and the
  state as of a block, not old blocks.
- `block_no` is stored on each compacted event as information. It gives the
  mapping from a block to a tenant sequence that a snapshot needs.

One write for one tenant in each Raft entry was also discussed. The library
batches entries and one sync covers a batch, so the throughput is the same.
Blocks are preferred because one block is one sync and one signing step.

A tenant's next write is validated against state that includes its previous
write. Writes are therefore serial per tenant, as under the `Commit` lock.
Tenants proceed in parallel.

### Streams

A stream is a class of entity types with one retention rule. The stream of a
mutation is a fixed function of its entity type, defined by the protocol
version. It is not a field.

| Stream | Entity types | Retention |
|---|---|---|
| Core | Deployments, instances, nodes, spaces, policies, users, secrets, configs, assets | Kept |
| Node-reported | Statuses, log and metrics chunk records | Snapshot and prune |
| Sessions | Personal and agent session tokens | Prune on expiry |

- `seq` is one counter per tenant, shared by its streams. It is the tenant's
  counter and not the Raft index, which every tenant of a host shares.
- Each stream of a tenant has its own hash chain. The hash after an event
  covers the previous hash of that stream, the tenant, the sequence, the time,
  the actor, and the mutations of that event that belong to the stream.
- A write can touch several streams. It stays one event, and compaction
  splits its mutations by stream.
- A stream is pruned only as a prefix. A checkpoint records the sequence it
  was pruned to and the state hash at that point.
- Statuses stay in the tenant's order of writes. They are ordered against
  desired state by sequence, and a write can change core and status
  atomically. A signed stream per worker outside this order remains a later
  option (see
  [Aggregates with other rules](primary-replication-and-acceptance-rule.md#aggregates-with-other-rules)).

### No permanent root

No permanent file lists every sequence. The order of a tenant's writes is
composed by merging its stream files on `seq`.

- After a prune, a sequence that belonged only to the pruned stream appears in
  no file. A replay skips it.
- A gap is told from lost data by the chain of each stream. A missing record
  breaks the chain of its stream, and the chain ends at the head that the
  acceptance proof signs.
- The time and the actor are repeated in each stream's part of a write.

A permanent root log with one record per write and a digest of each stream's
part was discussed and set aside. Its record is about 40 to 45 bytes, most of
it a digest that does not compress. At 100 writes a second that is over
100 GB a year, kept after the content is pruned.

## Storage

### Block log

The block log is the storage Raft works on. It holds recent blocks, including
blocks that are not yet committed.

- Blocks are appended to chunk files, named by the block they start after. A
  size or a count decides the rollover.
- One sync covers a block, for every tenant and stream in it. It is the only
  synchronous write.
- A follower can have an uncommitted suffix replaced after a change of leader.
  Only the block log is ever truncated.
- A chunk is finalised when Raft no longer needs it.

### Compaction

A separate process compacts finalised chunks into permanent files for each
tenant and stream.

- The compacted format is free to regroup, index, and compress. It must
  reproduce the sequence of write events of each chain exactly. The signed
  bytes of a payload are never re-encoded.
- Compaction is deterministic. Its boundaries are set by block number and not
  by time, so the files are identical on every replica. Replicas compare file
  hashes, and one upload to a bucket serves all of them.
- A compacted file is the unit for checksums, compression, archiving, and
  pruning. It carries the sequence range and the entity types it holds, so a
  scan for one type skips files.
- An index by entity is a derived structure. It is not part of the format.
- Sealed files are compressed with zstd. A columnar layout is not used for the
  source of truth, because it re-encodes payloads and makes ordered replay and
  point reads worse.

A new node, or a follower that is too far behind for the block log, receives
the compacted files up to block X and the blocks after X. Raft is told only
that the node holds everything up to X. The cut at X is a prefix of
append-only files, so nothing is frozen or copied.

### Torn writes and storage faults

An append-only log needs no separate write-ahead log. A torn write cannot
damage data that was already written.

| Rule | Statement |
|---|---|
| Each record has a length and a checksum | On start the last chunk is scanned and truncated at the first record that fails. A write is acknowledged after the sync returns, so a torn record was never acknowledged |
| The header and the payload are checked separately | A damaged length is found before that many bytes are read |
| A torn tail is told from damage | A bad record that is followed by good ones, or that is below the committed block, is disk damage. It is repaired from a peer or the backup, and it is never truncated |
| A record is bound to its place | The checksum covers the block number and the previous hash, so bytes left in a reused file do not pass as a record |
| A failed sync is fatal | The process stops and recovers from the log. A retry can lose the data without an error |
| The directory is synced | After a file is created or renamed |
| A compacted file is checked by its hash | A damaged file is fetched again |

### State store

The state store is derived from the log and can be dropped and rebuilt.
SQLite remains the state store for now. Litestream is not needed, because the
backup is the stream of events.

- The append to the block log is the commit point.
- State is applied when a block is committed. A read or a validation sees no
  lag.
- The state store records the sequence it has applied in the same transaction
  as the change. After a crash the tail is replayed from that marker.
- There is no transaction across the log and the state store.

### Replay

1. Read, decompress, and verify the checksums and the chains, in order.
2. Filter on the fixed header of a record.
3. Decode payloads in parallel, keeping the order.
4. Apply in order on one thread.

A full rebuild folds in memory and writes the state in bulk at the end.

## Tenancy

| Layer | Self-hosted | Managed | Shared code |
|---|---|---|---|
| Tenant runtime: fold, state, handlers, compacted files | One instance | One for each tenant | Yes |
| Host: Raft group, block log, transport, apply | One tenant with a fixed id | Many tenants | Yes |
| Tenant management: provisioning, moving a tenant, routing, quotas, billing | Absent | Present | No |

- The consensus and storage path is the code with the most risk. One
  implementation is tested by both kinds of deployment.
- The tenant runtime does not know that other tenants exist. The host hands it
  only its own committed writes.
- Tenant management is a separate binary that links the same packages.
- The shared layers differ in two places: the form of the acceptance rule, and
  who holds the override.

## Implementation

Go has what the design needs: `etcd-io/raft`, SHA-256 and Ed25519 in the
standard library, a full sync through `os.File.Sync`, `klauspost/compress` for
zstd, and `testing/synctest` for tests with a simulated clock. The work is in
correctness and not in the language.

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
| A sequence counter for each stream | A single order orders streams against each other without a reference from one to another |
| A permanent root log | See [No permanent root](#no-permanent-root) |
| One stream for each commit | A write that spans streams is one event, and compaction splits it |
| Segment files for each stream written at commit | A block that touches several files needs several syncs that are not atomic together |
| A paged single file for the log | An append-only log in a paged file needs its own allocator. Paged storage suits the state store |
| A columnar source of truth | See [Compaction](#compaction) |

## Open questions

- Is the log of a tenant one file or a directory of files? One file for each
  tenant was a stated preference.
- What decides the rollover of a chunk and the boundary of a compacted file?
- Which entity types use `Append`?
- How long is the block log kept after compaction, for a follower that is
  slightly behind?
- Does a block hold one event in a self-hosted cluster, or are status writes
  batched there too?
- What replaces SQLite as the state store, and when?

## Sources

- [TigerBeetle docs: architecture](https://docs.tigerbeetle.com/about/architecture)
- [TigerBeetle docs: safety](https://docs.tigerbeetle.com/concepts/safety/)
- [TigerBeetle docs: upgrades internals](https://docs.tigerbeetle.com/about/internals/upgrades)
- [Jepsen: TigerBeetle 0.16.11](https://jepsen.io/analyses/tigerbeetle-0.16.11)
