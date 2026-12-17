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

Open http://localhost:8080 and use the first root key printed on the terminal
to create a passkey administrator with a local root signature. Keep the current key offline. Local HTTP is
for development. Use a stable HTTPS origin for remote browsers and workers.
The development command runs the worker in observation mode, following the
projection over mTLS without launching the Go reconciler. A running workload
needs a Linux worker.

The installer commits a single genesis block containing
the global workspace, a local node,
cluster and space admin templates, default roster visibility, placement
and ingress policies. It reserves pending system and global custody epochs.
On startup the local custodian observes those reservations and establishes
them in subsequent blocks. The engine persists listener settings at genesis.
Subsequent starts read those settings from the log. A listener change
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
`opendeploy-node.service`. The first root key goes to the terminal. Save it
offline. The service reads `run.json` in the data directory. The node of
the primary runs the [agent](../worker) in the same Rust process, which
uses an ordinary mTLS connection to the bound cluster listener and starts
the Go reconciler as a child. By default the node holds the containers
capability and installs the container runtime at its first start.
Containerd runs in its own service so containers survive a node restart.
Use `--no-local-worker` to found the cluster with a node that runs no
containers and installs no container runtime.

For a private web CA, supply `--web-ca /path/to/ca.pem` and configure
browser trust. The cluster CA remains separate. Invite each remote worker
from the cluster page, use its install command, and approve the enrollment.
The primary serves the node executable at `/download/opendeploy-node-<uname -m>`
and the files in `/usr/local/lib/opendeploy/releases` at `/releases/`.
A request for the node of an architecture the directory does not hold is
sent to the published release. The release picker offers the
[published releases and the ones the directory holds](../node#releases).
To offer a build that is not published, place both binaries and both
SHA-256 files in the directory. Only complete pairs appear.

## Write trust

Use `--write-trust verified-writes` (default) or `--write-trust trusted-primary`
when creating a tenant. After genesis the [control chain](../../../docs/engineering/signed-core.md#trust-by-epoch)
determines the policy. Restart flags cannot change it.

Local startup checks historical control signatures with
`--control-verification required` by default. A pinned unsigned
TrustedPrimary genesis is valid. For offline recovery, `warn` logs invalid
or missing authorisation and `disabled` skips historical control signatures.
Either option trusts the supplied decision history. Both retain structural
checks and the current epoch's seal requirements. New control changes
always require valid authorisation. Independent verifiers remain strict.

## State and disaster recovery

The default data directory is `/var/lib/opendeploy`. The private file
`master.key` (mode 0600) unlocks the primary and keeper machine slots.
Local custody material lives under `custody/`. Treat the entire data
directory as sensitive. Offline recovery uses the active root code with
the recovery slots and epoch records in a restored log.
The agent of the node has a distinct client key. Its identity derives from the independent node seed
wrapped alongside the primary master key. Standby transfers exclude the seed. Cluster server certificate renewal reuses the existing
cluster CA and primary key. A supervisor restart occurs before expiry.

The primary follows committed S3 settings unless `--backup-directory DIR`
overrides the log destination. The Replication panel reports durable and
uploaded outer blocks. The [backup scheme](../../../docs/engineering/primary-log-backup.md)
stores objects under `physical-v1/<log-id>/`. After a disaster, copy one
complete history prefix, including compacted objects, into a directory.
Use a trusted source and check the expected tenant ID. Startup authenticates
the control chain and the seals required by each epoch. A valid prefix alone cannot show that
the backup contains the latest block.

```sh
opendeploy-node restore /srv/history /srv/restored --single
opendeploy-node init --data /srv/restored --root-key-file /run/private/root-key
```

The output directory must be new. A successful restore starts a new physical
history. Start the primary against the restored directory with the same
origin, TLS and web settings. The capabilities of the node come from the
restored history.
Keep the restored primary isolated from any previous live primary.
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
general user operation signatures, historical pruning and checkpointing
are outside this build. Genesis records `Forever` for all five retention
classes.
