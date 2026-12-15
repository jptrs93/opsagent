# Areas of work

15 December 2026.

An area of work is a body of work planned as one sprint. Work that belongs
to an area waits for its sprint. It is listed under the area and is not done
piece by piece beside other work. This rule is the user's.

Each area lists the base case that holds until its sprint, and what is
parked under it. The first two areas come from the user. The areas under
[Proposed areas](#proposed-areas) are the assistant's reading of
[rust-primary-remaining-work.md](rust-primary-remaining-work.md) and are not
confirmed.

## Pruning and retention

Stated by the user: pruning is one area, retention is part of it, and until
the sprint nothing is ever pruned.

**Base case.** Every version of every entity is kept. Every chunk of logs
and metrics is kept. No content is deleted. A design made before the sprint
assumes this and adds no rule for a pruned record.

Parked here:

- **Pruning in the engine.** A block commits additions alone
  (`rust/crates/engine/src/store.rs`). The index, the series hash and the
  pruned counts of the projections already have a place for pruned records.
- **Retention on the worker.** Go keeps logs for 30 days and metrics for 90
  days. The Rust worker keeps every chunk (`rust/crates/worker-logs`).
- **Asset content.** The sweep of interrupted uploads, the sweep of content
  that nothing refers to, the `Deleting` state, and the delete of the bucket
  object
  ([asset-content-deletion-and-bucket-usage.md](asset-content-deletion-and-bucket-usage.md)).
- **What a prune has to keep.** An `AssetContent` and a chunk name the
  version of the settings that locates their copy. That version has to
  outlive them. A deployment version in use pins versions of secrets, plain
  values and assets in the same way. No law states the first rule yet.
- **Retention of the archive and of the backup bucket.**

## Settings, the host and the stores

Agreed with the user on 15 December 2026 and stated in
`datamodel/entities/core/system_config.dm`:

- `settings.host` is a managed host or a self-hosted cluster. A managed host
  holds nothing in the settings. A self-hosted cluster holds its listeners,
  its Web UI certificate, its backup and `keep_local_copy`. The alternative
  never changes after genesis.
- The backup of a self-hosted cluster is `BackupOff` or `BackupOn` with its
  bucket. The archive is `ArchiveOff` or `ArchiveOn` with its store. The off
  case holds nothing, and neither choice can come from a plain value.
- `settings.assets` and the store of the archive are the store of the host
  or a bucket of the cluster's own. A cluster can change them, so a small
  cluster of a managed service starts on the store of the host and can move
  to its own bucket.
- A chunk states the version of the settings that locates its archived
  copy, as an `AssetContent` does.

**Base case.** The Rust crates, Go and both browser builds keep the earlier
shape: sections for `http_web`, `https_web`, `cluster`, `backup`,
`large_assets` and `archive`. A managed host is a flag of the runtime, which
refuses a change of a host section
([primary-networking.md](primary-networking.md#host-configuration-and-settings)).

Parked here:

- **The Rust types and the engine.** Types and codecs, the validation of a
  settings write, genesis, the installer and the listeners that a
  self-hosted primary derives from the settings. The admission in
  `rust/crates/runtime/src/settings.rs` and `Engine::provision_settings` are
  replaced by the union and its law.
- **The store of a managed host.** Where a managed service keeps the assets
  and the chunks of a tenant, and its configuration.
- **A move of content between stores.** A change of `assets` or of the
  store of the archive leaves existing copies where their record says. A
  background move to the new store is not designed. The wire rule
  `SettingsLargeAssetsNotLocal@42` refuses the change in Go while content is
  in a bucket.
- **The settings page with the backup off.** `BackupOff` holds no bucket,
  so switching the backup on again starts from empty fields. The page can
  refill them from the earlier version of the settings.
- **The browser builds and Go.**

Open with the user:

- Whether the Web UI certificate of a self-hosted cluster becomes a union: a
  local CA, a certificate from a secret, or ACME.
- Whether `AssetArchive.keep_local_copy` stays in the content record.

Chosen by the assistant while writing the model, not confirmed:

- The prefixes of assets and of chunks in the backup bucket are
  `assets_path` and `archive_path` of `BackupOn`.
  They were `large_assets.s3_path` and `archive.s3_path`.
- A bucket of the cluster's own does not depend on the backup. In Go a
  separate asset bucket is used only while the backup is enabled.
- Every other setting keeps the plain-value form.
- The archive of a self-hosted cluster can name a bucket of its own.
- The archived copy of a chunk is one record with the settings version.
  The union with the one alternative `S3Archive` is gone.

## Proposed areas

Not confirmed. Each links to its section of the survey.

- **Migration of a Go cluster.**
  [Survey](rust-primary-remaining-work.md#migration-of-a-go-cluster).
- **Access for agents and service-account workloads.**
  [Survey](rust-primary-remaining-work.md#access-for-agents-and-service-account-workloads).
- **Web UI TLS.** [Survey](rust-primary-remaining-work.md#web-ui-tls).
- **End-to-end verification against Rust.**
  [Survey](rust-primary-remaining-work.md#end-to-end-verification).
- **Releases and installer.**
  [Survey](rust-primary-remaining-work.md#releases-and-installer).
- **Hardening.** [Survey](rust-primary-remaining-work.md#hardening).
