# The block log appender

The [Rust appender](../../rust/crates/blocklog/src/appender.rs) serves
one or many tenants. The [engine integration](../../rust/crates/engine/src/commit.rs)
runs on the engine threads. The application owns their event loops, the
incoming queues and the signing keys. See the
[host example](../../rust/crates/engine/README.md#shared-log).

## Two independent decisions

A tenant owns a numbered chain. The [self-hosted primary](../../rust/crates/primary/README.md)
signs seals in VerifiedWrites and keeps unsigned heads in TrustedLeader,
except on the block of a leader replacement. One engine thread processes a
bounded batch of work already waiting for that tenant. It seals at the
end of the batch if at least one operation wrote. It sends a complete
record to the appender. There is no cross-tenant request to seal.

The appender owns the active chunk. It takes the first record immediately
and drains the records already queued up to the configured byte limit and
1,023 records. A single larger record goes alone. The record that would
overflow a group goes first in the next group. One vectored write and one
sync cover the whole group, called an outer block. The outer block has
no sequence or chain. An idle log incurs no batching timer.

## Durability and publication

1. The engine computes the global position and both branch heads, signs through the host, and prepares
   the MatDB records. The submitting thread encodes and checksums the
   tenant block. `Committer` retains the prepared records and replies.
2. While this tenant has a sealed block outstanding, new operations for
   it wait in the host. Its engine thread services other tenants.
3. After sync the appender adds all group records to the readable index.
   It sends each participating committer one batch of tenant IDs and
   sequence numbers in log order, then unparks its engine thread once.
4. At the start of each turn the engine drains all available batches.
   With local durability the notice releases the block for application.
   With `require_replica` the committer first forwards the signed block
   to the host's replication route and waits for the named standby's
   signed receipt. Only then does it apply the block to MatDB, publish
   changes and release replies. Other tenants can continue.
5. The engine then admits a bounded batch of inputs and runs one ready
   tenant. Only this step can submit another block, so the preceding
   drain can process at most one block per attached tenant. MatDB sync
   is independent and can cover several applied blocks.

An error before submission discards the tentative batch. A failed write
or sync in the shared appender stops the process. Recovery determines
which complete groups survived. A failed MatDB application after log
durability stops the affected tenant until recovery. The log remains
authoritative.

## Entity encoding

The [full block encoding](../../spec/index.html#mutation-body-encoding)
preserves both partitions of a split entity. The
[codec](../../rust/crates/datamodel/src/block_codec.rs) reads the
complete payload for full replay. A [redacted reader](../../rust/crates/datamodel/src/redacted.rs)
receives the unredacted partition in `unredacted` and the digest of the
redacted partition followed by any custody digests in `commitments`.
Both readers derive the same body commitment and event hash. The state root
still uses the complete logical values.

Protocol 27 changes the split commitments to `OpenDeploy/parts/v2`.
An old history cannot be authenticated by recomputing earlier hashes
with the new codec. Use new test histories for this format. A transition
for existing histories would require versioned replay or a trusted
checkpoint. No migration of signed history is included.

## Storage and restart

The [crate](../../rust/crates/blocklog) depends on neither the engine nor
the generated data model. Its [frame code](../../rust/crates/blocklog/src/frame.rs)
implements the [outer block format](../../datamodel/block/outer_block.dm).
A single tenant uses the same outer header and recovery path.

`Log::open` takes an existing directory and a chunk size limit. The
writer holds an exclusive lock. It rolls between groups, creates each
new file exclusively and syncs its directory. The first implementation
keeps all chunks and requires consecutive sequences from genesis.

[Recovery](../../rust/crates/blocklog/src/recovery.rs) scans closed chunks
strictly and rebuilds the index from the complete records of every chunk.
An invalid final group in the active chunk is truncated as a whole.
A subsequent valid outer header indicates interior damage and stops
recovery. The last complete group of the active chunk is rewritten and
synced before the log becomes available. The tests truncate a group at
every byte and check damage before a second group.

A `Reader` looks up a durable record by tenant ID and block sequence.
Tenant record version 5 adds request nonces and canonical write proof
commitments. The [offline history rewrite](../../rust/crates/history-rewrite/README.md)
upgrades a version 4 log. Its conversion to the control sequence is
**planned**.
The primary checks the version before opening MatDB. During controlled
recovery the engine checks the materialised anchor and the seal of its
head. It authenticates each subsequent block before replay: the control
decision the block opens with, and the seal under the leader of the
resulting control state. Both modes reproduce the history hashes and
state roots. A MatDB head ahead of the log or a mismatched anchor stops
startup for that tenant.

The physical reader indexes complete outer block boundaries and exposes
a durable byte position across chunks. Each sync wakes the
[Rust backup service](primary-log-backup.md) without waiting for remote
storage. The writer keeps a stable physical history ID in `log.id`.

## Future work

- [Sparse stream heads](../future-work/event-log-storage.md#sparse-stream-heads)
  retain each signature and write full heads every ten tenant blocks,
  at genesis and at leadership changes. Version 5 still stores every
  head. Update anchor checks, replica catch-up and redacted replay
  together when introducing the new tenant record encoding.
- Measure group sizes and sync latency on the target drives, including
  the cost of occasional MatDB syncs on a shared engine thread.
- Consider preparing a second block during sync only if the measurements
  warrant it. Applying early would require tracking the durable head
  separately, gating every reader and external effect, and preventing
  MatDB sync from advancing beyond the log.
- Connect the cross-host durability receipt path. Add group reads, compaction,
  chunk retirement and recovery from a compacted prefix. The current
  chunk limit is in bytes. Consider a time limit for quiet logs.
- Decide the host's request budget per tenant turn, production byte limits
  and final signing protocol.

## Possible storage optimisations

These ideas need measurements on the target drives.

- **Space written ahead.** A sync after an append also has to make the
  new file size durable, which is a write to the file system's journal.
  A chunk file filled with zeros when it is created avoids that: the
  sync then covers data alone. The first version in the storage note
  does not preallocate. This would change that.
- **Zeros as the end.** With zeros ahead, the end of the log is the
  first frame that fails its header checksum. A frame of zeros must
  fail, which constrains the checksum of the header.
- **No reuse of a file.** A reused file holds old records that pass
  their checksums. Either files are not reused, or the checksum takes
  the chunk counter as an input.
- **One call for the write and the sync.** `pwritev2` with `RWF_DSYNC`
  on Linux does both. `pwritev` and `fdatasync` are the portable form.
- **Direct I/O.** The log is written once and read rarely, so its
  pages in the page cache are of little use. Direct I/O needs aligned
  buffers and a padded length for each group. Later, if a measurement
  supports it.
