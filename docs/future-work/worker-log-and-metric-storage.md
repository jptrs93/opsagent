# Worker log and metric storage: align the Rust worker with Go

Implementation notes for the original brief follow in
[log storage](../engineering/log-storage.md), [metrics](../engineering/metrics.md#storage)
and [chunk archive](../engineering/chunk-archive.md). The decisions below
supersede the corresponding proposals in the brief.

- Use Go's retention periods, archive keys, deployment 0 log and single
  marker per deployment. The Go code uses 16,384 rows per metric group
  and up to 131,072 per log group.
- Each log index remains independent. Omit step 6 and any conversion
  of old Rust series. The [local test](../../rust/crates/worker-logs/src/cross.rs)
  supplies fixture metadata to both indexes. It requires no VM switch.

## Original brief

## The decision

The user decided this on 2026-12-17:

> The Rust worker should be the same as the Go, but the only difference is
> with the indexed files being inside MatDB. Everything on disk should be
> exactly the same, and the query should all work via Rust libraries
> reading the parquet.

The Rust worker keeps logs and metrics in its own format today. This work
replaces that with the storage of the Go worker: the same directories,
file names, write-ahead files and Parquet files. The one difference is
that the index of the log files lives in the store of the worker
(`worker-<node>.matdb`) where Go keeps it in SQLite.

## Why

A Go node becomes a Rust node in place
([worker migration](../engineering/go-worker-migration.md)). With two
formats:

- the Rust worker cannot query what the Go worker sealed, so up to 30 days
  of logs and 90 days of metrics leave the browser at the switch;
- a node that goes back to the Go worker loses what it logged on Rust;
- the chunk records of the migrated history describe Go files the Rust
  worker does not hold, and the bucket gains a second object format;
- every log row and every sealed chunk sits inside the store that also
  holds the identity and the instance statuses of the node, with no
  retention.

With one format the switch converts the index alone.

## What "the same" means

Either worker reads and extends the files of the other, on one node, in
both directions:

- the same paths and file names;
- the same write-ahead frame and payload;
- the same Parquet schema, column names, types, sort order and compression,
  and the same choice of which log field gets its own column;
- the same sealing, roll-up and retention rules, so a day may hold files
  of both writers and a roll-up may merge them.

Two Parquet writers do not produce the same bytes for the same rows, and
nothing needs that. A chunk record holds the digest of the file as it was
written.

## The storage of the Go worker

The directories are siblings of the data directory (`/var/lib/opendeploy`
installed).

| Path | Content |
| --- | --- |
| `<data>-run-logs/<deployment>/<YYYYMMDD_HHMM>.wal` | Container output, one file per half hour. |
| `<data>-log-archive/<deployment>/<YYYYMMDD>/L<level>_<minMs>-<maxMs>_n<node>_<seq>.parquet` | Log files. Level 1 is a commit, level 2 a roll-up of a day. |
| `<data>-log-archive/log.db` | The index: `log_files`, `log_file_keys`, `log_stream_commit_marker`. |
| `<data>-metrics/<YYYYMMDD>.wal` | Run samples of the day. |
| `<data>-metrics/<YYYYMMDD>/d<deployment>_n<node>_<seq>.parquet` | Sealed run metrics of one deployment. |
| `<data>-metrics/<YYYYMMDD>/n<node>_<seq>.manifest` | What one compaction sealed, as JSON. |
| `<data>-metrics/node/` | The same three forms for the samples of the node. |

Logs are kept 30 days and metrics 90. Parquet files use zstd and row
groups of 128 × 1024 rows. The metrics have no SQLite index: the manifest
files are the index.

Read these before writing code:

| Subject | Where |
| --- | --- |
| Log design: frame, shredder, collector, schema, catalog, maintenance, query | `git show 27cc44ab^:docs/engineering/log-storage.md` |
| Metric storage: record, layout, write-ahead file, compaction, query routing, retention | `git show 27cc44ab^:docs/engineering/metrics.md`, section Storage and section Node metrics |
| Chunk records, sealed files, the node archiver, bucket layout | `git show 27cc44ab^:docs/engineering/chunk-archive.md` |
| Log code (6,300 lines, 4,500 of tests) | `backend/lib/log/logmanager/` |
| Index schema and queries | `backend/storage/logdb/sql/` |
| Metric code (2,600 lines) | `backend/lib/metrics/metricstore/` |
| Listing sealed files for the primary | `backend/lib/chunkarchive/` |

Those three notes were removed from the tree in commit `27cc44ab`. They
are the design of the Go side and are still correct for it.

## The Rust worker today

`rust/crates/worker-logs` (1,800 lines, see its `README.md`):

- imports the half-hour log files into rows of the series `LOGS`, with the
  offset of each file in `OFFSETS`, and removes a file a day after its
  last import;
- stores each sample the reconciler child sends as normalised JSON in
  `DEPLOYMENT_METRICS` and `NODE_METRICS`, and writes no write-ahead file;
- every 30 seconds packs finished half hours into gzip chunks, the bytes
  in `BLOBS` and the header in `CHUNKS`;
- answers queries from those series alone;
- reports the chunks to the primary and uploads them.

The series are declared in `rust/crates/worker-store/src/lib.rs`. The
workspace has no Parquet and no zstd dependency.

The reconciler child (`rust/reconciler`, a fork of the Go code) keeps
`lib/log/logconsumer` alone: it writes the half-hour log files in the Go
frame. It sends samples to the worker as `metrics` and `node_metrics`
frames (`rust/crates/worker/src/status.rs`).

## What stays as it is

- The Go backend. This work changes no Go code and no file a Go worker
  writes.
- The interface of the crate to the worker: `Store::new`, `instance`,
  `ingest`, `respond` and `archive`.
- The cluster and client protocols: the log query, the single metrics
  exchange, the preparation output, the chunk inventory and the upload.
  The shapes are in `datamodel/protocols/client/observability.dm` and
  `datamodel/protocols/cluster/`.
- The chunk entities. A chunk record already names a Go file: deployment,
  day, level, file number, time range, rows, size and digest.
- The reading of preparation output from the file of the builder.

## The work, in order

Each step ends with tests that pass. Steps 1 to 3 give a node that serves
the history of a Go worker; that is what the switch needs first.

1. **Prove the formats cross.** Add the Parquet and zstd dependencies and
   a test in each direction, in the form of
   `backend/storage/secondarydb/state/rust_migration_test.go`: Go writes a
   day of logs and of both metrics, Rust reads every row; Rust writes, Go
   reads and rolls up. Check the static Linux build
   (`rust/scripts/build-linux.sh`). Stop and report if a feature of the Go
   files has no reader in Rust.
2. **The index.** Give the log index its series in the worker store, with
   the content of the three `log.db` tables. A chunk and its keys commit
   together, as the row and its keys do in SQLite.
3. **Read and query.** Port the log query over the write-ahead files and
   the Parquet files, with the same routing between them, and the metric
   queries over the write-ahead file and the sealed files. Results of the
   existing Rust tests keep their form.
4. **Write.** Port the collector with the shredder and the column
   placement, the sealing, the roll-up and the retention of logs. Write
   the metric write-ahead files in the Go payload, and port the
   compaction with its manifest and the retention.
5. **Chunks.** Report sealed files as Go lists them, upload the file from
   disk, and remove `LOGS`, `DEPLOYMENT_METRICS`, `NODE_METRICS`, `CHUNKS`
   and `BLOBS`.
6. **The switch.** `rust/crates/worker-migration` imports the rows of
   `log.db` into the index at the first start on a Go node, as it imports
   the instance statuses. Then a Go test VM switched to the Rust worker
   answers a log query and a metric query for a time before the switch,
   and answers them again after the way back to Go. The last such run
   started a Rust primary on the history
   `opendeploy primary rehearse-migration` writes, then stopped the Go
   worker, wrote a worker `run.json` into its data directory and started
   `opendeploy-node run --data <dir>` there with `opendeploy-reconciler`
   beside it. A Rust primary does not start on that history while the web
   certificate is a secret of a space
   ([Secrets of settings](../engineering/go-storage-migration.md#secrets-of-settings)),
   and `rehearse-migration` removes its output, so that run used a scratch
   build of the Go primary for both.
7. **Documents.** Restore the three notes for both implementations, update
   the crate `README.md`, the row History and observations of
   `docs/go-divergences.md` and the list Not converted of the worker
   migration note.

## Points for the user

None of these is decided. Raise each before the step that depends on it.

- **The log of the node itself.** The Go worker writes its own log as
  deployment 0 in the same form. The Rust node prints a few lines. Should
  the Rust worker write deployment 0?
- **Keys in the bucket.** The Go primary names an object by the path of
  the file. The Rust primary names it `<tenant>/<node>/<digest>`
  (`rust/crates/runtime/src/archive.rs`). An archived Go chunk in a
  migrated history sits under the Go key.
- **Retention.** The Rust worker keeps everything today. Same file rules
  mean 30 days of logs and 90 of metrics.
- **The store of a Rust worker that already ran.** No Rust cluster is
  released, so this brief converts no existing Rust series. Confirm.
- **A stored offset per log file.** Go keeps one commit marker per
  deployment, Rust one offset per file. The index should follow Go, so
  that the import at the switch continues where the Go worker stopped.

## Rules of this work

- The files hold the output of workloads. Test on files the tests write.
  Never print the content of a log of a real cluster, and copy none
  without the user saying so.
- `rust/crates/worker-logs` and `rust/crates/worker-store` hold
  uncommitted work of other threads. Ask the user who owns them before
  the first edit.
- Report what a step did not verify. A query that reads the files of
  both writers in one day is the case most likely to be missed.
