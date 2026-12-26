# Self-hosted Rust primary

The primary role of [opendeploy-node](../node) hosts one cluster. It serves the [browser fork](../../../frontend-rust)
and the public API on one listener, and the [Rust worker](../worker) on a
separate HTTP/2 listener with mutual TLS. Use a new data directory. See [migration constraints](../../../docs/go-divergences.md) for existing clusters.

## Run from source

Start in the repository root with Rust, OpenSSL, Go, Node, pnpm and npm
installed. The frontend build installs the matching wasm-bindgen CLI and
WASM target when necessary.

```sh
(cd frontend-rust && pnpm install --frozen-lockfile && pnpm run build)
(cd rust && cargo build --locked -p node)
rust/target/debug/opendeploy-node init --data ./rust/target/demo \
  --origin http://localhost:8080 --web frontend-rust/dist
rust/target/debug/opendeploy-node run --data ./rust/target/demo --observe-only
```

Open http://localhost:8080 and use the root phrase printed on the terminal
to create a passkey administrator with a local root signature. Keep the phrase offline. Local HTTP is
for development. Use a stable HTTPS origin for remote browsers and workers.
The development command runs the worker in observation mode, following the
projection over mTLS without launching the Go reconciler. A running workload
needs a Linux worker.

The installer commits a single genesis block. It opens with the founding
[control decision](../control/README.md), which states the root, the
leader with its custody entitlement, the verification policy and the
cluster identity: the fingerprint of the internal CA and a random nonce.
The control head of the decision is the cluster ID, which the nonce makes
unique. The block also contains the global workspace, a local node,
cluster and space admin templates, default roster visibility, placement
and ingress policies. It reserves the first custody epochs of the
ingress scope, the leader scope and the global space, and creates the
first guard key with its recovery copy. The leader establishes the key
of the leader scope in the same block and seals the cluster credentials
to it. On startup the local custodian observes the other reservations
and establishes them in subsequent blocks. The engine persists listener settings and the
public origin at genesis. Set `--origin` to the browser-facing HTTPS
origin even when a proxy terminates TLS. Include a nonstandard port and
omit the trailing slash. The hostname is the WebAuthn relying party ID.
HTTP on `localhost` is supported for development. Other HTTP origins and
IP addresses leave passkeys disabled.

Subsequent starts read the public origin from the log. Changing it in
Settings revokes **every passkey**, even if the previous origin is restored.
Keep the root phrase available for recovery. Changing a listener or the origin
causes the process to exit so systemd can rebind it. Restart a foreground
process manually. SIGTERM and Ctrl-C allow the appender to finish submitted
blocks. An exchange may lose its reply during shutdown.

## Install a Linux cluster

Run [build-linux.sh](../../scripts/build-linux.sh) on the build machine
with Docker available. It uses the host architecture and builds both Linux
executables, the Rust node and Go reconciler. The node holds the browser
code. The script packages the release checksums with them.

```sh
OPD_SELF_VERSION=0.1.0 rust/scripts/build-linux.sh
```

The resulting bundle is under `rust/target/opendeploy-0.1.0-linux-<arch>.tar.gz`.
Use `OPD_STAGE` to choose the staging directory. Set `OPD_RUNTIME_DIR` to a
directory of the pinned containerd and runc downloads for offline provisioning.
The installer otherwise fetches them. It verifies the pins in both cases.

