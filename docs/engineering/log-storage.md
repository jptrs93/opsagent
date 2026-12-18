# Worker log storage

The [Rust worker](../../rust/crates/worker-logs/src/logs.rs) and
[Go log manager](../../backend/lib/log/logmanager/) use the same files.
The data directory is the prefix of two sibling directories. All dates
and half hours use UTC.

| Path relative to the prefix | Contents |
| --- | --- |
| `-run-logs/<deployment>/YYYYMMDD_HHMM.wal` | Appended frames, starting on the hour or half hour |
| `-log-archive/<deployment>/YYYYMMDD/L<level>_<minMs>-<maxMs>_n<node>_<seq>.parquet` | Sorted commit (L1) or roll-up (L2) |
| `-build-logs/<deployment>/v<version>.log` | Builder output, followed directly until the build finishes |

## Frames

Container consumers append one frame per record. The Rust parent and
the reconciler append their own messages to deployment 0. Deployment 1
is reserved for the network component. The node uses JSON with `time`,
`level` and `msg`, stream 0, version and ordinal 0 and run 1. Early
messages can precede assignment of a node ID.

The v2 frame contains byte `fd` in hex, a four-byte payload length,
the payload, its four-byte CRC32C and a copy of the length. Integers
are big endian. The payload starts with byte 1, an eight-byte Unix time
in nanoseconds, five four-byte numbers (version, run, deployment, node
and instance ordinal), a stream byte, an eight-byte sequence and up to
65,536 bytes of output. A reader stops at a partial tail and checks the
checksum before accepting a frame. Frame order can differ from time order.

## Commit and recovery

Go indexes files, key variants and a marker per deployment in
`-log-archive/log.db`. Rust keeps those records in
[worker MatDB](../../rust/crates/worker-store/README.md). The marker
identifies the UTC day, half-hour bucket, byte offset **at the start of
the last committed frame**, its timestamp and the output file. A reader
resumes at the marker and skips that one frame. Equal timestamps survive.

A live stream commits at 64,000,000 bytes or 60 seconds after the UTC
day ends. A stopped stream can commit a smaller remainder. Starting,
running and crashed instances count as producers. The collector sorts by
time, node, ordinal, run, stream and sequence. Rust syncs the temporary
file, renames it and syncs the directory before committing the file
record, variants, minute summary and marker together in MatDB. Recovery
can finish a pending rename from an earlier worker version.
The marker bucket can be removed once its tail matches the marker and
the half-hour window has been closed for a minute.

Keep the index with its files. Each implementation owns its index.
There is no production index conversion. Rust checks the Parquet writer
before reclaiming an unindexed final file after a minute. It leaves
Go-written files alone until normal expiry. Go can reclaim files missing
from its own index. A shared directory alone cannot provide a round trip.

## Parquet and structured fields

Files use zstd and row groups of up to 131,072 rows. The fixed columns
are `time` (nanoseconds), `node`, `instance_ordinal`, `run`, `stream`,
`seq`, `version`, `raw_message`, `level` and `msg`. The last two are
optional. Plain output supplies the message. JSON objects yield a level,
a message and dotted keys. A later value for the same path wins. Null
removes the value. Arrays retain their JSON spelling.

The planner ranks up to 4,096 keys by frequency with ties in key order.
A key gets dedicated columns only when all its observed types fit within
the 400-column budget. The names are `f_<key>__i`, `__f`, `__b` and
`__s` for integers, floats, booleans and strings. Remaining values use
`spill_int`, `spill_float`, `spill_bool` and `spill_str` maps. The index
records the placement and row count of each key and type per file.

## Local minute summaries

The Rust writer records the row range and counts by level for each UTC
minute in an L1 or L2 file. A summary is a separate MatDB record keyed by
the file identity. Roll-up replaces the input summaries in the same batch
as the files. Retention removes them together. Existing archives remain
queryable while maintenance builds one missing summary per tick from the
`time` and `level` columns. The Parquet format, archive uploads, reported
inventory and stream state are unchanged.

The live spool holds equivalent counts and byte ranges in memory for the
uncommitted suffix of each WAL bucket. Maintenance refreshes it every
30 seconds. Eligible queries catch up from the last complete frame before
taking a snapshot. A new marker, a replacement file or a shorter WAL
resets that bucket. Late frames can make minute ranges overlap, so the
reader merges ranges before reading. For levels with up to 32 frames
in a minute, the spool also keeps individual frame offsets to avoid
scanning unrelated records. The spool can be rebuilt from the WAL.

## Queries

Queries use a half-open time range. The default window is 12 hours and
the record limit defaults to 5,000 with the same upper bound. Rust
skips files by time and required keys, then prunes row groups by time.
A filter that can match an absent field must still examine files without
that field. The read lock spans both passes and the WAL scan.

For deployment-wide browsing and level filters, the reader can sum
complete minutes into UTC histogram buckets of any whole number of
minutes. This also works with histograms disabled. The reader scans
partial minutes and selects enough whole minutes across all sources
to fill the ordered sample, including every source at the cutoff.
The scanned count includes rows covered by summaries. Files missing a
summary and sources exceeding 64 distinct levels use the regular scan.
Finer histograms, version, run or instance restrictions and other
predicates also use the regular scan.

The first pass reads batches of 4,096 rows. It uses the identity columns
for ordering and scope, and reads `level` and `msg` only when a histogram
or filter needs them. Custom field predicates also parse `raw_message`.
A shared Rayon pool scans files and row groups with up to eight threads.
Each group counts all matches and retains row addresses for its best
5,000 candidates. Ties on the full sort key follow catalog and row order.

The reader merges these samples with the live WAL suffix. The second pass
fetches raw messages for the final archive sample in row order, skipping
gaps. Both sources use the full parser for the sample and returned records.

The histogram covers all matches. Up to 300 requested buckets select
a width aligned to UTC. Field statistics use up to 5,000 matches in the
requested order, 200 field names and ten top values per field. The
response can contain fewer records than the sample.

## Maintenance

Multiple unsealed L1 files for a deployment and day can roll up at
256 MiB or 15 minutes after midnight. Rust plans a shared schema and
merges the sorted inputs incrementally. It checks the row count and
time bounds and replaces all index entries in one batch. Old inputs
become eligible for cleanup after the swap. L2 files and a lone L1
remaining 30 minutes after midnight qualify for the
[archive](chunk-archive.md). Deployment 0 stays local. Local retention
removes days older than 30 UTC days, including when uploads are disabled.
