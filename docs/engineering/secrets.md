# Secrets management

## Overview

A secret is a **stable identity** — `secret_id`, with a key, space, and
directory — held as one `secrets` row (placement, the newest
`value_version`, and the `metadata` of the last write, a `WriteMetadata`
that also holds the creation time) plus one
`secret_versions` row per immutable numbered **value version**, keyed by
`(secret_id, value_version)` and holding the sealed payload (`smk_version`,
`ciphertext`, `nonce`) with the `metadata` of the write that created it.
Setting a secret appends the next value version (`v1`, `v2`, ...); a rename
or a move between directories of one space rewrites the identity row only. Both tables are materialised from
the write log by the reducer of `pq` (see `api.md`, The write log), and the
ciphertext itself never leaves the primary. The identity id survives renames, directory moves, and
rotations and is what the write API targets. A move to another space makes a
new identity (see below). Deployment
environment variables and settings pin exact versions by
`SecretRef{secret_id, version}` (stable secret id plus value version), in an
env var's `secret.secret`, a secret-valued setting, or an ingress
`cert_source.secret`; plain values use the same identity + versions
model (the `configs` and `config_versions` tables) with
`PlainValueRef{plain_value_id, version}` in an env var's
`plain_value.plain_value` or a setting's `value.plain_value_ref`. There is no
per-row id besides the pair.

Secrets and plain values share **one file system per space**: a key must be unique
among sibling secrets, plain values, and `value_directories` under the same parent
directory (absent = the implicit root). The `value_keys` table (indexed by
`(space_id, parent_id, key)`, unique `(kind, id)`) holds one row per sibling
key. No table states the law as a constraint: it holds at the end of a write
event and not between its mutations, and the writers check it
(`values.NameTaken`, and the key law of the write for a directory). Assets have their
own independent per-space file system.

