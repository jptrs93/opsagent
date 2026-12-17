# The worker migration of a Go node

The Rust worker converts what a Go worker left in the data directory at
its first start there. The node keeps its identity and its running
containers. The [worker migration crate](../../rust/crates/worker-migration/src/lib.rs)
holds the conversion and the worker calls it at two points of its start.

This is the worker half of the switch. [The storage migration of a Go
cluster](go-storage-migration.md) covers the history of the primary.

## What is converted

| Go worker | Rust worker | Step |
| --- | --- | --- |
| `tls/node.key`, `tls/node.crt`, `tls/ca.crt` and the node id in `secondary.db` | `member/key.pem`, `member/cert.pem`, `member/ca.pem`, `member/node.id` | Identity |
| The last status of each instance of the node, in `secondary.db` | The reports of `worker-<node>.matdb` | Store |
| The log files, their key variants and the commit marker of each deployment, in `-log-archive/log.db` | The [log index](log-storage.md#commit-and-recovery) of `worker-<node>.matdb` | Store |

These need no conversion:

- The signing seed at `member/signing.key`, which the
  [preparation release](go-migration-preparation.md) makes, and the
  WireGuard key at `wireguard.key`. Both workers read them.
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
the certificate the Go primary issued stays valid.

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
- `go test -tags rustreplay -run TestTheRustWorkerImports ./storage/secondarydb/state`
  in `backend/` writes statuses with the Go store, converts them and
  reads each back as the status the reconciler takes. It needs `cargo`.
- `cargo run -p worker_migration --example go-worker -- <data directory> [<node id>]`
  converts a copy of a data directory and prints the statuses the Rust
  worker then holds, with the counts of log files and markers. Copy the
  `-log-archive` sibling with it. Give the node id for the node of a
  primary.
