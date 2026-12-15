# Worker

The [installer](../node/src/install.rs) activates a matching pair of
binaries. Systemd starts `opendeploy-node`. This process owns the node
identity, the Rust client connection, the durable projection and the report
streams. Its [Go child](../../../backend/cmd/reconciler) runs the machine
reconciler, including networks, container management, profiles and ACME.
Both processes run as part of the same systemd service. If the child exits
unexpectedly the parent exits too, so systemd can restart the pair.

Build a matching pair from the repository root on Linux. The
[VM build script](../../../testing-vms-rust/build-linux.sh) also stages
both files and their checksums for each configured release.

```sh
export OPENDEPLOY_VERSION=0.1.0
(cd rust && cargo build --locked --release --bin opendeploy-node)
(cd backend && CGO_ENABLED=0 go build -trimpath \
  -ldflags="-X github.com/jptrs93/opsagent/backend/util/version.Version=$OPENDEPLOY_VERSION" \
  -o ../rust/target/release/opendeploy-reconciler ./cmd/reconciler)
```

## Joining and reconnecting

Run `opendeploy-node install worker` on a remote node. Supply `--cluster-addr HOST:PORT` and the node invite
link through `OPENDEPLOY_NODE_INVITE`. The installer also accepts
`--invite`. The worker generates its machine identity under
`<data>/member`, using `/var/lib/opendeploy` by default.
It checks enrollment status over the public web tunnel and requests
enrollment if the primary has no record of that identity. The private
key stays on the worker. Approval lets it collect its member certificate.

HTTPS uses the web trust roots plus an optional PEM file named by
`--web-ca`. An HTTP invite sends the enrollment request in clear
text. Use HTTP only in an isolated test network. The fingerprint in the
invite pins the cluster CA for subsequent mutual TLS. A restart with a
valid local certificate needs no invite.

The installer keeps the invite only in `member/invite` until enrollment
succeeds. Subsequent restarts use the assigned node ID and certificate.

A worker on the primary shares the process and the data directory
with the primary. It reads the host-provisioned member identity and connects
as node 1 over the same HTTP/2 listener as other workers.

`--enroll-only` exits after obtaining credentials. `--observe-only` connects
and follows the projection without starting the child or applying machine
changes. These modes are useful when testing enrollment and the tunnel on
a development machine.

## Application and recovery

1. The worker opens `Connect` and receives the committed status watermarks
   and the API origin for instance session sockets. This exchange remains
   open for Nix store resets and eviction.
   If eviction happened while the worker was offline, an authenticated
   HTTP 410 on the member tunnel triggers the same teardown. The worker
   marks the installation as evicted, asks the reconciler to stop the
   workloads and removes its cached snapshot, inputs and member keys.
   A generic access denial leaves the local identity intact.
2. `FollowProjection` starts with a fresh snapshot. The Rust client applies
   subsequent updates to its map of encoded leaves. Empty updates can
   advance the sequence without entering the machine reconciler.
3. The parent assembles a full machine snapshot from the current view,
   including pinned deployments and the node's assigned profile. It saves
   that snapshot in `worker.sqlite` before sending it to the child. Only a
   successful network application releases the corresponding drain waits.
4. Node and instance statuses are recorded locally before submission.
   After reconnecting, the worker skips versions the primary has already
   committed, even if the corresponding receipt was lost.
5. After about 15 seconds without a live initial snapshot, the worker can
   use its last local snapshot. This disables volume sweeping and ACME
   orders until a live snapshot arrives. The Go reconciler seals cached
   secret and plain value pins with `member/inputs.key` and controls their
   retention. The Rust process stores the sealed rows in SQLite. A cache
   miss needs a live primary.
6. The [worker logs crate](../worker-logs) handles live reverse queries,
   log and metric compaction and archive sync. The worker polls for archive
   work every 30 seconds.

## Process boundary

Stdin and stdout carry newline-delimited JSON objects. Each has a `kind`
and optional `data`. The first frame restores the sealed inputs. Snapshots,
control messages, status and metric reports are one-way events. Requests
from the child for runtime inputs, assets, GitHub credentials, instance
sessions and ACME writes carry a nonzero `id`. The parent replies with
that ID and either `data` or `error`. Requests can complete in any order.
Asset transfers stream into private temporary files. The child opens the
file and unlinks it before consuming the bytes.

The node and reconciler share a release version. The node prepares the
requested release through the [shared installer](../installer), using the
version and both SHA-256 values from the projection. It switches `current`
and exits. Systemd restarts the entire node, including a colocated primary.
A failure is reported as an agent failure.
The worker retries after five minutes or on a change to either release.
The proxy image uses the installed Go binary for this release. The proxy
cannot yet be upgraded independently.

## Checks

Run these from the repository root. The Rust and Go tests both check
the same [projection fixture](../../../backend/cmd/reconciler/testdata/desired.json).

```sh
(cd rust && cargo test -p worker -p client -p projection -p runtime --all-features)
(cd backend && go test ./cmd/reconciler ./app/secondary/core ./app/secondary/reconciler)
```

Run [testing-vms-rust/remote.sh](../../../testing-vms-rust/remote.sh) for
the remote installation test. It starts a local primary and a temporary
Linux VM with Lima. The guest downloads both binaries over HTTPS using a
temporary web CA, enrolls over the public tunnel and runs a real container.
The test checks invite removal, upgrades the node service and verifies that the same workload
survives and its logs can still be read over the cluster tunnel. It then
evicts the stopped worker and checks teardown on reconnect. With an
existing Linux release stage, set `OPD_PREBUILT=true` to skip rebuilding
the guest binaries.
