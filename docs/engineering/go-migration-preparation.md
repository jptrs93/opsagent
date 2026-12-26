# Preparing a Go cluster for the storage migration

**Status.** The preparation founds a cluster of the Rust format of
v0.0.667 and earlier, which this document calls the new format: a
genesis control statement, a root key with recovery slots and a master.
The [migration tool](go-primary-migration.md) of a released bundle
reads it. The conversion to the
[control model](../future-work/control-and-custody.md) is **planned**
and not built. The tool of a build of `main` stops with `the conversion
of an earlier cluster to the control model is not built yet` where it
would found the cluster.

A Go cluster moves to the Rust implementation in two steps. The
preparation release, Go v0.0.657, collects the key material the new
storage format is founded on while the cluster runs. The
[migration tool](go-primary-migration.md) of the Rust bundle then
rewrites the history on that material, offline, with the Go primary
stopped. No later Go release takes part. This note covers the preparation
release: what an operator does, what the cluster records and what the
migration tool reads. The preparation changes no stored entity and no
block.

## Prepare a cluster

1. Upgrade every worker to the preparation release, then the primary.
   The cluster protocol is unchanged. A worker of an earlier release
   removes the SSH keys and the sudo rule of its node profile when its
   session with the primary ends, so the primary restarts last.
2. Sign in as a cluster admin and open **Settings**, section **Storage
   migration**.
3. Prepare the root key. Either rotate it, under **Root key and recovery**
   or offline with `opendeploy primary new-root-key`, or type the current
   root key into the section and press **Prepare**. A rotation prepares
   the key it creates.
4. Wait for each worker to state a signing key. A worker states it when it
   connects on the preparation release.
5. Clear each blocker the section lists.

The section reads **Ready for the storage migration** when all three
hold. **Check again** reads the state anew.

Three events undo the preparation of the root key. A later rotation
prepares again, with a new tenant identifier. A revoked root key leaves
the cluster unprepared. A restore from blocks loses the two tables, so
prepare again after one. Keep the root key that prepared the cluster: it
is the root key of the cluster after the migration.

## What the root step fixes

The recovery slots of the new format are sealed under a key derived from
the root code and bound to the tenant identifier, which is the cluster
ID of that format. The tenant identifier is the digest of the genesis
control statement, which names the signing key of the leader. The slots therefore need the root code, the new master and
the whole statement at one moment, and the root code is present only
while an admin rotates or types it.

At that moment the primary generates the master of the new format and
fixes the genesis control statement. It stores one JSON record:

| Field | Content |
| --- | --- |
| `nonce` | 32 random bytes of the genesis. |
| `root` | The new `RootKey`: id 1, KDF salt, recovery public key, signing public key. |
| `root_signing_public_key` | The founder key of the control statement. |
| `leader_node_id`, `leader_signing_public_key` | The primary and the signing key derived from the identity of the master. |
| `tenant_id` | The digest of the statement. |
| `recovery_slots` | The primary master slot and the guard slot, sealed for the root holder. |
| `sealed_master` | The master (primary key, guard key, machine key, identity) sealed under the current master key of the Go cluster with the associated data `opendeploy-migration:master`. |

The statement has sequence 1, one leader, no standby, and the write
trust of a trusted leader, which that format names `TrustedPrimary`. The
migration founds the cluster on this statement exactly. Any other statement gives another tenant identifier,
and the slots do not open under it.

The sealed master opens wherever the Go secrets open: on the primary with
its machine key, and after a machine loss with the root code. No private
value of the root is stored.

## Derivations

Each derivation matches the Rust code of v0.0.667 byte for byte.
[`founding_test.go`](../../backend/lib/founding/founding_test.go) and the
Rust test `founding_material_of_the_go_preparation_opens` of that
release pin the same constants, and the Rust test opens slots the Go
code sealed. The Rust names below are of that release. A build of `main`
has no root key and none of these functions.

`derive(secret, info)` is HKDF-SHA256 with the salt `OpenDeploy/vault/v1`
and 32 bytes of output.

| Value | Derivation | Rust, v0.0.667 |
| --- | --- | --- |
| Root secret | Argon2id over the code without dashes and spaces in upper case, 16-byte salt, 3 passes, 64 MiB, 4 lanes, 32 bytes | `admin_key::root_secret` |
| Root signing key | Ed25519 from the seed `derive(root secret, "administrative signature")` | `vault::recovery::derive_root` |
| Root recovery key | HPKE DHKEM(X25519) key pair from `derive(root secret, "OpenDeploy/custodial-recovery/v1")` | `vault::recovery::derive_root` |
| Root commitment | SHA-256 of `OpenDeploy/initial-root/v1` and the initial `RootKey` fields 1, 2, 3, 4 and 6 | `RootKey::initial_commitment` |
| Founder key | Ed25519 from the seed `derive(code text, "control founder")` | `vault::founder` |
| Node and leader signing key | Ed25519 from the seed `derive(seed, "node signature")` | `vault::node_public_key` |
| Tenant identifier | SHA-256 of `OpenDeploy/control/v1` and the encoded `ControlStatement` | `ControlStatement::digest` |
| Recovery slot | XChaCha20-Poly1305 under `derive(root secret, context)`, with the context as associated data | `vault::recovery::slot` |

