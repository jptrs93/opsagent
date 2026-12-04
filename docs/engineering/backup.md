# Backup of the primary

The backup of the primary is its write log. The primary uploads the blocks
of the log to a bucket, and a restore downloads them and builds the
database from them. The log is the only durable truth of a cluster: every
table is a function of it ([api.md](api.md#the-write-log)).

What is not built, and the standing of each decision, is in
[block-backup-to-bucket.md](../future-work/block-backup-to-bucket.md).

## What the bucket holds

| In the bucket | Not in the bucket |
|---|---|
| Every block of the write log: the events of both streams with their mutations as stored, and the seal of each block | The machine key (`machine.key`) and `machine.id` |
| | `asset_store`, the node-local placement state of the asset content. Asset content is in the large-asset root and its own bucket path ([assets.md](assets.md)) |
| | Logs and metrics, which the archive holds ([chunk-archive.md](chunk-archive.md)) |

A copy of the bucket exposes what a copy of the database does: sealed
secret bytes, token hashes and the entities. It holds no usable credential
and no key that unseals a secret ([secrets.md](secrets.md)).

## The file format

A file is a sequence of records, and a record is one block in a frame
(`lib/blockfile`):

| Part | Size | Content |
|---|---|---|
| Version | 1 byte | `1` |
| Length | 4 bytes, little endian | The bytes of the payload |
| Checksum | 4 bytes, little endian | CRC-32C of the payload |
| Payload | | The block |

- The payload is the `Block` of `events.proto` in its wire encoding, as
  `datamodel/block_log_proposed/block.dm` states it: `block_seq`, the
  epoch, the stream block of each stream the block writes, and the seal.
- The payload of a mutation is the bytes the log stores. The hash of a
  stream is over those bytes, and an encoding of a decoded entity need not
  give them back. `pq/blockfile.go` writes a record from the stored rows
  and reads one into rows. It decodes no entity.
- A record does not state the `write_seq` of an event. The first event of a
  stream in a block takes the number after the head of the stream in the
  seal of the block before.

## The bucket layout

```
<backup path>/format6/blocks_000000000001_000000048213.bin.gz
<backup path>/format6/blocks_000000048214_000000048219.bin
```

- The directory names the storage format of the log
  (`pq.DataModelFormatVersion`). A conversion that seals the log again
  starts a new directory.
- The name of a file is the first and the last block it holds, both
  included, as 12 digits each.
- A file that reached the target size (128 MB before compression) is
  closed: it is compressed (`.bin.gz`) and never written again. Any other
  file is uncompressed.
- The files may overlap. A reader takes, from block 1, the file that starts
  at or before the next block and reaches furthest (the cover). A file that
  the cover leaves out and that ends at or before the end of the cover is
  redundant.

## The replicator

`backup.S3BackupReplicator` (`app/primary/backup`) uploads the blocks and
compacts the files. It keeps no state of its own. It reads the log through
one interface:

```go
type BlockSource interface {
    LastBlockSeq() int64
    WriteBlocks(ctx context.Context, w io.Writer, from, to, stopAtSize int64) (last int64, err error)
}
```

`state.Engine.WriteBlocks` is `pq.WriteBlocks`: it writes the blocks of a
range as records and stops after the first block that brings the file to
`stopAtSize`. It takes no lock, since the rows of a block on disk do not
change. The primary reads `LastBlockSeq` under the write lock
(`blockSource` in `app/primary/run.go`).

- **Start.** A run lists the directories under the backup path and the
  files of its own format, and builds a descriptor of the files in memory.
  A listing that fails is tried again every 5 seconds. A file that is not a
  block file is logged and left. The work directory
  (`<data dir>/backup-work`) is cleared of temporary files.
- **The position** is the end of the cover. A gap in the bucket puts the
  position before it, so the next upload covers the gap.
- **Upload.** Every 5 seconds, when the log is past the position, the run
  writes the blocks after the position to a file in the work directory and
  uploads it, cut at the target size. A failed upload is tried again at the
  next tick with every block not yet uploaded. A bucket that holds blocks
  past the log is an error, and nothing is written. A block that is on disk
  and not yet in the bucket is lost with the disk: up to about 5 seconds of
  blocks.
- **Compaction.** Once at the start and every 6 hours. When 20 files or
  more follow the last closed file of the cover, they are written again
  from the local log as one growing file, or as closed files and a growing
  file. Redundant files are deleted at every check. A compaction writes
  before it deletes.
- **Other formats.** A directory of an older format is deleted once the
  directory of the run's format holds the whole local log. A directory of a
  newer format is never deleted: a newer release wrote it.
- **Stop.** A stop uploads the blocks written since the last upload, for up
  to 20 seconds.

## Settings and status

`backup.StartReplication` follows the Backup settings
(`Backup.Enabled` and the `Backup.S3*` settings). It starts the replicator
with the bucket of the settings, starts it again when a setting or the
secret access key changes, and stops it when the backup is disabled. A
start that fails is tried again after a minute.

Every 2 seconds it publishes a `BackupStatus` when a value changed. The
event stream sends it as a sidecar to a viewer of the cluster
([api.md](api.md#event-stream)).

| Field | Content |
|---|---|
| `configured` | The settings enable the backup |
| `running` | A run is started |
| `in_sync` | The bucket holds every block of the log |
| `local_block_seq`, `remote_block_seq` | The last block of the log, and the end of the cover |
| `last_sync_at` | The last time an upload left the bucket with every block the log held, whether it wrote a file or had none to write |
| `format`, `other_formats`, `files` | The storage format of the run, the directories of other formats, and the files of the run's directory |
| `last_compaction_at` | The last compaction that did not fail |
| `error` | Why the replicator did not start, or the errors of the listing, the last upload, the last compaction and the removal of an older format |
| `db_size_bytes` | The size of `primary.db` with its write-ahead log, also when the backup is off |
| `asset_*` | The placement of the asset content ([assets.md](assets.md)) |

The log moves between two uploads, so `in_sync` is false for a few seconds
after most blocks. The Replication tab of the State page draws a backup as
healthy while the last sync is not older than 30 seconds
([frontend.md](frontend.md#the-state-page)).

## Restore

`opendeploy install primary --restore-backup true` with the
`--restore-s3-*` flags and `--root-key` builds the database of a
replacement primary (`app/installer/restore.go`):

1. `backup.Restore` lists the directory of the storage format of the
   release and takes the cover. A bucket with no block of that format is
   refused, and the error names the other formats it holds. A file after a
   gap is refused.
2. `pq.CreateFromBlocks` makes a new database and hands each file of the
   cover to `pq.AppendBlocks`, which writes the rows of each block. It
   passes over a block the log holds already, refuses a block that leaves a
   gap, and refuses a block whose seal is not what its events give after
   the seal of the block before. A file whose frame does not verify stops
   the restore, and the error names the file.
3. `pq.RebuildFromLog` builds every table from the log, in the same
   transaction.
4. The installer adopts the node, unlocks the secrets store with the root
   key and writes a new machine key, applies the listener flags of the
   install, and clears the runtime state of the old primary's deployments.

The restore replays every block, so its time grows with the log. The
replacement primary continues the same directory of the bucket from the
block after the last one it restored.

## What Litestream left

Up to v0.0.640 Litestream copied `primary.db` to the bucket. v0.0.641
removed it and deleted nothing. The release after v0.0.641 removes what it
left, once, and the release after that one does not hold the code
(`backup/litestream_cleanup.go` and two statements of
`pq/sql/migrations.sql`).

| What | Where | When it is removed |
|---|---|---|
| The tables `_litestream_seq` and `_litestream_lock` | `primary.db` | At each open (`DROP TABLE IF EXISTS`) |
| The directory `.primary.db-litestream` and the file `primary.db.litestream-lock` | The data directory | At each start of the primary, with the backup on or off |
| The files `<backup path>/<four hex digits>/<16 hex digits>-<16 hex digits>.ltx` | The bucket | After an upload, once the directory of the run's format holds the whole local log. The backup must be enabled |

- A file of the bucket is deleted by its name. Any other object of such a
  directory, and any other directory, is left.
- A bucket that held the Litestream copy alone is restored with v0.0.640.
  Once the files are deleted, the blocks are the one backup.

## Tests

| Test | What it covers |
|---|---|
| `lib/blockfile` | A record reads back as written. A file that is cut or changed is refused |
| `pq/blockfile_test.go` | A database made from files (one per block, one file, files that overlap) holds the rows of the log and of every entity table the writes made. A gap and a changed block are refused |
| `backup/replicator_test.go` | Upload, the cut at the target size, compaction, a gap, a bucket past the log, the formats, start and stop, with a source and a bucket in memory |
| `backup/litestream_cleanup_test.go` | The files of Litestream are deleted after the log is in the bucket, and no other object is. The state beside the database is removed |
| `backup/restore_test.go` | The log a replicator uploaded from a database makes a database with the same blocks. A bucket of another format and a bucket with a gap are refused |
| The VM harness | The Backup settings against MinIO, and with `OPD_BACKUP_RESTORE=true` a restore onto a replacement primary |
