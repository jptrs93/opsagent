# Parallel Go primary log

The released Go server at `v0.0.656` uses format 8. Its generated API,
SQLite schema and startup path are unchanged. The converter reads a local
backup and publishes a separate unsigned SQLite log for development.

The migration release of the Go primary runs the same converter beside
its write log: it rewrites the history once, seals every secret again
under the keys of the next format and then converts each block as it
commits. [The storage migration of a Go cluster](../../../docs/engineering/go-storage-migration.md)
states that form. The standalone command below takes the public founding
material alone and keeps each secret as the Go primary sealed it.

## Rehearsal

Run from `backend` with consistent SQLite backups. Worker backups are optional.

Supply a public founding JSON file. Each binary value is 32 bytes in
standard base64. Use a fresh `nonce`, the initial Rust RootKey commitment
in `root_commitment`, the Ed25519 control root public key in
`root_signing_public_key` and a `node_signing_public_keys` object keyed by
decimal node ID for every node in history. Provision keys on their owning
machines. Keep private keys and root codes out of the converter. Retain
the input for a repeatable rehearsal and pin the reported tenant ID
independently before trusting the unsigned founding record.

```sh
go run ./cmd/migrate-primary upgrade public.json primary.db parallel.db worker.db
go test ./apigen2 ./storage/primarydb2/...
OPD_REPLAY_DB="$PWD/parallel.db" go test -count=1 -tags rustreplay -run TestRustReplay -v ./storage/primarydb2/migrate
```

The standalone command uses the existing Go argument parser's `upgrade`
mode. It runs no installer. It opens the inputs read-only and uses
`VACUUM INTO` to give the legacy readers disposable copies. It checks
the source hash chains, converts the history in a transaction, replays
the new log and checks any supplied worker projections. It publishes
the completed file with a hard link that fails if the path exists.
Use a private directory on a filesystem that supports hard links.
Treat the output as sensitive cluster data.

The Rust test builds a temporary Cargo project against the local crates.
It checks canonical block and entity bytes, deployment dependencies, stream
hashes and state roots. It replays through the Rust engine, syncs MatDB and
reopens it. It checks the pinned control digest and looks up migrated
credentials through Rust's permanent login and signing paths. Omit
`OPD_REPLAY_DB` to exercise a synthetic ES256 login assertion as well.

## Layout

- [apigen2](../../apigen2) generates the persistent entities, partition
  metadata, write headers and operation IDs from the shared spec. From the
  repository root, regenerate with
  `e2e inspect datamodel | python3 -B backend/apigen2/generate.py`.
- [schema.sql](schema.sql) keeps blocks, per-stream events, immutable
  mutations and the current per-series sums and next IDs. A unique index
  supports latest and historical reads. The transaction that appends a
  block also updates the sums. The state root assumes no pruning.
- [migrate](migrate) is the boundary with the released API. The first pass
  indexes content versions and settings. The second writes the new log.
  `blocks.source_block` maps retained blocks to their old numbers.
  `import_info` records the source head, primary node and tenant digest.

## History decisions

- Begin epoch 1 with the existing primary and an unsigned
  `TrustedPrimary` control record. Keep both stream heads in every seal.
  A change to `VerifiedWrites` requires the preceding control root.
- Preserve user handles and convert each ES256 credential ID and COSE
  public key into one permanent `UserKey` with an uncompressed SEC1 point.
  Repeated counter updates create no new key. Removing a credential revokes
  its key. Conflicting IDs, malformed points and other algorithms fail the import.
  Preserve the WebAuthn relying party ID. The original authenticator must
  still be available and support user verification. Review live keys before
  authorising an upgrade. The upgrade endorses those bindings prospectively.

- Preserve entity IDs, versions and authors. Drop empty writes, empty
  blocks, the synthetic space zero and orphaned version-one asset deletes.
  Renumber both streams. Map explicit groups to protocol operations.
  Preserve zero for actions whose original operation is unknown.
- Convert deployments to the container spec and deduplicate declared
  dependencies in first-use order. Map content pins to the version that
  introduced each value. A compacted asset with a single surviving content
  and repeated entity versions can still use those exact version numbers.
  Fail the import on other unresolved pins.
- Emit an ingress in the same block as the deployment version that first
  published its hostname. Collect paths for one hostname. Emit changes
  only when the publication changes. Removal deletes the ingress and
  later recreation allocates a fresh ID.
- Create one attached asset content per storage key. Use the final settings
  version for confirmed remote copies and the settings at the time of the
  event for archived chunks. This assumes the old bucket paths still work.
  No asset files or bucket objects are transferred.
- Keep user and agent sessions in reported and instance sessions in core.
  Existing
  custom grants retain their permission sets. Add ingress management to
  the nondelegated deployment rules of the two built-in admin templates.
  A policy with space exclusions becomes an exact list over the spaces
  in the imported history. Review these rules before adding more spaces,
  especially denies. The report counts each expanded policy version.
- Prefer HTTPS when both listeners were enabled. Import self-hosted
  settings with forever retention and standard custody selected.
  Leave target software unset until worker and proxy digests are available.
- The worker check compares the node identity, the converted deployment
  bytes for each assignment and the version references of sealed inputs.
  It leaves worker storage and ciphertext unchanged.

## Before cutover

The Go server still uses the original database. The new package can append
and replay accepted blocks and look up versions. Port submission, access
checks, operators, reads, projections, client and worker exchanges before
switching the application. Replay checks stored results independently of
the laws that would apply to a new request.

Existing secrets keep the original primary ciphertext, nonce and SMK
version. The old root records and wrapped key slots are in `legacy_keys`.
No private key files are required. Provision recovery
and custody on the owning machines before enabling the new secret path.
Validate actual asset retrieval, session handling and worker rebootstrap
before running a cluster on this log.
