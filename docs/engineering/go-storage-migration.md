# The storage migration of a Go cluster

The migration release of the Go primary keeps a second copy of the write
log in the storage format of the Rust primary. It rewrites the history
once, when it starts on a [prepared cluster](go-migration-preparation.md),
and then converts each block as it commits. The Go primary keeps serving
from its own tables. Nothing reads the second copy until a later release
switches the cluster to the Rust primary.

## What the primary keeps

The storage of the next format is the directory `next` under the data
directory of the primary.

| Path | Content |
| --- | --- |
| `next/log.db` | The log in SQLite, with the progress of the conversion. |
| `next/data/` | The data directory of the Rust primary: `master.key`, `custody/` and the block log files. |

Removing `next` while the primary is stopped is always safe. The next
start migrates the history again.

## When the history migrates

The primary migrates at a start when three things hold: the cluster is
[ready](go-migration-preparation.md#prepare-a-cluster), the secrets store
is unlocked and `next/log.db` holds no converted history. Otherwise the
primary starts as before and **Settings**, section **Storage migration**,
row **Storage**, gives the reason.

| Stage | Meaning | What to do |
| --- | --- | --- |
| Not ready | Nothing is migrated and the preparation is incomplete. | Finish the preparation, then restart the primary. |
| Locked | The secrets store is locked, so the master of the next format cannot be opened. | Unlock with the root key, then restart the primary. |
| Failed | The migration, or a later start of it, met the error the row states. | Fix the cause and restart, or remove `next` to migrate again. |
| Following | The history is rewritten and each block follows its commit. | Nothing. |

A stage other than Following never stops the primary. The write log is
not touched by the migration.

## What the new history holds

The first migration fixes the **cut**: the last block of the write log at
that start. Blocks up to the cut are rewritten as history. Later blocks
are converted one for one.

The history up to the cut leaves out what the cluster deleted:

- an entity deleted before the cut, with every version it had;
- what belonged to it alone: the instances of a deleted deployment with
  their statuses and sessions, the log and metrics chunks of a deleted
  deployment or node, the statuses of a deleted node, and the sessions,
  invites and recoveries of a deleted user;
- a node that was evicted, and a node whose enrolment was cancelled.

An entity that survives keeps every version. An old version of a
deployment loses an environment variable, an asset mount, a cross mount
or an HTTPS certificate whose secret, plain value, asset or deployment
was dropped. The migration stops with an error when a version in use
names a dropped entity. A version is in use when it is the last version
at the cut or an instance that has not ended runs it.

Other references to a dropped entity stay as written: a grant, a policy
or an ACME attempt may name an identifier the new history never held.

After the cut nothing is dropped. A delete converts to a delete.

### Hostnames shared between deployments

The Go primary lets several deployments publish one hostname, each under
its own path prefix. The next format publishes a hostname for one
deployment. The deployment that claimed a hostname first holds it. The
routes another deployment has for it are left out, and are published in
the block in which the holder lets the hostname go.

A shared hostname does not block the migration. **Settings**, section
**Storage migration**, row **Shared hostnames**, lists each one, and the
report of a [rehearsal](#check-a-migration) names the holder. Give each
deployment its own hostname before the switch to the Rust primary, or
the routes that are left out stop being served at the switch.

### Secrets of settings

A setting of the Go primary may pin a secret of any space. The next
format lets a setting pin a system secret alone, because the Rust primary
opens the secret of a setting with its master, and the master seals no
secret of a space. The migration keeps each pin as written.

A setting that pins a secret of a space does not block the migration.
**Settings**, section **Storage migration**, row **Secrets of settings**,
lists each one. Before the switch to the Rust primary, create a system
secret with the value and select it for the setting. What a pin of a
space costs at the switch:

| Setting | At the switch |
| --- | --- |
| `https_web.tls_cert_pem` | The Rust primary does not start. |
| `repo.github_token` | The Rust primary cannot open the token. |
| `backup.s3_secret_access_key`, `large_assets.s3_secret_access_key` | The Rust primary cannot open the key of the bucket. |

The installer of the Go primary puts the certificate it is given in the
default space, so a cluster installed with its own certificate has the
first row.

### The node of the primary

The new history changes two fields of the node of the primary. Its
identifier becomes the one the Rust primary derives from its master, and
it holds the worker role, because the Go primary runs the workloads of
its own node in process.

## Keys and secrets

The migration makes the key records a Rust primary writes for itself, on
the [founding record](go-migration-preparation.md#what-the-root-step-fixes):

- Block 1 is a founding block with no source block. It holds the control
  record, root key 1 with its two recovery keyslots, the custody
  assignment of the primary, the pending system key and the two machine
  keyslots of the primary.
- The first source block follows as block 2 and opens with the
  establishment of the system key.
- Each space gains its custodial key in the block that creates the space:
  the pending key, the contribution of the primary and the establishment.

Every version of a secret is opened with the key of the Go primary and
sealed again. A secret with a space, and a certificate issued by ACME, is
sealed under the custodial key of its space or of the system. Any other
system secret is sealed under the master. The value of a custodial secret
cannot be empty: the migration stops and names the secret.

`next/data/master.key` and the share files under `next/data/custody/` are
written before the transaction that holds their key commits. A start
reads the shares back from the files and mints nothing twice.

The origin bound into each sealed value is 32 zero bytes. The Rust
primary compares the origin on a write it accepts and never on replay.

## The order of the commits

The engine of the Go primary seals a block, converts it, and then commits
in this order:

1. the conversion writes the new block inside an open transaction of
   `next/log.db`;
2. the write log commits;
3. `next/log.db` commits;
4. the block is appended to the log files and synced.

A block that has no form in the next format fails step 1. The process
stops before the write log commits, as it does for a storage failure, so
the write is lost and the next start rebuilds the state. The
[refusals](#writes-this-release-refuses) exist so that no accepted write
reaches this stop.

A start repairs each gap a crash can leave:

- after step 2, `next/log.db` lacks the block: the start converts every
  block the write log holds beyond the converted ones;
- after step 3, the log files lack the block: the start compares every
  block of the files with `next/log.db` and appends the rest.

The files are never ahead of `next/log.db`, and `next/log.db` is never
ahead of the write log, unless a file was replaced. The start then
reports Failed and leaves all three as they are.

The conversion holds its state in memory. A start rebuilds it by
converting the migrated blocks again without writing, and checks that the
count of blocks and the tenant identifier match what `next/log.db` holds.

## Writes this release refuses

The release refuses, on every cluster, what the next format cannot hold:

| Write | Refusal |
| --- | --- |
| A passkey that is not an ES256 key | `passkey_algorithm` |
| Settings that serve the Web UI over HTTP and HTTPS at once, or that give a listen address as a host name | group rule `SETTINGS_LISTENERS` |
| An ingress that listens on any node | `networking.ingress.listen.node` is invalid |

While the stage is Following it also refuses a request for the enrolment
of a node (`enrollment_after_migration`). A node enters the new history
with its signing key, and a machine states that key only when it first
connects as a member. Enrol nodes before the migration, or remove `next`,
enrol, and let the next start migrate again.

## A new root key

The founding record fixes the root key and the master of the next
format. A root key rotation, a typed root key under **Storage migration**
and `opendeploy primary new-root-key` each write a new founding record,
so each drops `next` and migrates again with a new tenant identifier.

## Backup and restore

The backup holds the write log of the Go primary alone. A restore from
blocks removes `next` and loses the founding record, so the restored
cluster is not ready: prepare the root key again and restart.

## Not migrated yet

These differ from a history a Rust primary writes. Each is work for the
switch release and none stops the Rust primary from starting.

- `Node.reported.key_material` is absent on every node. The Rust primary
  writes it for its own node at its first start.
- The primary alone has a custody assignment. The Rust primary gives one
  to each node it admits.
- A converted event carries operation 0 where the Go write had no
  operation of the next format. The verifier of a Rust worker refuses
  such an event, so a worker cannot yet verify the migrated history.
- The Rust worker converts the store of a Go worker at its first start:
  see [the worker migration of a Go node](go-worker-migration.md). The
  installer that puts the Rust node on a Go host is not built.
- The archive status of an asset is read at the first migration and at
  each start, and not from the block that changed it.

## Check a migration

- `opendeploy primary rehearse-migration` on the host of the primary
  migrates a snapshot of the write log into a temporary directory with
  the keys of the host, opens every migrated secret and compares it with
  the value the cluster holds, prints a report and removes the
  directory. The primary may run, and nothing of the cluster changes.
- `opendeploy primary migration-status` prints how far `next/log.db`
  reaches beside the write log.

- `go test ./storage/blocklog ./storage/disklog ./storage/primarydb2/... ./lib/custody ./app/primary/domain/migration`
  in `backend/` covers the file format, the levelling, the conversion and
  the follower.
- `go test -tags rustreplay -run Rust ./storage/primarydb2/migrate`
  replays a converted history with the Rust engine, unlocks it from
  `master.key` and opens migrated secrets. It needs `cargo`. With
  `OPD_NODE_BINARY` set to an `opendeploy-node` binary it also starts the
  Rust primary twice on a migrated directory.
- `go run ./cmd/migrate-primary upgrade <founding.json> <primary.db> <out.db> [<secondary.db>...]`
  in `backend/` converts a copy of a database into a new file and prints
  the report. It takes the public founding material alone, so it keeps
  each secret as the Go primary sealed it. Use it to rehearse the drop
  policy on a copy, and not to make a history the Rust primary can open.