A `VaultDirectory` is written through the one write (`POST /v1/write`,
[api.md](api.md#the-one-write): create, move, rename, delete — delete only
when empty, contents are never cascaded). A secret relocates with
`PostV1SecretsMove`, and a plain value with an update through the one write
(a write of the plain value move group for another space,
[api.md](api.md#space-moves)). A move
between directories of one space and a rename touch only the identity row, so
the id and every pinned reference survive unchanged.

A deployment may pin a secret, a plain value or an asset only from its own
space or the global space (space 1), the **reference-locality rule**.
Deployment creates and updates run `validateRefSpaces` over the spec and the
deployment's space and refuse a violation with
`secret_reference_outside_space` and its siblings.

A secret and a plain value keep one space for life. A move request that names
another space is a move as [api.md, Space moves](api.md#space-moves)
describes it, in one block:

- A clone under a new id in the destination holds the current value alone, as
  value version 1. `Manager.Move` opens the current version and seals it again
  under the new id, because the sealed payload is bound to the secret id. A
  locked store refuses the move with `secrets_locked`.
- Every env var pin and every ingress certificate pin of the old id is
  rewritten to the clone at version 1, and each rewritten deployment is
  validated as an update. The request lists the referencing deployments with
  the block of the last write of each as the caller saw it
  (`expected_block_seq`).
- The old object is deleted. The Manager drops its cached records and caches
  the clone.

The move is refused with `move_pins_old_version` while a deployment pins a
version that is not the current one, with `move_references_outside_space`
while a referencing deployment could not pin the clone under the locality
rule (a move to the global space always satisfies it), and with
`move_referenced_by_settings` for a value a cluster setting names, which
stays in the global space. The destination directory must belong to the
destination space, and the key must be free there. The settings check, the
referrer checks and the write run inside one write operation, so no pin can
appear in between.

Deletion removes the identity row, its version rows, and its key; the
write log keeps the history. The Manager drops the secret's cached records,
and the key is immediately reusable.
A directory still refuses a move to another space with
`value_space_move_unsupported` (`values.MoveDirectorySpace`): a
subtree move needs a move of each item. The gates run before any
reparenting, so a refused move never lands the row at its own
space's root, and the explorer's drag-and-drop and Move dialog surface the
refusal. An internal secret cannot be moved at all, and no secret moves into
or out of space 0 (see [Space 0](#space-0)). Directories reach the browser as
leaves of the core tree, at `vault_directories/<id>` under their space.

Values are decrypted during deployment preparation, cached on the node that
runs the deployment — in memory, and additionally encrypted at rest on a
secondary — and expanded at process spawn time. They never appear in stored
deployment config, the UI state stream, the cluster replication feed, or logs.
The event stream states every version of each live secret and plain value
as a leaf of the core tree, at `secrets/<id>/versions/<version>` and
`plain_values/<id>/versions/<version>` under its space. The version is the
value version, the last element of the path of the leaf
(`statetree.ValueVersion`), and not `metadata.authorship.version`, which
counts every write of the value and rises on a rename too (see
[api.md, The value version](api.md#the-value-version)). The creation time of
the value is `metadata.created_time`. Neither is on the entity. The plaintext of a plain
value is `PlainValue.value`; the browser's `Secret` is metadata only: the
sealed `smk_version`, `ciphertext`, and `nonce` are on the row and in the
tree of the primary, and `statetree.PublicLeaf` clears them from every leaf
a viewer receives. Version pickers pin `{id, version}` from the versions of
the value. A rename or a directory move rewrites the newest version in
place and keeps the versions.

A signed-in operator can also decrypt a single value on demand via the explicit
`PostV1SecretsReveal` endpoint (surfaced as the per-row "Reveal" button in the
UI). This is the **only** API path that returns a plaintext value — no
endpoint lists secrets (their metadata reaches the browser as leaves of the
state tree on the event stream), and `Set` is write-only. Reveal requests carry
`{secret_id, version}`, the same pair a reference pins, for exact-version reads. A value is decrypted into a response
solely on this explicit request; it is still never logged, replicated, or
persisted outside the encrypted store.

### Server-side generation

`PostV1SecretsGenerate` creates a secret from a specification instead of a
supplied value: the caller names it, says what kind of value it wants, and gets
back metadata. The plaintext is produced inside the process, sealed, and never
returned. That inversion is what makes `secret : create` a safe permission to
delegate on its own — a caller who cannot reveal, edit, or delete a secret can
still mint one and reference it from deployment env, which is how an agent wires
a fresh credential into a deployment end to end without the value being returned
to it by any API. The workload it binds the secret into can read its own
environment, so deployment create or update in a space is itself a path to every
secret bindable from that space; see accepted position AP-1 in
[auth.md](auth.md#accepted-positions). The builtin authz templates grant agents
exactly that and nothing more; see [auth.md](auth.md#authz-layer-backendappprimarydomainauthz).

The request nests its specification (`SecretGenerateRequest.password`) rather
than hanging fields off the request, so further generators — SSH keypairs, API
tokens, certificates — become sibling fields on the same route.

Two properties make that narrow permission safe:

- **Create-only.** An existing key is rejected. `Set` appends an immutable
  version rather than replacing one, so without this guard a caller could bury
  an operator's credential under a value that neither of them can read back.
  Rotation stays an operator action in the browser.
- **Nothing is echoed.** The response is a `BlockFrame` that states the new
  secret's metadata; the generated buffer is zeroed once sealed.

Passwords are drawn from the same alphabet as the browser generator
(`frontend/src/components/secretGenerator.js`) by rejection sampling, 16–4096
characters, defaulting to 32 with symbols off. Lengths outside the range are
rejected rather than clamped — the caller cannot read the value back, so a
silently widened length would go unnoticed. `/v1/secrets/generate` carries its
own rate limit in `run.go`, because a retry loop here writes rows nothing ever
collects and produces no visible error.

The **store** is primary-only: `secrets`, `secret_versions`, the write log
they are built from, and the wrapped SMK copies in `secret_keyslots`
live in `primary.db`, and the cluster feed never
ships them to a worker. A secondary receives only the plaintext values its own
deployments reference, and keeps them under a machine key of its own — see
"Local runtime input persistence" below.

Key files:
- `backend/app/primary/domain/secrets/secrets.go` — `Manager`, the key hierarchy, AEAD,
  and the machine-key boundary.
- `backend/app/primary/domain/secrets/store.go` — the primary's secret
  writes (keyslot rows, and secret mutations the reducer materialises)
  through `state.Write`. Sealing happens through a `secrets.SealFunc`
  callback inside the write transaction, because the AAD needs the identity
  id before the ciphertext can exist. The Manager's cache is keyed by the
  backend-internal `apigen.ValueRef` (secret id, value version), the
  kind-free form of `SecretRef`.
- `backend/app/primary/domain/secrets/generate.go` — the server-side value generators
  used by `PostV1SecretsGenerate`.
- `backend/app/primary/domain/values/` — the shared secrets/plain values namespace law:
  `ValidName` and the cross-log sibling-uniqueness check.
- `backend/lib/machinekey/machinekey.go` — the shared `Provider` boundary (KEK
  supply + AEAD helpers) used by both the primary's store and a secondary's
  local cache.
- `backend/app/secondary/localinputs/localinputs.go` — a secondary's encrypted
  at-rest copy of the runtime inputs it needs.
- `backend/lib/engine/prepare/runtimeinputs/secrets.go` — finds the
  `SecretRef` and `PlainValueRef` pins (as `apigen.ValueRef` pairs), fetches each
  needed batch, validates it, and owns the prepared in-memory caches.
- `backend/app/primary/domain/secrets/node_access.go` — `secrets.NodeProvider`,
  the secret provider of the primary's own node, which fetches through the
  same check as every node (`ResolveForNode`).
- `backend/app/secondary/secrets.go` — secondary-side mTLS batch fetcher.
- `backend/lib/engine/runner/secrets.go` — typed secret/plain value env ref expansion
  through the injected runtime-input service at spawn time.
- `backend/app/primary/webuihandler/secrets.go` — the CRUD / status / recovery endpoints.
- `frontend/src/pages/secrets.js` — the Vault page.

The secret create and value editors share a browser-side generator for random
passwords and multi-word passphrases. It uses Web Crypto for every generation;
passphrases select independently from the 2,048-word BIP39 English list. A
generated value remains only in the editor draft and is not sent to the server
until the operator saves it.

`frontend/src/components/valueOverlay.js` provides both create and edit modes
for plain values and secrets. Create mode uses the same full-size value editor but
shows only the editable name and create actions; version metadata, copy/discard
actions remain edit-only. The editor keeps the persisted original value separate
from its staged value; generating or typing changes only the staged value, and
discard restores it from the original. Secret-reference controls on the Settings
page use these same modes; a created or newly edited version is selected in the
settings draft by its returned immutable ID. Revealed secret plaintext is scoped
to the open editor or copy operation rather than cached in the Vault page rows.
When an edited value is referenced by deployments, the editor can update those
deployment environment references to the newly created immutable ID as part of
the save flow. The set request includes the caller-observed deployment IDs and
the block of the last write of each (`expected_block_seq`). The backend
validates the complete reference set and writes the new value version and
every deployment version in one block, rejecting stale or incomplete requests
without partial writes.

## Space 0

Space 0 is the cluster admin's space. It holds two kinds of secret, told apart
by name.

- **An internal secret** has a name under the prefix `internal.`. The primary
  writes it and no user does: the primary cluster CA and server mTLS material
  generated by the installer before the first service start, the workload CA,
  the web UI local CA and its issued bundle, and the certificate of each ACME
  hostname (`internal.acme.cert.<hostname>`). `Manager.SetInternal` appends a
  version and `Manager.RevealInternal` opens the newest one.
  `Manager.SetInternalWith` and `DeleteInternalWith` take a check and a step
  that run in the same write operation, which is how a certificate and its
  attempt are written in one block.
- **Any other secret of space 0** is the cluster admin's. A cluster setting
  that needs a credential can name it.

The rules, each checked in one place:

| Path | Rule | Where |
|---|---|---|
| A user creates a secret in space 0 | Needs `secret:create` at the cluster level. The request sets `system_space`. A name under `internal.` is refused with `secret_reserved_name` | `webuihandler.createSecret`, `Manager.CreateInSystemSpace` |
| A user lists secrets | A secret of space 0 is sent to a user with `secret:view` at the cluster level, internal ones included, with no value | `viewscope.Compute` |
| A user reveals, sets, renames, moves or deletes a secret | The access check in the secret's space, then a refusal of an internal secret with `secret_reserved_name` | `webuihandler.userSecret` |
| A user renames a secret into `internal.` in space 0 | Refused | `secrets.renameSecret` |
| A deployment binds a secret | A secret of another space is refused, so no deployment binds a secret of space 0 | `deployments.validateRefSpaces` |
| A cluster setting names a secret | Any space. An internal secret is refused | `webuihandler.validateSecretRef` |
| A node fetches a secret | The reference is a dependent of the node's projection | `secrets.NodeRefs` |

`secrets.NodeRefs` is the one check of the path by which a secret reaches a
node. The dependents of a node are the secrets of the deployments assigned to
it, and the certificate of the last issued attempt of each hostname it
publishes. The space of a secret plays no part. A worker's fetch
(`GetV1ClusterSecrets`) and the primary's own node (`secrets.NodeProvider`)
both go through `Manager.ResolveForNode`.

The secrets manager holds no refusal of space 0 beside these checks.
`authz.SystemSpaceAllows` still refuses every plain value and asset request in
space 0 and the creation of a deployment there; a secret request in space 0 is
left to the grants.

The prefix is reserved in space 0 alone. A secret named `internal.x` in a user
space is an ordinary secret.

**Conversion.** A store written before v0.0.637 named its internal secrets
under `opendeploy.`, and the ACME account key of a primary that obtained
certificates itself `acme_account_key`. v0.0.637 and v0.0.638 rename each to
its name under `internal.` at `secrets.Open`, with the secret id kept. The
rename and the reservation of the old names in space 0 were removed on
2026-12-02, with v0.0.638 as a required release (see
[api.md](api.md#required-release-v00638)).

**Limits.**

- Space 0 has no vault directories and no plain values.
- No secret moves into or out of space 0. A move request with space 0 as its
  destination is read as the default space, as before.
- A deployment save that names a space 0 secret as the certificate of a route
  may be refused by the certificate check before the space check, with a
  different message.

## Key hierarchy (envelope encryption)

```
root key ──────Argon2id(salt)──► recovery KEK ─┐
                                                 ├─ wrap ─► SMK ──AEAD(AAD=class+name)──► secret values
machine KEK (provider-supplied) ────────────────┘
```

- A single 32-byte **Secrets Master Key (SMK)** encrypts every value with
  XChaCha20-Poly1305. The owning secret's stable identity id is bound as
  **associated data** (`opendeploy-secret:s<secret_id>`), so a ciphertext
  cannot be moved to another secret — and renames, moves, and later versions
  never re-encrypt, because nothing else appears in the AAD. Values of one
  secret are not bound apart from each other: every value of a secret is
  revealable under the same grants, so that binding would protect nothing,
  and `value_version` is a projection the server derives from the rows
  (`nextValueVersion` in `pq/materialise.go`), not a fact to seal against.

  History note: rows written before the identity split were sealed under a
  name-bound AAD (`opendeploy-secret:user:<name>`); a re-seal sweep at every
  successful unlock rewrote them, and it was removed in 2026-08 once every
  active cluster had rolled forward. Rows written between then and v0.0.614
  were bound to `opendeploy-secret:user:s<secret_id>:v<value_version>`, and
  rows from unreleased v0.0.614 builds to `...:s<secret_id>:<seal_id>`;
  system secrets were bound to `opendeploy-secret:system:<name>` in their own
  table. `Manager.migrateSealsLocked` re-sealed all of them under the current
  binding after every successful unlock until none was left, then dropped the
  `seal_id` column and the `system_secrets` table; it was removed on
  2026-10-01 after the v0.0.614 rollout. Restoring a database from before
  v0.0.614 requires stepping through v0.0.614 with the store unlocked, and
  one from before 2026-08 through a release that carried the name-bound
  sweep as well.
- The SMK is never stored in the clear. It is stored wrapped, once per
  **keyslot**, in the `secret_keyslots` table materialised from the write
  log, one row per keyslot entity with its own `id` from `entity_ids` and
  `(kind, node_id)` unique. On the wire a `SecretKeyslot` is `{id,
  smk_version, wrapped_smk, nonce, wrapping}` with `wrapping` a union of
  `machine_key{node_id}` and `recovery_code{kdf_salt}`; it is replica class
  only and never reaches a browser. The conversion from v0.0.615 renumbered
  the old `node_id * 256 + kind` entity ids to fresh ids 1..n:
  - **machine slot** (`machine_key`, one per node) — `AEAD(SMK, machineKEK)` under
    that node's machine key, for unattended boot. Today only the primary has
    one; a replica that can take over will need its own row, which is why
    the slot is a per-node fact in the replicated log rather than a
    node-local file. Node eviction writes a delete for the evicted node's
    slot in the same block.
  - **recovery slot** (`recovery_code`, one) — `AEAD(SMK, Argon2id(rootKey,
    salt))`, the break-glass path. Its code is the **root key** of the
    cluster: the same key creates or recovers a cluster admin when nobody
    can sign in ([auth.md](auth.md#root-key)). The root key is shown once
    and never stored. The installer writes this slot with the database. A
    cluster can be without it: the primary then logs a warning at start, an
    unlock or a root key request is refused (`ErrNoRootKey`), and the
    dashboard asks a cluster admin to make one
    ([auth.md](auth.md#root-key)).

  Every keyslot write is a write operation with an author: the first run
  creates the primary's machine slot as the primary's node (`initFirstRun`),
  `RotateRootKey` creates or replaces the recovery slot as its caller (the
  primary's node for the installer and for `opendeploy primary
  new-root-key`, the calling user for `POST /v1/root-key/rotate`), and
  `Unlock` rewrites the machine slot as its caller, which is the
  user of the request or, in the installer's restore, the root key. The associated data is
  the kind name, `opendeploy-keyslot:machine` or `opendeploy-keyslot:recovery`,
  unchanged since before the table was logged, so the wrapped bytes
  survive every upgrade untouched. It is deliberately not bound to the node:
  every slot is wrapped under a different KEK, so no slot opens under
  another's key whatever the associated data says, and a per-node binding
  would only have added a rewrite that the recovery slot could never be
  guaranteed to receive.

Adding or rotating a keyslot never re-encrypts the secrets themselves.

### Why the machine key sits outside the DB

The machine KEK is *not* in the database and *not* in backups (the backup
holds the blocks of the write log alone; see [backup.md](backup.md)). So a leaked
DB or backup holds only `AEAD(SMK, KEK)` and `AEAD(SMK, recoveryKEK)` — useless
without either the on-box machine KEK or the root key.

| Attacker has… | Outcome |
|---|---|
| DB backup / replicated copy | Safe — no keyslot is decryptable |
| A secondary node's `secondary.db` alone | Safe — rows are sealed under that node's machine key, which is not in the DB, and decrypt on no other machine. Only the values that node's own deployments reference are ever present |
| A secondary node's disk (DB **and** machine key) | Exposes the values that node's deployments reference — the same values already readable from its running containers' environments. The primary's SMK and every unreferenced secret stay out of reach |
| UI stream / logs | Safe — only names, metadata, and numeric refs appear; plaintext is returned only by an explicit, authenticated `Reveal` request |
| Deployment create or update in a space, without reveal | Reads every secret bindable from that space (its own and the global space) through a workload's environment. Documented authority, not a leak: accepted position AP-1 in [auth.md](auth.md#accepted-positions) |
| Root on the primary | Game over (true of any host-side secrets manager; Phase 3 narrows the *stolen-disk / offline* case) |

## Lifecycle

- **Installation** — the primary bootstrap service generates the SMK,
  establishes a machine KEK, and writes the machine slot and the recovery slot
  before systemd starts (`primarybootstrap`). The installer prints the root
  key once. `RootKeyRotationDue` is true while the last write of the recovery
  slot was not authored by a user, and the dashboard asks a cluster admin to
  rotate the key until it is false, since whoever read the installer's output
  holds the printed key.
- **Verification** — `VerifyRootKey` derives the recovery KEK from a supplied
  key and tries the recovery slot. It needs neither the machine key nor an
  unlocked store, so the root key works on a locked primary.
- **Normal restart** — load the machine KEK via the provider, unwrap the SMK.
  Unattended.
- **Locked** — if the machine KEK cannot be recovered on this node (e.g. a
  backup restored onto a fresh machine, where the machine-key file is absent;
  the installer's restore writes `machine.id` from the restored database
  first, so the store is opened as the node whose machine slot it replaces),
  the store stays locked: the server still runs, but `resolveMany`,
  `RevealByRef` and `ResolveForNode` return `ErrLocked` (deployments
  referencing secrets **fail closed** at preparation) and writes are rejected
  until an unlock.
- **Recovery** — `Unlock(code)` derives the recovery KEK, unwraps the SMK, then
  re-establishes a fresh machine slot via the provider so subsequent boots are
  unattended again.

## Prepare-time distribution and spawn-time expansion

Typed `secret` and `plain_value` env refs are discovered during deployment
preparation (`backend/lib/engine/prepare/runtimeinputs/secrets.go`). The
runtime-input service requests all referenced secret pairs as one batch through
`SecretProvider.FetchSecrets` and all referenced plain value pairs as one batch through
`PlainValueProvider.FetchPlainValues`; this is the same prepare-time readiness boundary
used for asset materialization.

On the primary, the provider decrypts from `secrets.Manager`. On a secondary,
the provider calls the primary over the mTLS cluster endpoint
`GET /v1/cluster/secrets` with a `ClusterSecretsRequest{refs}` payload, then
returns the plaintext batch. In both cases the single `RuntimeInputs` instance
validates the complete response before storing any values in its process-memory
cache, and a secondary additionally writes them through to encrypted local
storage.

Because value versions are immutable, `EnsureSecretsReady` and `EnsurePlainValuesReady`
request only the pairs not already held: a pair always denotes the same value,
and rotation mints a new version that arrives as a new deployment version. A node that
already holds everything a config references therefore makes no request at all.

The operator injects that same `RuntimeInputs` instance into every container
runner. At process spawn time (`backend/lib/engine/runner/secrets.go`),
`EnvVar` entries with `secret` or `plain_value` are expanded from its
prepared in-memory caches. Plain values are not encrypted at rest in
the primary's own `config_versions` (a secondary's local copies are, because it
seals every runtime input the same way). Unknown references, locked secrets,
missing primary connectivity during prepare with no local copy, or no prepared
value on the node are **fail-closed** errors.

## The `machinekey.Provider` boundary

How the machine KEK is protected at rest is isolated behind one interface, in
`backend/lib/machinekey`:

```go
type Provider interface {
    Establish() ([]byte, error) // create + persist a fresh KEK
    Load() ([]byte, error)      // recover the KEK on this machine (else error)
}
```

Critically, **what the KEK wraps is provider-agnostic**: the primary's machine
slot always holds `AEAD(SMK, KEK)`, and a secondary's rows always hold
`AEAD(value, KEK)`. Only how the KEK itself is stored differs, and that is the
provider's private business. This is the seam Phase 3 plugs into, and because
both node types share it, Phase 3 covers both in one change.

The two callers differ in what a failed `Load` means. On the primary it leaves
the store locked, because the SMK is unrecoverable without the root key. On
a secondary it establishes a fresh key, because everything the old key protected
can be refetched from the primary.

Phase 1 ships one implementation, `machinekey.File` (KEK in a 0600 file in the
data dir).

---

## Secondary secret distribution

Deployments running on a secondary can reference secrets by `secret` pair. The
secondary does not receive the encrypted secrets table or SMK; it fetches only
the plaintext values needed by the deployments assigned to it, over the cluster mTLS
listener.

## Local runtime input persistence

A secondary stores the secret values and plain values it has fetched in its own
`local_runtime_inputs` table, sealed under a machine key it generates for itself.
Together with the asset cache and the durable assignment cache, this means that
once an instance has started on a node, that node holds everything needed to keep
it running and can cold-start it with the primary unreachable.

**No key hierarchy, deliberately.** The primary needs an SMK, keyslots and a
root key because losing its machine key must not lose the secrets. On a
secondary none of that applies — the primary is authoritative, so a lost or
unreadable key just means refetching. The design is therefore one machine KEK
sealing each row directly, with `kind + ref_id + ref_version` as associated data. Rows that
will not open are dropped and refetched rather than treated as an error, and a
missing key file is established rather than reported. The secondary's key is
independent of the primary's: nothing in `secondary.db` decrypts anywhere else,
including on the primary.

**What the encryption is for.** Against an attacker who already has local access
it is weak by construction: with the file provider the machine key sits 0600
beside `secondary.db`, same uid. Its value is the offline case — disk images, VM
snapshots, volume clones, support bundles, a `sqlite3 .dump` pasted into a ticket
— where ciphertext is a categorically different object to circulate than
plaintext. It is also what makes Phase 3 a provider swap on the secondary rather
than a migration of every row on every worker.

**Retention.** Persisting values is only acceptable if a node also stops holding
what it no longer needs, so a periodic sweep
(`backend/app/secondary/retention.go`) drops every stored value and cached asset
file that no instance assigned to the node still references. The reference set is
the union over the durable assignment cache, which is already the authoritative
answer to "what does this node run", and the certificate secrets of the ACME
attempts in the node's projection. While the node lacks one of those
certificate secrets, the sweep drops no secret or plain value.

The sweep runs only when every instance on the node is settled: its preparer
status is `READY` and its runner has reported a status, or the instance is not
meant to be running. A status carries no version, because an instance pins one
deployment version and its status is the status of that version. The sweep
waits while an instance that should run is still preparing or starting. It is
all-or-nothing because ids are
shared between deployments, leaving no sound way to attribute one to the instance
that has settled.

Two consequences worth knowing:

- A node that holds a value keeps running on it even if the secret is later
  deleted on the primary; revocation propagates as a config change, not
  immediately. This is intended — it is the same property that makes cold start
  work — and is safe on the assumption that a referenced secret cannot be
  deleted.
- One instance stuck mid-rollout blocks reclamation for the whole node until it
  settles. This fails in the safe direction (files are kept, never wrongly
  deleted) and self-corrects.

---

## Phase 3 (planned): TPM-sealed machine key

### Goal

Replace the on-disk machine KEK with a TPM-sealed one **where a TPM is
available**, so a stolen disk (or an offline DB+keyfile copy) cannot decrypt the
SMK on a primary, or the locally stored runtime inputs on a secondary. It must be
**opt-in via config** and **fall back transparently** to the file provider on
nodes without a usable TPM. The keyslot format, the secondary's row format, the
recovery slot, and all higher layers are unchanged — only a new
`machinekey.Provider` implementation is added.

### Mechanism

Talk to the TPM directly via `github.com/google/go-tpm` (not `systemd-creds`):
the machine KEK is generated by opendeploy at runtime, which fits a direct
seal/unseal model better than systemd's provisioned-credential model, and avoids
a hard dependency on systemd ≥ 250 and an external CLI.

```go
// in backend/lib/machinekey, alongside File
type TPM2 struct{ BlobPath string } // e.g. {dataDir}/machine.key.tpm

func (t *TPM2) Establish() ([]byte, error) {
    // 1. generate a random 32-byte KEK
    // 2. TPM2 seal it under the SRK (no PCR policy by default — see below)
    // 3. write the sealed blob to BlobPath (0600)
    // 4. return the KEK
}

func (t *TPM2) Load() ([]byte, error) {
    // read the sealed blob, TPM2 unseal -> KEK
}
```

The sealed blob is useless off the originating machine, so a stolen disk that
carries both `primary.db` and `machine.key.tpm` still cannot recover the SMK.

### Configuration and selection

Add a config knob (default preserves Phase 1 behaviour):

```
OPENDEPLOY_SECRETS_MACHINE_KEY = file | tpm2 | auto    (default: file)
```

- `file` — always the on-disk provider (today's behaviour).
- `tpm2` — require the TPM; fail startup if unavailable (for operators who want
  a hard guarantee).
- `auto` — probe for a usable TPM (`/dev/tpmrm0` present and accessible) and use
  `tpm2` if so, else `file`. This is the "transparent" mode and is the likely
  long-term default once the path is proven.

Selection happens where the provider is constructed — `secrets.Open` on the
primary and the `localinputs.Open` call site on a secondary — so the only change
in each is choosing the implementation from config.

### PCR binding

Seal to the TPM's storage root **without a PCR policy** by default. PCR binding
(measured boot state) additionally defends against an attacker booting a
different OS on the same hardware, but it is brittle: a kernel/firmware/bootloader
update changes the PCRs and breaks unseal until re-sealed. opendeploy's threat
model (leaked backup, stolen disk) is met without PCR binding, so it is not the
default. A signed-PCR policy could be a later opt-in.

### Availability — why fallback is mandatory

A TPM is not universally present, so `tpm2` cannot be the unconditional default:

- **Bare metal** — TPM 2.0 is common on post-~2016 hardware but often disabled
  in firmware.
- **Cloud VMs** — only on specific configurations: AWS NitroTPM (newer instance
  types + UEFI AMIs), GCP Shielded VMs, Azure Gen2 / Trusted Launch. Older or
  blunt instance types have none.
- **Self-hosted virt** — QEMU/KVM needs `swtpm` configured; VMware needs a vTPM;
  VirtualBox 7+ optional.
- **Containers** (Docker/LXC/K8s) — effectively never; the TPM is not namespaced.

Even when present, the resource-manager device `/dev/tpmrm0` must exist and the
service user typically needs membership of the `tss` group.

> Note on `systemd-creds`: its *encrypted credentials* feature needs systemd
> ≥ 250 (absent on e.g. Ubuntu 20.04/22.04, Debian 11, RHEL 8), and in its
> host-key mode it stores the wrapping key in `/var/lib/systemd/credential.secret`
> — on disk, like Phase 1 — so it adds little without the TPM backend. The
> security win is the TPM specifically, which is why Phase 3 targets the TPM
> directly.

### Migration / interplay

- **Enabling on an existing node** — on next start with `tpm2`/`auto`, the
  provider establishes a TPM-sealed KEK and `rewriteMachineSlot` re-wraps the
  SMK under it; the stale `machine.key` file is then removed. No secret value is
  re-encrypted.
- **Disabling / TPM lost (e.g. firmware reset, hardware change)** — on a primary
  the machine slot can no longer be unsealed → the store is locked →
  `Unlock(code)` with the root key re-establishes a machine slot under the
  currently-selected provider. The recovery slot is provider-independent and
  always works, which is exactly why it is the durable root of recoverability.
  On a secondary there is nothing to recover: the unreadable rows are dropped, a
  fresh key is established under the currently-selected provider, and the values
  are refetched from the primary on the next prepare.