The slot context is `OpenDeploy/slot/v1`, the tenant identifier, one byte
that is 1 for a root, the root id as 8 bytes, the purpose as 4 bytes and
the key version as 4 bytes, all big-endian. The primary master slot holds
the key and the identity. The guard slot holds the guard key.

> **Pitfall.** The Rust primary of that format derives the founder key
> from the text of the code as typed, not from its normalised form. Go puts the code into the printed
> form first: upper case, groups of five, dashes. A code typed in another
> form into the Rust primary gives another founder key.

## Worker signing key

A worker makes 32 random bytes at start and stores them in
`member/signing.key` under its data directory, mode 0600 in a directory
of mode 0700. The Rust worker of v0.0.667 and earlier reads the same
file, so the node keeps its key across the switch.
`Node.signing_public_key` is immutable in the new format, which is why
the key is made before the migration and not by it. A node of a build of
`main` derives its signing key from one seed, and the
[conversion of the keys of a Go worker](go-worker-migration.md) is not
written.

The worker states the public key in `ClusterHello.signing_public_key`.
An earlier worker states none, and an earlier primary ignores the field.
The primary stores the key it was last told per node. An evicted worker
deletes its file.

## Tables

Both tables sit beside the log. No block mentions them, and no
materialisation rebuilds them.

- `migration_founding` holds the one record and the id of the root key
  that made it. A rotation writes it in the transaction of its block.
- `migration_node_keys` holds the signing public key per worker.

## Readiness

`GET /v1/migration/readiness` answers a cluster admin. `POST
/v1/migration/prepare` takes the current root key from a cluster admin
acting in person. The cluster is ready when the founding record belongs
to an unrevoked root key, every member worker has stated a key and no
blocker stands.

| Blocker | Remedy |
| --- | --- |
| A user holds a passkey that is not ES256 on P-256, or one that cannot be read | Remove the passkey or register an ES256 one. |
| The Web UI is served over HTTP and HTTPS | Turn one off. |
| A web or cluster listen address names a host | Give an IP address or a port alone. |
| A deployment version in view has an ingress that listens on any node | Name the node. |

The list does not cover everything the
[migration tool](go-primary-migration.md) refuses or changes. A rule with
space exclusions and a conflict between published hostnames are not
checked. A rehearsal of the tool on a copy of the store shows the rest.

## Export

`opendeploy primary founding-material` prints the public part of the
record while the primary is stopped: `nonce`, `root_commitment`,
`root_signing_public_key`, `node_signing_public_keys` with the leader
included, `tenant_id`, `root` and `recovery_slots`. It never prints the
sealed master. The migration tool does not need the export: it reads the
two tables of the store itself.

## What the migration tool does with it

The [migration tool](go-primary-migration.md#what-it-reads-and-writes)
of a released bundle, v0.0.667 or earlier, reads the two tables from the
store of the stopped Go primary.

- It refuses a store that holds no founding record or lacks the signing
  key of a node, and writes nothing.
- It founds the log on the stored statement and compares the tenant
  identifier it computes with the stored one.
- It writes the `RootKey` with id 1 and the two recovery slots.
- It gives each node the signing key the node stated.
- It opens the sealed master with the master key of the Go primary, which
  the machine key opens, and seals every secret again
  [under the keys of the new format](go-primary-migration.md#the-keys).

The tool of a build of `main` reads the same tables and stops before it
founds the cluster. For the control model the conversion builds a
founding decision in place of the statement and the `RootKey`, and
gives a new answer for the cluster ID: the stored `tenant_id` and the
recovery slots bound to it belong to the earlier form. See
[what the conversion has to do](../../rust/crates/history-rewrite/README.md).

## Tests

`go test ./lib/founding ./app/primary/domain/migration ./app/primary/domain/secrets ./app/primary/webuihandler ./app/primary/clusterhandler ./app/secondary/core`
in `backend/` covers the derivations, the rotation, the prepare route,
the hello and the blockers. The VM suite has the case `migration-ready`
and the post-flow step `migration preparation checks`, which compares the
seed on each worker with the keys the primary exports.
