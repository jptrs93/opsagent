# Worker logs and metrics

The [worker](../worker) supplies its [MatDB handle](../worker-store)
and the data directory. The reconciler writes container output and sends
measurements. Rust owns file management, Parquet queries and uploads.

- [Logs](../../../docs/engineering/log-storage.md) span half-hour WALs
  and sorted Parquet files. One commit publishes the file, field variants
  and deployment marker. The node and reconciler share deployment 0.
  Local retention is 30 days.
- [Metrics](../../../docs/engineering/metrics.md#storage) use separate
  daily WALs and Parquet files for runs and nodes. Each compaction commits
  one manifest in the worker's MatDB. Local retention is 90 days.
- A preparation reader follows the builder's versioned file, including
  the final bytes written before completion.
- [Archive sync](../../../docs/engineering/chunk-archive.md) reports
  changed days and streams verified files to object storage. Queries use
  the local history. Maintenance runs independently of the connection.

## Tests

From `rust/`, run `cargo test -p worker_logs`. To include the format
round trip, run `cargo test -p worker_logs --lib -- --include-ignored`
with Go and the backend module available. Go test overlays load the
fixtures in [tests/go](tests/go) without editing the backend. Both
writers contribute to the same synthetic days. Each log index receives
the other writer's fixture metadata explicitly. Production has no
conversion between indexes or from the old Rust series.