Extract the bundle on a dedicated machine that meets the
[Linux host requirements](../node#linux-host-requirements). Run the following
from the extracted directory, replacing the host, network address and PEM
paths with those for the cluster.

```sh
sudo ./opendeploy-node install primary --origin https://primary.example.org \
  --https 0.0.0.0:443 --cert /etc/tls/web-chain.pem --key /etc/tls/web-key.pem \
  --cluster 0.0.0.0:9443 --underlay-address 192.0.2.10
```

The [Rust installer](../node/src/install.rs) creates genesis before enabling
`opendeploy-node.service`. Without `--root-bundle` it prints the root
phrase once, before it writes the first block, and stores it nowhere.
Write it down and keep it offline. To keep the phrase off the server, make the root on another
device with `opendeploy-node root create` and pass its bundle file as
`--root-bundle`. See [creating a root](../../../docs/engineering/secrets.md#creating-a-root).
The service reads `run.json` in the data directory. The node of
the primary runs the [agent](../worker) in the same Rust process, which
uses an ordinary mTLS connection to the bound cluster listener and starts
the Go reconciler as a child. By default the node holds the containers
capability and installs the container runtime at its first start.
Containerd runs in its own service so containers survive a node restart.
Use `--no-local-worker` to found the cluster with a node that runs no
containers and installs no container runtime.

For a private web CA, supply `--web-ca /path/to/ca.pem` and configure
browser trust. The founding decision states the fingerprint of the
separate internal CA. Startup checks the stored CA against the control
state. Invite each remote worker
from the cluster page, use its install command, and approve the enrollment.
The primary serves the node executable at `/download/opendeploy-node-<uname -m>`
and the files in `/usr/local/lib/opendeploy/releases` at `/releases/`.
A request for the node of an architecture the directory does not hold is
sent to the published release. The release picker offers the
[published releases and the ones the directory holds](../node#releases).
To offer a build that is not published, place both binaries and both
SHA-256 files in the directory. Only complete pairs appear.

## Write trust

Use `--write-trust verified-writes` (default) or `--write-trust trusted-leader`
when creating a cluster. After genesis the verification policy of the
control state names the [trust mode](../../../docs/engineering/signed-core.md#trust-modes).
Restart flags cannot change it. A control decision does, with
`opendeploy-node root propose trust`.

Local startup replays the log under the
[control sequence](../../../spec/index.html#control-sequence). It checks
the founding decision against the cluster ID of the log, the
authorisation of every later decision and the seal that each block
requires. Both trust modes require the authorisation and no flag relaxes
it. The founding decision carries no signature. The leader logs
`control checkpoint <seq>:<digest>` at its start and after each
decision. A worker can pin that value with `--trusted-checkpoint`.

## State and disaster recovery

The default data directory is `/var/lib/opendeploy`. The private file
`node.seed` (mode 0600) derives the signing key, TLS key and WireGuard
key of the node and the machine key of its local store. The local store
under `custody/` holds the guard key versions and the custody material,
each sealed under the machine key. A start removes the material that no
record names or that the leader may not hold under its control state. Treat the entire data directory as
sensitive. The seed has no recovery copy and never leaves the machine.
The node's agent connects with the TLS key of the same seed. A
[leader replacement](../../../docs/engineering/secrets.md#replacing-the-leaders-identity)
gives the node a new seed.
Cluster server certificate renewal reuses the existing
cluster CA and primary key. A supervisor restart occurs before expiry.
[Cluster CA rotation](../../../docs/engineering/secrets.md#rotating-the-internal-cluster-ca)
replaces both keys on commit. The host retires the old member TLS
connections, renews its own worker certificate locally and reschedules
the renewal deadline. The public listener stays available for recovery.

The primary follows committed S3 settings unless `--backup-directory DIR`
overrides the log destination. The Replication panel reports durable and
uploaded outer blocks. The [backup scheme](../../../docs/engineering/primary-log-backup.md)
stores objects under `physical-v1/<log-id>/`. After a disaster, copy one
complete history prefix, including compacted objects, into a directory.
Use a trusted source and check the expected cluster ID. Startup authenticates
the control sequence and the seal that each block requires. A valid prefix alone cannot show that
the backup contains the latest block.

```sh
opendeploy-node restore /srv/history /srv/restored --tenant "$CLUSTER_ID"
```

The output directory must be new. A successful restore starts a new physical
history. The restored directory holds no `node.seed` and no local store.
Startup never replaces an identity, and a machine without the leader's
`node.seed` refuses to start. `root replace-leader-identity` with
`--accept-head` refuses a history with another core head. The restore of a lost leader on such a
directory with the root is **planned**. See
[leader identity and root recovery](../../../docs/future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader).
The capabilities of the node come from the restored history.
Keep a restored primary isolated from any previous live primary.
Asset **content** needs its own copy. Preserve the local `assets/` directory
for local-only uploads or keep the referenced object bucket available.
A physical log backup contains asset records and hashes. It does not include
the files, certificates supplied by the host or worker observations.

## Verification and scope

Run [the forked tests](../../../testing-vms-rust) with
`testing-vms-rust/run.sh all` on a machine with Docker and Lima. The run
starts two disposable Ubuntu guests in sequence. The first runs the
installed primary and a local worker. The second enrolls as a remote
worker over HTTPS and then uses the mTLS listener. Use
`testing-vms-rust/run.sh` for just the native and browser tests.
The workspace tests cover the engine, transports, recovery, worker
storage and protocol independently.

The [integration differences](../../../docs/go-divergences.md)
include operation ID changes and retired endpoints. Host-supplied web
certificates are supported. Workload certificates, shared unlock schemes,
general user operation signatures, historical pruning and replay from a
checkpoint are outside this build. Genesis records `Forever` for all five retention
classes.
