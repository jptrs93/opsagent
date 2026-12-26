# The migration of a Go primary

**Status.** The conversion of a Go primary to the
[control model](../future-work/control-and-custody.md) is **planned**
and not built. The tool of a build of `main` stops with one error, `the
conversion of an earlier cluster to the control model is not built yet`,
where it would write the founding decision or key material. The
installer of that build adopts a directory with a `node.seed`, which no
tool writes yet.

The rest of this document describes the tool of a released bundle,
v0.0.667 or earlier. It converts a Go store to the Rust format of those
releases. The result is a cluster of the earlier form: a control record
founds it, a root key holds its recovery slots and a custody assignment
names each custodian. A build of `main` does not open such a cluster.
A cluster of the earlier form reaches the control model through the
[history rewrite](../../rust/crates/history-rewrite/README.md), which
is planned too and lists what the conversion has to do.

For a live upgrade from Go, use the migration and node from the mandatory
v0.0.666 release first. The imported founding policy has no cluster CA
fingerprint.

The [primary migration crate](../../rust/crates/primary-migration/src/lib.rs)
reads the store of a stopped Go primary and writes the data directory of
a Rust primary: the history in the new storage format, under the keys of
the new format. It is a standalone, offline step. The Go primary is
stopped, the tool runs, and the Rust node is installed on the directory
the tool made. [The worker migration](go-worker-migration.md) covers the
node.

## What it reads and writes

```
primary-migration --out <new directory> [--data <Go data directory>] [--db <copy of primary.db>]
```

`--data` is the data directory of the Go primary. Its `machine.key`
opens the secrets. `--db` is the store to convert and defaults to
`primary.db` of the data directory, so a copy of the store converts
while the machine key stays where it is. Without `--data` the tool
converts the history alone: the secrets keep the seal of the Go primary
and no Rust primary starts on the result.

The store and the machine key are opened read-only. SQLite rewrites the
`-shm` file beside a store it reads, and nothing else under the data
directory changes. The tool makes the new directory, refuses one that
exists or lies inside the data directory, and writes nowhere else.

| Read | Use |
| --- | --- |
| The blocks, the events of both streams and their mutations, in format 8 | The history |
| `migration_founding` | The founding statement, the root key with its recovery slots, and the master of the Rust primary, sealed |
| `migration_node_keys` | The signing key of each node |
| `nodes` | The primary node |
| `asset_store` | The asset contents the archive holds |
| `secret_keyslots`, the slot of the machine key | The master key of the Go primary |
| `machine.key` of the data directory | Opens that slot |

| Written to the new directory | Content |
| --- | --- |
| The block log files | The new history |
| `<tenant>.mat` | The materialised state at the last block |
| `master.key` | The machine credential of the Rust primary |
| `custody/` | The share of each key the primary holds |

The [preparation release](go-migration-preparation.md) stores the
founding statement, the node keys and the sealed master. A store without
them is refused. The tenant the statement gives is compared with the
tenant the record states, because the recovery slots of the record are
bound to it. That tenant identifier is the cluster ID of the earlier
form. The cluster ID of the control model is the control head at
sequence 1, so the conversion needs a new answer for it.

## What the history keeps

