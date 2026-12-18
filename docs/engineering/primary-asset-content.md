# Asset content in the Rust primary

Each successful upload has its own [AssetContent](../../datamodel/entities/core/asset_content.dm)
record and object key, even when its bytes match another upload. The engine
logs the metadata and includes it in the state root. The application stores
the bytes outside materialised state. SHA-256 checks integrity. It grants
no access and has no uniqueness constraint.

## Upload and attachment

1. The [upload exchange](../../datamodel/protocols/client/assets.dm)
   declares its length and checks access. The application returns a
   single-use transfer ticket tied to the live exchange.
2. On the separate [HTTP PUT](../../rust/crates/edge/README.md), the owner
   checks tenant, token, direction and declared size. The engine rechecks
   access and resolves settings. The host unseals any bucket credentials.
3. The HTTP task spools the bytes to a temporary file, checking length and
   computing SHA-256. The [storage service](../../rust/crates/application/src/assets.rs)
   generates a fresh random 256-bit key and completes every required copy.
   HTTP success acknowledges storage. The tunnel reports registration.
4. The [engine](../../rust/crates/engine/src/assets.rs) rechecks the
   session, access and settings revision. It assigns the ID and registers
   unclaimed content as a primary-authored event. Only after commit does
   the client receive the ID, digest, size and claim deadline. A failure
   before registration can leave bytes with no record.
5. The client creates or updates an [Asset](../../datamodel/entities/core/asset.dm)
   with that content ID in a normal write. The engine checks destination
   permissions and the uploading session's kind and ID. The deadline is
   the earlier of session expiry and 24 hours after registration. A client
   may resume the same session and retry a refused write before then.
6. The asset mutation and a primary-authored `Attached` update commit
   in one block. A single upload can be claimed only once, including
   within a batch. Renames, directory edits and authorized cross-space
   moves preserve the reference. Replacing the bytes requires a new upload.

A download always names an asset ID and version. The engine checks viewer
access or worker entitlement to that pin. The storage service verifies both digest
and length before delivery. The [viewer](../../datamodel/projections/viewer_core.dm)
receives the asset, size and digest. Storage keys, upload session bindings
and bucket credentials stay private.

## Storage and recovery

The initial transfer limit is 4 GiB per upload. The directory and S3
paths use bounded memory. The in-memory test store
retains full objects and accepts up to 16 MiB each.
Provision temporary disk for each active upload or verified download in
addition to any local copies. Losing the tunnel invalidates its transfers.
A storage operation already running can still leave an unregistered object.

The [target settings](../../datamodel/entities/core/system_config.dm)
allow a dedicated bucket independently of backup. The self-hosted default
uses the backup bucket while enabled and the primary disk otherwise.
`AssetArchive` stores the settings version alone. Resolve the local-copy
policy from that version. Actual file presence is local to the machine.

See [store selection](../../rust/crates/engine/src/assets.rs) for the
resolution of a settings version and [values and assets](../../user-docs/src/routes/design/values-and-assets/+page.svelte)
for the effect of changing stores.
The [S3 adapter](../../rust/crates/application/src/assets/s3.rs) signs
each request with `rusty-s3` and streams it with a shared async `reqwest`
client. Redirects are disabled. Signed URLs stay out of error replies.
The large asset settings choose a separate bucket or the backup bucket
and supply the asset prefix. Object paths are
`<prefix>/<hex tenant ID>/<random key>`. A content migrated from a Go
primary keeps the storage key the Go primary gave it, and its object
stays where that primary put it, at `<prefix>/<storage key>`. A bucket must support conditional
PUT and SHA-256 checksums. Reads try the configured local copy first and
can recover missing or corrupt bytes from the bucket.

The archive records the settings revision used for the upload. Preserve
the referenced settings, plain values and secret versions. Changing
destination settings affects new uploads. Existing objects stay at their
original destinations. Replay rebuilds the metadata and key index.
A replacement primary needs a separate transfer of local-only bytes.

## Retention

For space accounting, group distinct content IDs by size and digest.
Count each ID once across renames and moves. See the [retention baseline](../future-work/areas-of-work.md#pruning-and-retention)
and the [questions about collection](../future-work/asset-content-deletion-and-bucket-usage.md)
before implementing physical deletion.
