# Archiving worker files

A chunk identifies one immutable Parquet file. The primary keeps the
identity, time bounds, row count, size, SHA-256 and available locations.
The digest covers the actual bytes on disk. Two writers can encode the
same rows differently.

## Inventory

The [Rust worker](../../rust/crates/worker-logs/src/archive.rs) and
[Go worker](../../backend/lib/chunkarchive/) list sealed local files.
[Log files](log-storage.md) qualify once the collector records their
digest. Deployment 0 stays on the node. [Metric files](metrics.md#storage)
come from the metric manifests in the Rust worker's MatDB. A file must
exist at the recorded size.
Temporary files and open WALs never appear in the inventory.

The first sync on a connection covers all days, including empty ranges.
Later syncs replace changed days in full. An explicit empty list removes
the local location of the last file of that kind for a day. An omitted
list leaves that kind untouched. Late files therefore need the earlier
files on that day in the same report. The primary can retain a verified
archive location after local expiry.

The engine bounds what a node states. One inventory lists at most 4,096
files, which is the day of a node with 2,000 deployments. A file states
at most one tebibyte and 1,099,511,627,776 rows, by the laws of its
[scalars](../../datamodel/entities/reported/scalars.dm). A node holds at
most 100,000 files of each kind without an archive copy, and a file of
that kind over the count is refused by a [law](../../datamodel/entities/reported/log_chunk.dm)
of the chunk. With no archive a node with 300 deployments holds 9,000 log
files and 27,000 metric files. One report of uploads names at most 64
files. A file is not checked against the deployments that the node
hosts, since a node keeps the files of a deployment that has left it.

The [rates of a member](primary-networking.md#admission-limits) bound the
bytes of these requests. A node with 300 deployments sends 74 KiB of them
on a day, and 2.7 MiB for the first inventory of a connection, which the
burst of the budget covers. When the primary answers a day with `Busy`
the worker waits ten seconds and reports the same day again, so the days
before it are not sent twice.

## Keys and upload

Use a separate bucket or prefix per cluster. The following keys are
relative to the configured prefix. Dates are UTC and the log name uses
milliseconds derived from the nanosecond bounds.

| Kind | Object key |
| --- | --- |
| Log | `logs/<deployment>/YYYYMMDD/L<level>_<minMs>-<maxMs>_n<node>_<seq>.parquet` |
| Run metrics | `metrics/YYYYMMDD/d<deployment>_n<node>_<seq>.parquet` |
| Node metrics | `metrics/node/YYYYMMDD/n<node>_<seq>.parquet` |

The [Rust primary](../../rust/crates/runtime/src/archive.rs) checks for
existing objects and grants a worker permission to PUT specific files.
The worker verifies size and digest on an open file, rewinds it and
streams the same descriptor directly to object storage. A conditional
write can find the object already present. The primary verifies the
object before recording completion. Failed files are excluded for the
rest of that pass and can be retried later.

Uploads and cluster connectivity do not govern local collection or
retention. Queries read local files. Set bucket lifecycle rules separately.
Restoring the primary alone does not restore worker history.
