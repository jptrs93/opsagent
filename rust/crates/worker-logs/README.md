# Worker logs and metrics

The [worker](../worker) owns `observations.sqlite`. The Go child supplies
machine samples and writes container output in the existing CRC32C-framed
format. Rust handles collection into SQLite, compaction, queries and
chunk synchronization. The parent responds to reverse requests over the
same authenticated tunnel that follows the node projection.

- A log import commits complete rows and the file offset together. A partial
  tail stays available for the next read. Imported spool files are removed
  after a full day of inactivity. Queries use the retained deployment,
  version and ordinal of an instance, with structured filters, field
  statistics, histograms and bounded output.
- Preparation output is read directly from the builder's versioned file.
  A reader can arrive before the file. It follows the active build and
  drains final bytes after the completion report.
- Node and workload samples are normalized on arrival. Range queries
  distribute counter rates over the time covered in each bucket and retain
  gaps across resets. Volume readings are shared across runs on the node
  and expire after 75 minutes. Latest queries return samples and rates.
- Every 30 seconds the worker packs completed half-hour windows into
  immutable gzip chunks by day, kind and deployment. A chunk contains
  little-endian timestamp and length fields followed by the record body.
  A transaction replaces the input rows with the chunk. Reads span both
  representations. This format differs from Go's local files.
- A fresh member connection reports the complete inventory. Subsequent
  syncs replace only days with new chunks and include all earlier chunks
  on each affected day. The primary can authorize direct S3 uploads and
  verifies the resulting objects before marking them archived. Local
  chunks are retained. Queries use the worker's local history.

Run `cargo test -p worker_logs` in the Rust workspace. The Linux
[service test](../../../testing-vms-rust/systemd.sh) exercises real
container output and samples through the primary.
