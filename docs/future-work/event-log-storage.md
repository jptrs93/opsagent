# Event log design

For current behaviour see [cluster state](../../user-docs/src/routes/design/cluster-state/+page.svelte),
the [Rust block log](../engineering/block-log-appender.md) and
[backup implementation](../engineering/primary-log-backup.md).

## Model

The [block contract](../../datamodel/block/block.dm) defines the signed
inputs and hash chains. The [self-hosted build](../../rust/crates/primary/README.md)
checks Ed25519 seals against the leader that the control state names.
Use a trusted restore source and confirm the tenant ID and expected
head. [Independent verification of client writes and freshness](signed-writes-and-verification.md)
remains open.

### Tenant identity

The tenant ID is the control head of the founding
[control decision](../../datamodel/entities/core/control_write.dm). The
random nonce of its [`ClusterIdentity`](../../datamodel/control/policy.dm)
distinguishes clusters founded by the same keys.
The identity remains stable across moves and is an input to every block
seal. Verify a detached seal against the tenant and its authorised leader.

### Numbers

Use the tenant block sequence for replay and the global write sequence
for the position of a write within that tenant. Keep both independent of
physical grouping. A standby can receive different groups from the same
tenant history.

### Streams and writes

Use the [write contract](../../datamodel/protocols/client/writes.dm) and
[event header](../../datamodel/block/block.dm) when deciding what a
verifier must reconstruct. Replay applies accepted mutations. Repeating
a scheduler decision or a request can produce a different result.

### Redacted history

