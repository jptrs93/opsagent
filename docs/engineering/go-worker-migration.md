# The worker migration of a Go node

The Rust worker converts what a Go worker left in the data directory at
its first start there. The node keeps its identity and its running
containers. The [worker migration crate](../../rust/crates/worker-migration/src/lib.rs)
holds the conversion and the worker calls it at two points of its start.

This is the worker half of the switch. [The migration of a Go
primary](go-primary-migration.md) covers the history of the primary.

**Status.** The conversion of the keys of a Go worker is not written.
The identity step stops with one error, `the conversion of a Go worker's
keys to a node seed is not written yet`, for a directory that holds a Go
worker to adopt. The rest of this document describes the conversion to
the earlier key design. See the [key design](../future-work/key-design.md).

## What is converted

| Go worker | Rust worker | Step |
| --- | --- | --- |
| `tls/node.key`, `tls/node.crt`, `tls/ca.crt`, `member/signing.key`, `wireguard.key` and the node id in `secondary.db` | `node.seed`, `member/cert.pem`, `member/ca.pem`, `member/node.id` | Identity, not written |
| The last status of each instance of the node, in `secondary.db` | The reports of `worker-<node>.matdb` | Store |
| The log files, their key variants and the commit marker of each deployment, in `-log-archive/log.db` | The [log index](log-storage.md#commit-and-recovery) of `worker-<node>.matdb` | Store |

A Rust worker derives its signing key, TLS key and WireGuard key from
one seed in `node.seed`. A Go worker holds three independent keys: the
TLS key at `tls/node.key`, the signing seed at `member/signing.key`,
which the [preparation release](go-migration-preparation.md) makes, and
the WireGuard key at `wireguard.key`. No seed gives those three keys.
The Rust worker signs node reports, ACME submissions and
[instance-session creation](auth.md#the-session-of-an-instance) with the
signing key of its seed in either trust mode.

These need no conversion:

- The log files themselves. Both workers keep the same
  [WAL and Parquet files](log-storage.md) in the same directories, and
  the index alone differs.
- [Metric WAL and Parquet files](metrics.md#storage). On startup the Rust
  worker moves the existing metric manifests into its MatDB. Keep a copy
  of the original manifests if a rollback is planned.

The store and the log index of the Go worker are opened read-only and
are never changed, so the Go worker starts on them again.

## Why the containers keep running

The reconciler names a container by deployment, deployment version,
instance and run, and finds it at a start by deployment and instance. It
keeps the container when the worker hands it a last status of the
instance with a runner part. With no such status it starts the instance
as new and removes the container it finds.

The Go worker kept those statuses in `secondary.db`. The migration gives
them to the Rust worker with the version each had, so the version the
primary holds and the version the worker holds stay level.

Network state needs no conversion. The reconciler derives the addresses
of a container from the space, the deployment, the instance and the run,
and finds its interface in the namespace of the container.

## The identity step

The installer runs the step when it is given no invite, and the worker
runs it before it reads its identity, on a remote worker alone. It writes
the four member files when all of these hold:

- `member/node.id` is absent;
- `member/invite` is absent, since an invite asks for a new member;
- `secondary.db` states a node id. The store of the node of a Go primary
  states none, and the Rust primary writes the member files of its own
  node.

The node id is written last, because it makes the member. The worker then
checks the certificate against the key and the cluster CA as it does at
every start. The Rust primary holds the cluster CA of the Go primary, so
a certificate the Go primary issued stays valid when it names the node by
its key. [The certificate exchange](#the-certificate-exchange) covers a
certificate with another name.

## The certificate exchange

A member is named by the SHA-256 of its public key, and its certificate
states that name. A Go primary named some nodes otherwise, for example by
the hostname. The migrated history keeps that name as the identifier of
the node, and the certificate with that name opens no member tunnel.

A worker with no invite that holds such a certificate, for its key and
under its cluster CA, exchanges it before it reads its identity:

1. The worker asks the primary for a renewal on the cluster listener
   with the certificate the Go primary issued. The handshake proves that
   it holds the key.
2. The primary checks the certificate against the cluster CA, as that of
   a client, at the present time. It finds the node whose identifier is
   the name in the certificate.
3. The primary restates the identifier of the node as the digest of the
   key, in one write of its own
   ([`System.AdoptNodeKey`](../../datamodel/wire/operation_ids.dm)), and
   issues a certificate with that name. Nothing else of the node changes.
4. The worker checks the new certificate as it checks a renewed one and
   writes it as `member/cert.pem`. From here it is a member like any
   other, and [the store step](#the-store-step) follows.

The primary refuses the exchange when:

- no node holds the name;
- the node is not an active or a draining member;
- the name is itself the digest of a key, so the node is named by a key
  already;
- the digest of the key names another node.

The renewal is the one request the certificate of the Go primary opens.
After the write its name is that of no node, so a second exchange with it
is refused. The member tunnel takes a certificate named by its key alone,
before the exchange and after it.

A verifier of a release without the exchange refuses the write. The
primary and every worker switched before must run a release that has it
before the worker of such a node starts.

If the reply with the new certificate is lost after the write, the worker
still holds the certificate of the Go primary and the primary refuses it.
Start the worker with a [signed node invitation](signed-core.md#node-invitations)
for the cluster. The worker asks for the status of its key first.
The primary returns a certificate for the existing member. This uses
no invitation allowance and creates no new node.

## The store step

The step runs before the worker opens its store, with the node id of the
member. It imports when `worker-<node>.matdb` is absent and `secondary.db`
states that node or no node.

The instances of the node are the ones the projection the Go worker
stored assigns to it. An instance the node no longer holds is left out,
and so is the proxy of the node, which is no assignment.

The log index is imported whole, row for row: the Rust records hold the
fields of the three tables of `log.db`. The commit marker of a deployment
carries on, so the Rust worker commits the frames the Go worker left
after it and no frame is committed twice. The cleanup pass of the Rust
worker keeps the files of the Go worker, because the index names them.

The store is made in `.go-worker-migration` beside its place and moved
there whole. A stop part way leaves no store, and the next start imports
again.

To import again, stop the node, put back the metric manifests from the
copy and remove `worker-<node>.matdb`.

## Not converted

- The sealed runtime inputs and `machine.key`. The migrated history pins a
  secret or a plain value by another version number than the Go history,
  so a cached value could be read as another version. The worker fetches
  the inputs again from the primary.
- The asset cache, which is named by the same version numbers. A new
  start of an instance downloads its assets again.
- The stored projection. The first start of the Rust worker needs the
  primary.
- The node status. The reconciler reports it anew.
- The proxy. It restarts with the release of the Rust node.
- Log files the Go worker writes after the import. A Go worker started
  again writes its own index, and the Rust store does not follow it.
  Import again as [the store step](#the-store-step) describes.
- The earlier Rust observation series.
- `run.json` and the service unit, which the installer writes.

## The switch

Switch the primary first, as [the migration of a Go primary](go-primary-migration.md#the-switch)
describes: a worker takes its release from the Rust primary. On the
machine of a Go worker, with the Linux bundle of the release unpacked:

```bash
(cd / && find var/lib/opendeploy-metrics -name '*.manifest' | tar -cf /root/go-metric-manifests.tar -T -)
grep -Ev '^(#|$)|^OPENDEPLOY_(INITIAL_[A-Z_]+|PRIMARY_[A-Z_]+|NODE_INVITE|UNDERLAY_ADDRESS|PASSKEY_EXTRA_ORIGINS)=' \
  /etc/opendeploy/env > /etc/opendeploy/node.env
./opendeploy-node install worker --data /var/lib/opendeploy \
  --cluster-addr <cluster address of the primary> \
  --release-url https://<public hostname of the primary>/releases
```

- The first command keeps the metric manifests for a return to the Go
  worker.
- The second carries the settings of the Go unit to the Rust unit, without
  what the Go installer wrote for the first start and the addresses of the
  primary. A Go unit with no other variable gives an empty file.
- The installer is given no invite, so it runs the identity step. It takes
  the release from the primary, writes `run.json` and the unit, stops and
  disables `opendeploy.service` and starts `opendeploy-node.service`.
- A node the Go primary did not name by its key
  [exchanges its certificate](#the-certificate-exchange) at this first
  start. The log of the worker and the log of the primary each state it
  in one line.

The containers of the node keep running, and the proxy restarts.

To return to the Go worker:

```bash
systemctl disable --now opendeploy-node
tar -C / -xf /root/go-metric-manifests.tar
systemctl enable --now opendeploy
```

## Check a migration

- `cargo test -p worker_migration` in `rust/` covers the conversion on a
  store with the schema of the Go worker.
- `cargo test -p runtime --test runtime go_cluster` covers the
  certificate exchange on the primary, its refusals and the cluster
  listener. `cargo test -p engine go_cluster` covers the write and what a
  verifier takes of it. `cargo test -p worker go_worker` covers a member
  directory that holds the certificate of a Go primary.
- `go test -tags rustreplay -run TestTheRustWorkerImports ./storage/secondarydb/state`
  in `backend/` writes statuses with the Go store, converts them and
  reads each back as the status the reconciler takes. It needs `cargo`.
- `cargo run -p worker_migration --example go-worker -- <data directory> [<node id>]`
  converts a copy of a data directory and prints the statuses the Rust
  worker then holds, with the counts of log files and markers. Copy the
  `-log-archive` sibling with it. Give the node id for the node of a
  primary.
