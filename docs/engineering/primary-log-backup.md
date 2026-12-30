# Disaster recovery backup of the Rust primary

The [backup service](../../rust/crates/backup/src/lib.rs) runs one Tokio
task per physical [block log](block-log-appender.md). It uploads complete
synced outer blocks, including all tenant records. The same format serves
one tenant or many. Recovery selects the tenants to replay.

This covers the write log. Assets, archived logs, metrics and recovery
keys have their own storage. See [back up and restore](../../user-docs/src/routes/guides/back-up-and-restore/+page.svelte)
for the operator procedure.

## Ownership and configuration

```text
Log appender ── after sync ──► durable position + notification
                                        │
                                        ▼
Physical log ── raw byte ranges ──► Backup service ── uploads ──► Bucket
                                   │            ▲                 ▲
                              plan │            │ result          │
                                   ▼            │                 │
                                  Compaction task ◄── read/write ─┘
```

The [runtime](../../rust/crates/runtime/src/application.rs) takes a host
override through `Services::backup`. An explicit destination or an explicit
disable takes precedence. For an unmanaged primary with one assigned tenant
and no other tenant in the log, the default is that tenant's committed
backup settings. The engine thread resolves the pinned values and the
host unseals the S3 credential at startup and after relevant settings
changes. Shared logs and managed tenants require a host destination.
There is no deployment mode flag.

The host can change the destination with `Runtime::backup.config.send_replace`.
The service cancels outstanding work and lists the new destination from
scratch. It leaves the previous history in place. Configuration failures
are visible to the host. Correct the settings or supply a working override.
The S3 client needs list access for the prefix, read and conditional write
access to objects, and delete access for compaction cleanup. A directory
store supports the same operations.

## Upload frequency and coverage

[Log::append](../../rust/crates/blocklog/src/lib.rs) publishes the durable
position and notifies the owner after each successful outer block sync.
Notifications can coalesce. The owner always starts at the first missing
byte and rechecks the durable end after an upload. No engine thread waits
for remote storage.

`Services::backup_policy` controls these defaults.

| Setting | Default |
| --- | --- |
| Upload budget | Two credits initially and at most two saved |
| Refill | One credit per five seconds |
| Upload size | 16 MiB target within one chunk, allowing one oversized block |
| Retry | Five seconds, independently for upload and maintenance |
| Inventory reconciliation | At startup, on destination change and hourly |
| Compaction | 20 adjacent raw objects or 128 MiB, also shorter runs at a boundary |

Each raw upload attempt costs one credit. After 30 seconds of inactivity
two successive writes can both upload immediately. If both are ready
together they can share one upload. When credit runs out, new writes
accumulate and a timer wakes the owner as soon as it can send the next
batch. A quiet log needs no further writes to release a pending batch or
trigger a retry. Compaction has a separate limit of one task at a time.

`Runtime::backup.status()` returns the durable and uploaded byte positions,
object count, last successes and errors. The difference between the two
positions is the local data at risk on machine loss. Sustained writes
above the upload budget can increase that gap. Shutdown can abandon work
in flight. The next start reconciles against the bucket.

## Object layout and compaction

The [physical reader](../../rust/crates/blocklog/src/physical.rs) maintains
a boundary per synced outer block. Byte positions include all headers
and continue across chunk boundaries. The local file `log.id` holds 16
random bytes, created once under the log writer lock. Preserve it when
moving the local log. Each independent history has its own prefix.

```text
physical-v1/<32 hex log ID>/<start>-<end>-<chunk>-<offset>-<sha256>.bin[.gz]
```

The first four fields are zero-padded 20-digit decimal numbers. The end
is exclusive. Chunk numbering starts at one and the byte offset within
a chunk starts at zero. SHA-256 covers the uncompressed bytes. The service
compares listed ranges and digests to the local log on startup and checks
new entries during reconciliation. It repairs gaps before appending to
the tail. A conflict or a remote position ahead of the local log stops
uploads and reports an error. Listing alone cannot detect damaged object
bodies. Compaction and restore verify the bytes they read.

The owner selects adjacent ranges from its inventory. A separate task
downloads and checks the inputs, writes a gzip replacement and returns
the result. File reads, hashing and compression use the blocking pool.
The owner merges the result with any uploads that finished in the meantime.
Compaction never advances the uploaded position. Cleanup reads back and
verifies the replacement before deleting covered objects. A failure or
shutdown can leave overlapping objects. Reconciliation resumes cleanup.

## Restore

Copy one complete physical history directory using a bucket tool. Use
a stable snapshot or stop the writer before copying if possible. If
compaction removes an object during the copy, list and copy again.
A missing final suffix is indistinguishable from an earlier valid backup
without an independent record of the expected head.

Run the [offline command](../../rust/crates/node/src/restore.rs)
from `rust/` against that directory. The output must be a new path with
an existing parent.

```sh
cargo run -p node -- restore ./history ./recovered
cargo run -p node -- restore ./history ./dedicated --single
cargo run -p node -- restore ./history ./extracted --tenant "$TENANT_ID"
```

The first command restores all tenants and the original physical chunks.
`--single` also requires exactly one tenant. `--tenant` takes a 64-digit
hex tenant ID and rewraps only its original records in new outer blocks.
Extraction stages the full log first, so allow space for both copies.

[Restore](../../rust/crates/backup/src/restore.rs) verifies checksums,
complete frames, matching overlaps, chunk continuity and tenant sequences.
It rejects gaps and conflicting overlaps. The command replays the selected
chains from genesis, checks state roots and creates `<tenant ID>.mat`
files before renaming the staged directory into place. A restored log gets
a fresh physical ID so a new branch cannot write into the old history.

Use a trusted copy. The standalone tool has no host signing keys. Hosts
can supply signature verification with `backup::restore_with` and
`Engine::recover_log`. Follow the [lost leader procedure](../future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader)
to verify the restored history and authorise a replacement. Earlier keys
can be unlocked separately.