[Member replay](../../rust/crates/runtime/README.md#node-subscriptions)
sends the reported head digest and each write affecting core state.
Mixed writes retain all mutations with `unredacted` and `commitments`.
Decide how [verifiers](signed-writes-and-verification.md#verifier-nodes)
establish completeness and what a [distributor](node-projection-tree.md#distributors)
may see. The current protocol trusts the primary.

#### Signatures apart from what they sign

Keeping a signature hash can preserve chain verification after removing
the signature itself. It loses the evidence needed to check authorship.
Retain the full [control sequence](../../spec/index.html#control-sequence)
with its signatures and the old leader's seal at each handover. Ordinary
event signature retention and retrieval remain open.

### What the author signs

The [planned signature](signed-writes-and-verification.md#signed-mutations)
covers the authored mutations. Preserve their canonical commitments,
including references to create positions, and enough [acceptance evidence](signed-writes-and-verification.md#acceptance)
to verify the resulting versions. Exclude transient request material
such as plaintext secrets and unsealed inner wraps.

Rust [replays resolved mutations](../../rust/crates/engine/src/replay.rs).
The [draft acceptance rules](entity-partitions-and-write-acceptance.md#assignment-and-preservation)
keep resolved references and recover the authored positions from the
ordered write and the operation's typed reference slots. The digest of
the resolved redacted partition alone cannot recover a digest computed
before ID substitution. Keep those slots in the unredacted partition
when redacted readers must check them.
Test later disclosure and checkpoint recovery as well as initial replay.

#### The replay of a create

A signature over an unassigned create can produce multiple IDs even
before deletion. The [draft replay rule](entity-partitions-and-write-acceptance.md#time-and-replay)
uses a five-minute window with no future author time. Remember each
accepted nonce and digest within that window, including in checkpoints.
Review clock skew and choose an independent
[freshness rule](signed-writes-and-verification.md#freshness) for a leader
that stops its clock.

## Storage

### Sparse stream heads

**The durable block log is the source of truth.** Given the pinned tenant
identity, the log from genesis must suffice to reconstruct and authenticate
every committed block without MatDB, including the latest partial interval.
A MatDB sync shortens replay. It never gates acknowledgement or publication.

**Plan.** Sign every tenant block and store every event and leader
signature. Store complete stream heads at genesis, every tenth tenant
block (`block_seq % 10 == 0`) and at leadership boundaries. Count
independently per tenant. MatDB syncs, replay batches and outer log
groups have their own boundaries.

The [logical seal](../../datamodel/block/block.dm) always binds the final
global write sequence and both heads, including unchanged branches. Rust
currently writes both heads on every block. Use a new tenant record
version for the sparse encoding. Keep the outer frame and signature
input unchanged.

With two populated heads of about 72 bytes each and a 66-byte encoded
signature, the estimated average falls from 210 to 80 bytes per seal.
An interval of 20 saves only another 7 bytes and doubles the longest
ordinary interval between proofs. These estimates exclude framing and
extra boundary records.

**Full replay and restart.** From genesis or a trusted state snapshot,
derive the global write sequence and each branch's history hash and state
root. Verify every signature and compare any stored heads with the
derived heads before publishing state. A stored pair of heads alone
cannot start full replay.

[MatDB](../../rust/crates/engine/src/store.rs) is a replay optimisation.
To reuse it, authenticate its last synced seal and match the log anchor
by block number, epoch, time and signature. Compare stored heads where
present. Never use MatDB to extend or repair the log. On a mismatch,
stop recovery until the authoritative history is established.

If the durable log ends at 108, a valid MatDB at 105 lets recovery
replay 106–108. With no MatDB, replay 1–108. Both paths must yield the
same complete seal at 108. Keep that published head in memory for live
delivery and the end of historical replay.

**Leadership changes.** Preserve the outgoing leader's exact signed
parent and the incoming leader's first complete seal. If the parent
falls between tenth blocks, carry its full heads beside the control
decision that opens the epoch so the old log stays append-only. The [handover rule](primary-replication-and-acceptance-rule.md#acceptance-rule)
still uses the exact accepted parent.

### Sparse proofs

Current [redacted replay](../../rust/crates/runtime/README.md#node-subscriptions)
can skip reported-only blocks. It carries a complete proof at genesis,
each core change, each epoch predecessor and the end of each batch.

In the proposed sparse encoding, follow the core chain through every core
write. At each stored boundary supply the global write sequence, complete
core head, reported head digest and leader signature. End a short final
interval with the same evidence captured at the published handoff block.
For example, replay through 127 from 100 verifies at 110, 120 and 127.
A transport batch may split an interval. Advance the verified cursor
and act on events only after checking the interval's endpoint.

The endpoint authenticates the core history through that block. A
redacted reader can check the core history and signed global write position. It cannot
derive the full state root from withheld values or verify intervening
reported history. Keep proofs on both sides of a leadership change.

Live redacted delivery supplies verification evidence for **every**
published block from the in-memory seal, after durability. Version the
replay encoding before omitting proofs at core changes or batch boundaries.
Full replicas continue to verify each signature.

Retaining fewer leader signatures in finalised archives is separate
future work. The initial format retains all signatures.

### State store

The [engine](../../rust/crates/engine/README.md) can rebuild its
materialisation from the durable log. A replacement leader may have
state beyond a fork or heads that disagree with the accepted history.
Define how to locate a trusted checkpoint and verify the tail before
resuming service. Include a damaged state file and a standby with only
a prefix of the former leader's history in recovery tests.

### Compaction

This proposal concerns permanent per-tenant history. The current
[backup objects](../engineering/primary-log-backup.md#object-layout-and-compaction)
carry physical groups.

A separate process would compact finalised chunks into permanent files for each
tenant.

- The compacted format is free to regroup, index, and compress. It must
  reproduce each block exactly, including its global write order.
  Preserve [sparse proof boundaries](#sparse-proofs) and retain a complete
  signed seal at each compacted file end for independent verification.
  Preserve both the accepted history and the evidence needed to verify
  [what the author signed](#what-the-author-signs).
- Compaction is deterministic. The boundary of a file is a function of the
  blocks of its tenant alone, such as a count of `write_seq` or a total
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

## Checkpoint transfer

### State snapshot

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

### Replica admission

A [standby assignment](primary-replication-and-acceptance-rule.md#acceptance-rule)
in the control state authorises a full replica. Match a standby's durable
reference against the accepted leadership epoch, tenant block number and
both head digests. A stale
branch needs a verified common prefix before replay.

### Open distribution questions

- Specify how a redacted receiver verifies what it is owed. A mutation
  header alone lacks the space needed to determine visibility.
- Choose snapshot creator, cadence, retention and reader lifetime.
  Keep enough log to continue from the oldest retained snapshot.
  Decide whether to snapshot only a durable root, how to represent
  dead records and whether to verify chunks as they arrive.
- Decide whether parts use the [backup object](../engineering/primary-log-backup.md#object-layout-and-compaction)
  format, allow overlapping ranges or references, and support raw and
  gzip encodings. Choose between serving closed bucket files and
  compressing local log rows. Define catalogue ownership, checksums,
  final seals and the fallback when a listed file disappears.

## Open questions

- What determines the chunk size cap and the boundary of a compacted file?
- Who can finalise a chunk without a standby? Could a later manual
  promotion invalidate already compacted blocks?
- How long should the original chunks remain available to a lagging
  standby? Coordinate deletion with [retention](areas-of-work.md#pruning-and-retention).
