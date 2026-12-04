# Block backup to a bucket

What is left of a planning note from a discussion on 2026-12-04. The backup
is built: the primary uploads the blocks of its write log to the backup
bucket, compacts the files, and a restore replays them. Litestream is
removed. The built backup is in
[backup.md](../engineering/backup.md).

This note keeps the decisions with their standing, what is not built, and
the open points.

## Decisions

A row marked Stated by the user was decided in the discussion. A row marked
Chosen by the assistant was chosen while building and is not confirmed.

| Decision | Standing |
|---|---|
| The blocks in the bucket replace Litestream | Stated by the user |
| Every 5 seconds the blocks not yet uploaded are written to `blocks_A_B.bin`, A and B inclusive | Stated by the user |
| A file holds the block format of `datamodel/block_log_proposed/block.dm` | Stated by the user |
| Compaction by size: the growing file is merged with the 20 or more files after it until it reaches 128 MB, and redundant files are deleted at every check | Stated by the user |
| A restore replays every block from the genesis | Stated by the user as acceptable for now |
| The storage format is part of the key of a file | Stated by the user |
| A directory of an older format is deleted once the directory of the current format holds the whole local log. A newer format is never deleted | Agreed |
| A stateless replicator: it reads its position from the bucket at a start, then runs an upload loop and a compaction loop | Stated by the user |
| `WriteBlocks` takes `stopAtSize` and returns the last block it wrote | Stated by the user |
| A closed file is uploaded compressed (`.bin.gz`) | Stated by the user |
| The replicator gives the backup status its values, and the State page shows them in a card | Stated by the user |
| The payload of a mutation as the bytes stored, each block in a frame of its own (a version, a length, CRC-32C) | Chosen by the assistant |
| The format as a directory of the path (`format<N>/`), and 12 digits in a file name | Chosen by the assistant |
| A merged file is built from the local log | Chosen by the assistant |
| The run compacts once at a start, a bucket past the local log stops the upload with an error, and the work directory is cleared at each start | Chosen by the assistant |
| `pq.AppendBlocks` checks the seal of each block as it appends, in place of a `pq.VerifyLog` after the files, and passes over a block the log holds already | Chosen by the assistant |
| A restore reads the directory of the storage format of its release alone | Chosen by the assistant |
| The shape of `BackupStatus`: `last_sync_at` as the last upload that left the bucket whole, `db_size_bytes` as the file with its write-ahead log | Chosen by the assistant |
| The dashboard draws a backup as healthy while the last sync is not older than 30 seconds | Chosen by the assistant |
| The Litestream restore is not kept, and the `_litestream_*` tables of an existing database are left in place | Chosen by the assistant |

## Not built

- **Snapshots of the state trees.** A restore would take the snapshot at
  block N and the blocks after N. A snapshot taken by the primary for its
  own backup is trusted and needs no state hash. A snapshot that a reader
  checks needs the state roots of the seal
  ([write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md)).
- **A restore across formats.** A directory of an older format, which the
  release still converts from, could be restored at that format and
  converted by `pq.Open`. No release has written a directory of a format
  below 6.
- **Pruning of old files**, which follows a prefix-only prune of a stream.
- **A standby or a verifier** that starts from the bucket
  ([primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md)).
- **A check for a bucket another primary writes.** Two primaries that
  upload to one path are not told apart. A bucket past the local log is the
  one case that is refused.

## Open points

- That the asset reconciler fills an empty `asset_store` from S3 after a
  restore. The VM harness restores a cluster with assets in the bucket and
  does not assert it.
- The time of a full replay on a cluster of today.
- Whether a start should drop the `_litestream_*` tables of a database
  that Litestream replicated.
- The Litestream objects of a bucket stay until an operator deletes them.
  A restore from them needs v0.0.640.