Every entity retained from the last block keeps its ID. Deployments
and instances keep their Go cluster IDs, which is what lets a [switched node](go-worker-migration.md#why-the-containers-keep-running)
keep its containers.

The history leaves out:

- every version of an entity the source deleted, and of what belonged to
  it alone: the instances, statuses, sessions and chunks of a deleted
  deployment, node or user. An evicted node counts as deleted;
- a reference of an old deployment version to an entity that is left
  out. The conversion refuses a store where the last version of a
  deployment, or the version of an instance that has not ended, holds
  such a reference;
- the root key and keyslot records of the Go primary;
- space 0, which the new format does not have.

The history also leaves out a version of a user, node, grant or grant
template that changes nothing the new shapes hold, and a source block
that keeps no mutation. Every block of the new history holds an event.

The chain is founded with a trusted leader, since the events of the Go
history carry no signature. Format 5 combines the two streams
in one ordered list of writes. The importer keeps the order within
each stream, placing core writes before reports in each block. Each
retained write advances the global sequence once. Imported requests
use this sequence for their nonce. A newly signed custody contribution
keeps its signed header and nonce.

## User sign-in

Review the reported IDs of accounts without a permanent key before
switching. The importer converts each passkey to a `UserKey` and reports
any non-rejected account with no active passkey. It discards each
occurrence of a password hash, the old passkey requirement and bearer
strings from user, node and agent invitations and user recoveries.
Password-only profile updates disappear. Other mutations in the same
write remain. Old password logins retain their historical operation ID
on read sessions. Issue signed agent invitations and renew unkeyed
workload sessions before relying on either to author writes.

The Go importer leaves `SystemConfig.settings.auth.public_origin` unset.
For browser sign-in, the public origin must be configured and match
the existing passkeys. Check the sign-in and root recovery arrangements
before switching. Issue new links to anyone relying on a bearer link.
A Rust v0.0.666 history takes the separate
[history rewrite](../../rust/crates/history-rewrite/README.md), which
is planned.

## The operation of each event

Every event of the new history states an operation, and holds the
mutations the Rust primary makes under that operation. The operation a
Go write stated stands where it fits. Where the Go primary made more
under an operation than the Rust primary does, and for the writes that
state none, each mutation goes by what it is:

| Mutation | Operation and author |
| --- | --- |
| An instance | `ScheduleInstances`, by the primary node |
| A node that enrols, and its later reports | `EnrollmentRequest` by the node invite, `NodeReport` by the node |
| A secret value | `SecretValue` by the user, or the bootstrap, certificate renewal and ACME operations of the primary node |
| A user | `AcceptInvite`, `UserApproval`, historical `RenameAccount` or `BootstrapAccess` |
| A passkey | `PasskeyRegister` and `DeletePasskey`, by the user |
| An asset content | `RegisterAssetContent`, then `AttachAssetContent` |
| A use of an invite | The `Consume…Invite` operation of its kind |
| The first settings | `ProvisionSettings`, by the root |
| Anything else | `EntityWrites`, by the author the Go write stated |

The reported stream follows the same rule: instance and node statuses,
sign-ins, agent sessions and chunks each state the operation that writes
them.

Some histories need a version the Go primary never wrote:

- An instance the Go history first states as ended is created as a
  standby instance and ended in the next version.
- An ACME attempt first stated past its request is created as requested
  and then updated.
- A move of an entity whose source the history leaves out is a create.

The first source block of a store that was itself imported holds
deployments before the values they pin. Its mutations are ordered so
each entity follows what it names.

## The keys

With `--data` the tool of a released bundle does what the Rust primary
of that release does at its creation, under the master the Go primary
prepared. Step 1 is where the tool of a build of `main` stops: the
control model founds a cluster with a decision that names the root
signers, the wrapping recipients, the leader's principal and its
entitlement, and has none of the records of this step.

1. The first block founds the chain: the control record with the
   primary node, the root key with its two recovery slots, the custody
   assignment of the primary node, the key of no space and the two
   machine slots.
2. Each space gets a key in the block that creates it. The primary node
   offers and accepts the key alone and keeps the share in `custody/`.
3. Every version of every secret is opened with the master key of the
   Go primary and sealed again: to the key of its space, to the key of
   no space for an issued certificate, and under the master otherwise.
   A version that keeps the value of the one before keeps its seal.
4. The primary node states the member identifier the Rust primary
   derives from its master, in place of the identifier of the Go
   primary. Every other node keeps the identifier the Go primary held.
   A worker whose identifier is not the digest of its key takes that
   digest at its first start, in
   [the certificate exchange](go-worker-migration.md#the-certificate-exchange).

If the machine key does not open the master key of the Go primary, the
store is locked and the tool stops. It never asks for the root key.

## Secrets of settings

A Rust primary opens the secret of a setting only when it is a system
secret, which is sealed to the leader scope
([`SystemConfig.system_credentials`](../../datamodel/entities/core/system_config.dm)).
The settings of a Go primary name secrets of a space: the certificate
the installer stores, a repository token, a bucket key.

| Secret of a space | New history |
| --- | --- |
| Only the settings name it | A system secret from its first version, with the same id and versions. It has no directory |
| A deployment names it too | It stays in its space. The versions of the settings leave it out. The last block copies the value to a new system secret and states one more version of the settings, which names the copy |

The author of the last write of the settings is the author of the copy
and of the added settings version. After the switch the value lives in
two secrets, and a rotation changes both.

The Go primary finds every archived asset content and chunk by the
settings in force. Each names the last version of the settings in the
new history, which is the added version when there is one.

An asset content keeps its storage key, and its object stays where the
Go primary put it in the bucket. The Rust primary reads it
[at that key](primary-asset-content.md). The tool carries no content the
Go primary held on its disk alone.

The tool refuses a secret whose new name a system secret holds already,
or starts with `internal.`.

## What changes shape

| Go primary | New history |
| --- | --- |
| A pin of a secret, plain value or asset counts the changes of the content | The pin names the entity version that first held the content |
| An asset holds its storage key and digest | An asset names an asset content, which the first asset of a storage key brings in an event of the primary node |
| A deployment holds its ingress hostnames | One ingress for each hostname, in an event after the deployment |
| Several deployments share a hostname by path prefix | The first claimant holds the hostname. A later claim is published once the holder lets go |
| A user holds passkeys | One user key for each passkey, revoked when the user removes it. The user record keeps no passkey |
| A node holds roles and follows its profile | A node holds the containers capability and names one version of its profile |
| A policy names all spaces but some | The policy names the spaces that remain |
| A secret is sealed under the master key of the Go primary | Sealed again, [under the keys of the new format](#the-keys) |

A node holds the containers capability when the Go node held the
secondary role or is the primary node, since the Go primary runs the
workloads of its own node in process. The release the Go agent reported
becomes the reported release of the node, and the node names no release
of its own.

A node of the Go primary follows the latest version of its profile. When
a profile changed after the last write of a node that names it, the
conversion adds one last block that moves the node to the version of the
profile at the last source block.

## The check

After the conversion the tool checks its own result and fails if any
check does:

- It replays the new log from its first block into an empty state file
  and compares the seal of the last block with the state the conversion
  wrote.
- Every block holds an event, and every event of the core stream holds
  the mutations of its operation.
- The settings in force name no secret of a space.
- With keys, it opens every version of every secret the way the Rust
  primary and the holder of a share open it, and compares the value
  with the value the Go store holds. It prints counts alone.

The engine seals a converted block through `Engine::restate`, which
checks neither authors nor laws: the Go primary accepted the writes
under its own rules. A unique index the engine keeps, such as the names
of nodes, stops the conversion with a panic when the source breaks it.

## What a verifier still refuses

A node that replays the whole core history through the
[verifier](../../rust/crates/engine/src/verifier.rs) refuses some of
what a real Go history converts to. On the flippingcopilot store:

| Refusal | Cause |
| --- | --- |
| An id that is not the next id | The ids of deleted entities are left out, so a later create skips them |
| A version that changes nothing | Versions of deployments and settings whose change the new shapes do not hold. An instance names a deployment version, so these cannot be renumbered |
| A settings version that names a secret version written later | The store was imported once, and its first block states settings that name a later version |

A history with none of these, such as the one the tests build, replays
through the verifier with its founding, its keys and its secrets.

## The switch

The Rust node runs on the data directory of the Go primary, because the
containers, the volumes, the logs and the metrics of the machine stay where
they are. On the machine, with the Linux bundle of the release unpacked:

```bash
systemctl stop opendeploy
./opendeploy-primary-migration --data /var/lib/opendeploy --out /var/lib/opendeploy-migrated
grep -Ev '^(#|$)|^OPENDEPLOY_(INITIAL_[A-Z_]+|PRIMARY_[A-Z_]+|NODE_INVITE|UNDERLAY_ADDRESS|PASSKEY_EXTRA_ORIGINS)=' \
  /etc/opendeploy/env > /etc/opendeploy/node.env
./opendeploy-node install primary --data /var/lib/opendeploy \
  --migrated /var/lib/opendeploy-migrated \
  --origin https://<public hostname> --underlay-address <address of the node>
```

- The tool refuses an `--out` that exists or that lies inside the Go data
  directory. Put it beside the data directory, on the same file system:
  the installer moves the files and does not copy them.
- The third command carries the settings of the Go unit to the Rust unit.
  The reconciler reads the same `OPENDEPLOY_NIX_BUILD_*` and
  `OPENDEPLOY_ACME_DIRECTORY` variables. It leaves out what the Go
  installer wrote for the first start and the addresses of the primary,
  which the Rust node reads from its options. A Go unit with no other
  variable gives an empty file.
- The installer moves what the tool made into the data directory, the
  master key last. It refuses a data directory that holds a master key. A
  run that stopped part way is run again with the same options.
- The installer then attaches to the migrated history and founds no
  cluster. It writes the member files of the node, `run.json` and the unit,
  stops and disables `opendeploy.service` and starts
  `opendeploy-node.service`.
- The listen addresses come from the migrated settings.

The files of the Go primary stay in the data directory and are not
changed.

### The certificate of the web UI

A Go primary that obtained its own certificate keeps it in
`/var/lib/opendeploy/.certs/<hostname>`, the key and the chain in one file.
The migrated settings then state ACME, and the Rust primary [takes that
certificate at launch](../future-work/rust-primary-remaining-work.md#web-ui-tls)
and does not renew it. Split the file before the install and add
`--cert /etc/opendeploy/web-cert.pem --key /etc/opendeploy/web-key.pem`:

```bash
sed -n '/BEGIN CERTIFICATE/,/END CERTIFICATE/p' /var/lib/opendeploy/.certs/<hostname> > /etc/opendeploy/web-cert.pem
install -m 600 /dev/null /etc/opendeploy/web-key.pem
sed -n '/PRIVATE KEY/,/PRIVATE KEY/p' /var/lib/opendeploy/.certs/<hostname> > /etc/opendeploy/web-key.pem
```

A primary with a certificate secret in its settings needs neither option.

### After the switch

- Switch each worker as [the worker migration](go-worker-migration.md#the-switch)
  describes. A worker takes its release from the Rust primary.
- Check [sign-in](#user-sign-in) with a permanent key. The web UI of
  the earlier form asks the holder of the founding credential to rotate
  the root key while that credential is still active.
- The containers of the node keep running. The proxy restarts with the
  release of the Rust node.

### Returning to the Go primary

```bash
systemctl disable --now opendeploy-node
systemctl enable --now opendeploy
```

The Go primary starts on its own store, so every write the Rust primary
accepted is lost. Return the workers as well. A second switch needs the
data directory without the files of the Rust primary.

## Running it

The bundle holds the tool as `opendeploy-primary-migration`. To rehearse
on a running primary, take a copy of the store with
`sqlite3 primary.db ".backup copy.db"` and pass it as `--db`. The
machine key is read where it is.

```bash
./opendeploy-primary-migration --data /var/lib/opendeploy --db copy.db --out /var/tmp/rehearsal
```

To convert the history of a copy elsewhere, with no keys:

```bash
cargo run --release -p primary_migration -- --db copy.db --out /tmp/converted
```

The tool prints the tenant, the counts of what it kept and left out,
each hostname more than one deployment claims, the secrets of settings
it moved or copied, and the result of each check.

It also compares the id counters of the Go store with the highest ids
of the new history. Where the Go primary had gone further, the ids
between belonged to deleted entities, and the Rust primary gives them
out again. The tool names each such entity type.

The types of the Go store are in `src/schema.rs`, which
`generate_schema.sh` writes from the protobuf files of the Go primary.
