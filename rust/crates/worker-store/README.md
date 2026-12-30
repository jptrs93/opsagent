# Worker MatDB

One worker opens `worker-<node ID>.matdb` under its data directory.
A file lock excludes another owner while the handle is alive. Core and
observations each serialize their own writes and share the file handle.
They stage changes independently. A batch combines the final change to
each key, commits all affected series and calls `Database::sync` before
returning. An I/O failure invalidates both handles until the worker reopens
the file. There is no background MatDB compaction.

| Owner | Series | Key |
| --- | --- | --- |
| Worker | Core frames | Block sequence |
| Worker | Replay cursor | 0 for the block reached, 1 for the control sequence number reached |
| Worker | Desired snapshot | 0 for the snapshot, 1 for the node's leaves of itself, 2 for the mark that it dropped them |
| Worker | Control decisions | 0 for the pinned control checkpoint, else the control sequence number |
| Worker | Last advertised public and member routes | One singleton |
| Worker | Custody records | Entity type and ID |
| Worker | Sealed custody material | Custodial key ID |
| Worker | Sealed runtime inputs | Kind, ID and version |
| Worker | Status reports | Instance ID and version |
| Observations | Instance metadata | Instance ID |
| Observations | Log files | Deployment ID, UTC day and sequence |
| Observations | Log key variants | Same key as the file, one list per file |
| Observations | Log minute summaries | Same key as the file, one summary per file |
| Observations | Log commit markers | Deployment ID |
| Observations | Metric manifests | Table (run or node), UTC day and compaction sequence |

For logs, a synced batch publishes the file metadata, variants, minute
summary and marker together. Roll-up replaces the input files, variants
and summaries in one batch. Existing databases can add the local summary
series (31) on first use. Once written, reopening the database requires
a worker that knows that series.

For metrics, a single manifest publishes all files from one compaction. Both
writers sync the [Parquet files](../worker-logs) and their final names
before committing the metadata. Keep the worker database with its files.

The built-in MatDB key indexes support prefix and latest-version reads.
Report watermarks come from the primary on each connection. The worker
keeps acknowledged versions. Eviction clears live worker records and
leaves observation history alone. Logical deletion provides no guarantee
of physical erasure.

The observation store receives its handle at construction. No batch spans
both owners, so it can use a separate file in a future data plane process.
The [test probe](examples/worker-state.rs) inspects copies and seeds
fixtures only while the VM service is stopped.
