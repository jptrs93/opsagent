# Assets

Assets are versioned user-managed file blobs intended for config files that can later be mounted read-only into container deployments.

For the Rust primary, see [logged asset content](../future-work/primary-asset-content.md).
Each new upload has a distinct content ID and storage key. The SQLite
tables and hash deduplication below describe the Go primary.

## Go implementation

- Storage tables: `assets` holds one row per live asset (`key`, `directory_id`, `space_id`, the newest `value_version`, and the `metadata` of the last write, a `WriteMetadata` that also holds the creation time) and `asset_versions` one row per immutable content version keyed by `(asset_id, value_version)` with `size_bytes`, `sha256`, `storage_key` (the name of the content's physical copies) and the `metadata` of the write that created it. `asset_keys` (primary key `(space_id, parent_id, key)`, unique `(kind, id)`) makes key uniqueness across assets and directories a constraint. All three are materialised from the write log by the reducer of `pq` (see `api.md`, The write log); a delete removes the identity, its versions, and its key, the log keeps the history, and the content stays until the reconciler finds its store row unreferenced. `asset_store` is this primary's placement record per content blob: keyed by the storage key (a uuidv7) with a unique `sha256`, `size_bytes`, and `local_status`/`remote_status` flags saying which storage side holds a durable copy; only those flags are node-local knowledge. `asset_directories` holds the per-space folder tree, one row for each live directory (`parent_id`, `0` = the implicit root). The author of the last write of a row is in its `metadata`.
- **Content is deduplicated by hash and named by key.** A version row names its bytes by `storage_key`; an upload whose `sha256` already exists links the existing key, so identical content — across versions, assets, and spaces — shares one store row and one copy in storage. Deleting an asset removes its version rows, so content no other live version shares becomes unreferenced and the reconciler's sweep reclaims the store row and its local file after the 24h grace period; the write log keeps the sha and storage key of every version ever written. S3 objects are never eagerly deleted (see retention). The storage key names the physical copies: `LargeAssetsDir/<key>` locally, `<s3-path>/<key>` in S3; the key is stored bare and the S3 path prefix stays a setting.
- **Two id spaces.** `asset_id` is the stable asset id: it survives renames, moves, and new versions, and is what the write API targets. Deployment configs pin `AssetRef{asset_id, version}` pairs of the asset id and `value_version` (`asset.asset` on env vars, `asset` on mounts), and workers fetch and cache by that pair, which is the primary key of `asset_versions`. There is no per-version row id any more. `asset_directory_event_log` became `asset_directories`, one row per live directory, in the same move.
- Each space is an independent file system. Sibling keys must be unique per `(space_id, asset_directory_id)` across **both** assets and directories; that spans two tables, so `asset_keys` holds one row per sibling key (indexed by `(space_id, parent_id, key)`, unique `(kind, id)`). No table states the law as a constraint: it holds at the end of a write event and not between its mutations, and the writers check it (`AssetKeyTaken`, and the key law of the write for a directory). Keys must be valid file names (no `/`, `\`, NUL, `.`, `..`, ≤255 chars).
- Content version rows are immutable. Appending targets the stable asset id and writes the next integer version. Renaming writes an update that changes only the key — content version rows, ids, and content are untouched, and pinned deployment references keep working.
- **Content is stored before an asset names it, in a request of its own.** `POST /v1/assets/content` (`Store.Upload`) picks a fresh storage key, inserts a staging `asset_store` row (empty sha, both statuses 0), streams the body to `LargeAssetsDir/<key>` while hashing, and marks the row complete with the hash and the size after the content is durable (local fsync, or the S3 put while the target uses S3). It answers with the storage key, the hash and the size (`StoredAssetContent`), and it writes no asset. If the store already holds the hash, the staged copy is discarded and the answer is the key of the row that is there. The asset is written after, through the one write: a create or an update of the `Asset` that states the three fields, which rule 5 of the group checks against the store ([api.md](api.md#the-content-of-an-asset)). An asset therefore never names content that failed to land. A client that uploads and never writes the asset leaves a completed row that nothing names, and the sweep removes it after its grace.
- **An upload holds no lock while it reads the body.** The staging row is inserted and the settings are read under the asset operation lock (`Store.mu`), so a write of the cluster settings sees the upload. The body is then staged and hashed with no lock held, so a slow upload does not hold up a read of an asset, another upload or a write. `Store.completeMu` orders the uploads once their bytes are staged: the lookup of the hash, the S3 put and the completion of the row run one upload at a time, so two uploads of the same content make one row. The lookup of the hash takes `Store.mu` for the read and starts the grace of the row again.
- The event stream states each live asset as leaves of the core tree, one for each content version at `assets/<id>/versions/<version>` under its space, each an `Asset` with `fs`, `space_id`, `sha256`, `size_bytes`, and `storage_key`. The content version is the value version, the last element of the path. `metadata.authorship.version` is another number: it counts the writes of the asset, renames and moves included ([api.md](api.md#the-value-version)). The creation time is `metadata.created_time`. Content pins are `(asset_id, version)` pairs; a rename or a move inside the space rewrites the newest version in place and keeps the versions. A write of an asset is answered with a receipt, a `BlockFrame` that states the asset. Content bytes are served by `GET /v1/assets/content?asset_id=N&version=M`. Current asset metadata queries never join or load blobs from `asset_store`.
- `/v1/assets/content` with `POST` is the one request that stores content: a `go_custom` route that takes the raw bytes as the body and streams them, so no decode limit applies. Its only ceiling is `math.MaxInt32` bytes (`MaxContentBytes`), counted as the body is read: a body needs no `Content-Length`, and a chunked body is taken. It needs the `create` or the `update` permission on assets in at least one space.
- A new asset and a new version are writes of the `Asset` ([api.md](api.md#the-one-write)). A create states `fs.key`, `fs.directory_id` (absent = the root; a directory of another space is refused), `space_id` and the content. A taken key is refused by the law of sibling keys. The file picker of the web UI picks a free name before it writes (`freeAssetKey` in `lib/assetContent.js`: `nginx.conf` → `nginx.conf1`), from the names the browser holds. A new version is an update that states other content. An update that states the content the asset has is refused by rule 4 (`UNCHANGED`).
- Folder tree API: an `AssetDirectory` is created, renamed, moved and deleted through the one write (`POST /v1/write`, [api.md](api.md#the-one-write)); delete is rejected unless the folder is empty, and moving a folder inside its own subtree is a cycle error. The rename of an asset and its move to another folder of its space are updates of the `Asset` through the one write — version rows and ids are untouched, so pinned deployment references survive. The move to another space is a write of the asset move group, and no asset has a write endpoint of its own but the content upload. Folders reach the browser as leaves of the core tree, at `asset_directories/<id>` under their space; a delete removes the leaf.
- **An asset keeps one space for life, and a move to another space makes a clone.** A move between directories of its own space is an update of the asset through the one write. A move to another space is a write of the asset move group, as [api.md, Space moves](api.md#space-moves) describes it. The engine writes a clone under a new id in the destination, rewrites every asset mount and asset env var of the old id to the clone at version 1, and deletes the old asset, in one block. The move holds no asset operation lock: a version names the storage key before the block and after it. The clone holds the current content alone as value version 1 and names the same `sha256`, `size_bytes` and `storage_key`, so no content is copied or uploaded and the `asset_store` row is shared. The sweep of unreferenced store rows keeps the row because the clone's version row links it. The store rows of the old asset's other versions lose their last link, as after any delete. The move is refused with `move_pins_old_version` while a deployment pins a version that is not the current one, with `move_references_outside_space` while a referencing deployment is not in the destination space, unless the destination is the global space, with `asset_content_missing` while the current content is not stored, and when the destination directory is not in the destination space or the key is taken there. Directory space moves are still refused with `asset_space_move_unsupported` (`MoveDirectorySpace`): a subtree move needs a move of each item. The gates run before any reparenting, so a refused move never lands the row at its own space's root, and the explorer's drag-and-drop and Move dialog surface the refusal.
- **Deleting a referenced asset is refused** (`reference_in_use`): an asset is deleted through the one write, and the law of references is checked inside the engine's lock for the delete, as it is for secrets and plain values. The delete holds no other lock.
- There is no stored format hint. Editors infer syntax from the key's file extension.
- Content of every size uses primary-local storage while Backup is disabled and S3 while Backup is enabled; with `large_assets.keep_local_copy` set it is kept in both while Backup is enabled. The store row's `local_status`/`remote_status` flags record which copies are durable. Nothing is stored inside SQLite.
- The UI does not load large asset content for preview/edit. It shows a "too large to show" message while deployments and worker mounts still fetch the blob transparently.
- `frontend/src/components/assetEditor.js` is the shared asset content surface. It supports inline and overlay presentation, create/edit/read modes, and loading an exact historical version. Editing historical content still appends after the latest known version; asset rows are never mutated.
- UTF-8 inline assets use the shared CodeMirror editor. Inline assets containing invalid UTF-8 are displayed read-only in a plain textarea so a text edit cannot replace their original bytes.
- Storage placement (local file, S3) is invisible on the wire: the content endpoints stream from whichever side is durable, and an `Asset` carries the `sha256`, `size_bytes` and `storage_key` of its content and no placement flag. `OpenAsset` prefers the local copy; if a claimed local file cannot be opened it clears `local_status`, wakes the reconciler, and falls through to S3 when `remote_status` is set.
- Asset rename rejects a destination key already used by a sibling asset or directory and preserves the complete version history. Existing deployments remain valid because they pin immutable `(asset_id, version)` pairs; their stored display key is refreshed only when the deployment config is updated.
- There is no migration record. A storage-target change is a settings revision like any other; the reconciler converges the placement flags to the current target, and `BackupStatus.asset_pending` is the progress.
- Primary/secondary startup creates the fixed local large-asset and materialized-asset cache roots up front. Asset operations create files inside those roots but do not recreate missing roots.

## Shape-migration history

The pre-directories schema stored one `assets` row per version, grouped only by the `key` string. A one-time Go startup migration transformed it into the identity + versions split, preserving every old row id verbatim into `asset_versions.id` (which is why the two id spaces are disjoint on migrated installs — new `assets` ids were seeded above the highest preserved version id) and bumping the cluster protocol (6 → 7) for the `asset_version_id` fetch naming. The migration code was removed after every active cluster had been rolled forward; upgrading a pre-split database now requires stepping through a release that still carried it.

## Storage modes

Content is stored outside SQLite according to the overall Backup setting and `large_assets.keep_local_copy` (`systemconfig.LargeAssetStorageTarget`); the `large_assets` setting names keep their historical prefix but apply to every asset:

| Backup | Keep local copy | Storage target |
|--------|-----------------|-------------------------------------------------|
| Disabled | any | Local storage on the primary |
| Enabled | off (default) | S3 |
| Enabled | on | Both: S3 and local storage on the primary |

`keep_local_copy` is inert while Backup is disabled. The separate large-asset S3 option does not independently enable S3 storage. It only selects which S3 configuration large assets use while Backup is enabled.

In the both target every store row is a full replica on both sides, with no eviction: the primary's disk holds the whole asset set. Reads are served from the local file and fall back to S3 when the local copy is missing; a new upload lands the staged local file and the S3 object before the version row is written, so a successful upload is durable on both sides.

### S3 configuration

By default, large assets use the Backup S3 credentials, bucket, region, and endpoint. They use an independent large-asset S3 path rather than the database backup path.

An installation can opt into a separate large-asset S3 configuration. The separate configuration supplies its own credentials, bucket, path, region, and endpoint. This option is also the compatibility path for installations that already stored large assets in a separately configured S3 location.

Changing any effective large-asset S3 configuration is rejected while an asset version is S3-backed or an upload is pending. Disable Backup and wait for the transition to local storage before changing credentials, bucket, path, region, endpoint, or shared/separate selection, then re-enable Backup to migrate the files to the new S3 configuration. Disabling Backup and changing S3 settings in one save is rejected because the old configuration must remain available as the migration source.

While Backup is enabled, S3 holds every asset after its transition completes, alone in the S3 target or alongside the local copy in the both target. If S3 is unavailable, a new upload is rejected rather than accepted into local storage only.

### Reconciliation and target changes

A settings save that changes the storage target appends the new application-config version, returns, and wakes the reconciler. The reconciler (`Store.Reconcile`) converges every completed store row to the target implied by the current settings and keeps no record of the change itself. It runs at startup, on every target change, whenever a read had to fall back from a missing local file, and hourly. Each pass:

- Verifies local claims against the filesystem: one readdir of the large-asset root is compared with every row. A row claiming `local_status` whose file is missing or has the wrong size loses the claim. A row without the claim whose file is present with the right size is adopted after its hash matches `sha256`, when the target uses local storage.
- Converges each row. Target both: download when only S3 holds the content, upload when only the local file does. Target S3: upload when S3 lacks the content, then clear `local_status` and remove the file. Target local: download when the local file is missing, then clear `remote_status` (the S3 object itself is retained).
- A row with neither copy has no source and is counted as unavailable, logged, and reported through `BackupStatus.asset_error`; it never counts as pending.
- Transfers run outside the store mutex: the row is read under the lock, the bytes move to S3 or to a temp file in the root, and the flag flips under the lock after re-checking the row. Downloads verify size and `sha256` before the temp file is renamed into place.
- Source clears precede deletes: `local_status` is cleared before the local file is removed, so a crash in between leaves an orphan file for the inactive-file cleanup rather than a claim with no file behind it.
- S3 identity cannot change while any row is S3-backed, so the current settings always describe where every S3 copy lives; the reconciler reads only the current config.
- A startup pass is a pass like any other, so an interrupted transition simply continues. Transfer errors are kept in memory, reported through `BackupStatus.asset_error`, and retried indefinitely with exponential backoff, capped at one minute.
- Settings saves are never blocked by a transition in progress; only the S3 identity is pinned while anything is S3-backed, as above.

Asset storage status is included in `BackupStatus`: whether the target uses S3 (`asset_target_s3`), whether it also keeps local copies (`asset_keep_local`), the pending count (`asset_pending`, non-zero while a transition or a re-download is in flight), and the latest error. The backup of the write log is otherwise decoupled from asset migration: the replicator ([backup.md](backup.md)) starts, stops, and reports sync state purely from the Backup setting, regardless of where large assets currently live. Ensuring large assets are actually in S3 is the cluster admin's responsibility — a database backup taken while file-backed assets are still local-only (Backup freshly enabled with the migration pending or failing) references content that exists only on the primary's disk, so restoring that backup onto a replacement machine yields unresolvable large assets. The `BackupStatus` asset fields exist to make that window visible.

`BackupStatus` also carries the size of the primary database on disk, whether or not backups are configured: `db_size_bytes` is the size of `primary.db` with its write-ahead log, `primary.db-wal`. The primary reads both with a file stat every two seconds, in the same poll that reads the replication state, and publishes the status only when a value changed. A file that is missing reads as zero.

### Interrupted uploads

An upload crosses SQLite and filesystem or S3 durability boundaries. Because an asset is written only after its content is durable, there is nothing to "finish" after a crash: the client saw an error and retries, and what remains is at most a staging `asset_store` row (empty sha) with a partial file, or a completed row that no asset names. Two sweeps of the reconciler reclaim them, both under the asset operation lock. At startup `SweepInterruptedUploads` removes the staging rows from before the start of the process, which no upload can still finish. Each hour `SweepUnreferencedStoreRows` removes the rows that no version names and whose `created_at` is older than the 24h grace. A completed row that no asset names is not removed at startup: it is content a client uploaded and has not yet written an asset for, and the grace is the time the client has. `created_at` is the time of the last upload of the content, since an upload of content the store holds starts the grace again. A disk-scan cleanup additionally removes files in the large-asset root that no store row names.

### Retention and restore

S3 objects are retained when their store row is deleted, its last referencing version is deleted, or its content transitions back to local active storage. OpenDeploy does not eagerly delete those objects; the S3 bucket lifecycle policy controls when retained objects expire.

A database restore point refers to the content its rows name at that point. Restoring the latest point is the supported scenario: its live versions reference store rows whose content is still held locally or in S3. Restoring an older point in time is not a supported scenario: content that only versions deleted since then referenced may have been swept locally or expired by the lifecycle policy, and such an asset reads as missing until re-uploaded. Restoring the database does not copy or restore primary-local large-asset files.

A restored database in the both target claims a local copy for every row while the replacement machine's large-asset root is empty. The startup verify pass clears those claims and the converge pass re-downloads each row from S3; a read that arrives before then falls back to S3 through the same path. No installer step is involved, and a root that was preserved keeps its files after the hash check.

### Content-store migration history

The 2026-08 content split (v0.0.435) moved blobs and locations off `asset_versions` into `asset_store`. The SQL migration seeded one store row per version row, preserving the version row id as the store row's `id` — local files were already named `<version-row-id>` and S3 keys `<s3-path>/<version-row-id>`, so the id-derived naming resolved every existing copy with zero renames or S3 copies, and older database restore points keep referencing valid object keys. New rows use uuidv7 ids, which cannot collide with the numeric legacy ids. Migrated rows carried a `legacy:<id>` placeholder sha until a background converter hashed their content and repointed the links, merging duplicate content into single rows. The migration and converter were removed after every active cluster had converted; upgrading an older database now requires stepping through v0.0.435. Location naming stays derivable because changing the effective S3 configuration is rejected while anything is S3-backed or staging, so the current settings always describe where every S3 copy lives.

The 2026-09 change (v0.0.614) put `storage_key` on every `asset_event_log` row, backfilled from the store row with the matching `sha256`, so a copy of the event log alone names every object; removed inline storage, with a startup step (`assets.MigrateInlineContent`, removed 2026-10-01 after the v0.0.614 rollout) that wrote each inline blob to `LargeAssetsDir/<key>`, claims it locally, drops the `inline_blob` column, and leaves the reconciler to move it to the configured target; and dropped `asset_migrations`.

## Container mounts

Asset mounts are defined under `workload.container.runtime`, separate from raw host mounts:

```yaml
workload:
  container:
    runtime:
      asset_mounts:
        - asset: {asset_id: 4, version: 2}
          container_path: /etc/nginx/nginx.conf
          permission: READ_ONLY
        - asset: {asset_id: 9, version: 1}
          container_path: /etc/nginx/conf.d/site.conf
          permission: READ_ONLY
        - asset: {asset_id: 15, version: 3}
          container_path: /docker-entrypoint-initdb.d/init.sh
          permission: READ_EXECUTE
```

Current semantics:

- Resolve the selected asset version row when the deployment config is created or updated, then store its `(asset_id, version)` pair, container path, and permission in config history. Asset content is not embedded in deployment configs.
- During preparation, the runtime-input service (`prepare/runtimeinputs`) runs `EnsureAssetsReady` before the deployment reaches READY.
- On the primary, the asset provider streams blobs from their active local or S3 location without changing the mount contract.
- On a secondary, the asset provider streams the blob on demand from the primary over the mTLS cluster endpoint `/v1/cluster/asset?asset_id=<id>&version=<n>`.
- Materialize/cache assets on each target machine at `/var/lib/opendeploy-assets/<asset_id>@<version>` or `/var/lib/opendeploy-assets/<asset_id>@<version>_x` for executable mounts. A cache hit is trusted by file name alone, with no hash check, so the `@` separator is one no earlier layout used: files named by a bare version row id (2026-07 to v0.0.612) or `<old asset id>_<version>` (before 2026-07) never match a current ref and are removed by the retention sweep.
- The cache survives restarts and is reclaimed by the secondary's retention sweep, which deletes any cached file no instance assigned to that node still references. See "Local runtime input persistence" in [secrets.md](secrets.md) for the sweep's timing rules.
- Mount materialized files read-only into the container. Explicit asset mounts may use `READ_EXECUTE` to enable execute bits; implicit env asset mounts are always read-only/non-executable.
- Reject paths that are empty, relative, directories, or dangerous container destinations.
- Fail deployment preparation if a pinned asset version no longer exists.
- Keep `workload.container.runtime.mounts` (`HostMount`) for raw host bind mounts; use `asset_mounts` only for OpenDeploy-managed config files.
- In the UI, use the compact Assets section under environment variables to select key/path/mode or create a new asset in the side pane.
