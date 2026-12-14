# Self-hosted Rust primary

This binary hosts one cluster. It serves the [browser fork](../../../frontend-rust)
and the public API on one listener, and the [Rust worker](../worker) on a
separate HTTP/2 listener with mutual TLS. Use a new data directory. A Go
primary database and Go log need migration before they can be used.

## Run from source

Start in the repository root with Rust, OpenSSL, Go, Node, pnpm and npm
installed. The frontend build installs the matching wasm-bindgen CLI and
WASM target when necessary.

```sh
(cd frontend-rust && pnpm install --frozen-lockfile && pnpm run build)
(cd rust && cargo build --locked -p primary -p worker -p runtime --bin restore --bin opendeploy-primary --bin opendeploy-worker)
rust/target/debug/opendeploy-primary --data ./rust/target/demo \
  --origin http://localhost:8080 --web frontend-rust/dist
```

Open http://localhost:8080 and use the first root key printed on the terminal
to create the administrator. Keep the current key offline. Local HTTP is
for development. Use a stable HTTPS origin for remote browsers and workers.
The development command starts the primary alone. A running workload needs
a Linux worker.

A fresh cluster has a system space, the global workspace, a local node,
cluster and space admin templates, default roster visibility, placement
and ingress policies. The engine persists listener settings at genesis.
Subsequent starts read those settings from the log. A listener change
causes the process to exit so systemd can rebind it. Restart a foreground
process manually. SIGTERM and Ctrl-C allow the appender to finish submitted
blocks. An exchange may lose its reply during shutdown.

## Install a Linux cluster

Run [build-linux.sh](../../scripts/build-linux.sh) on the build machine
with Docker available. It uses the host architecture and builds both Linux
executables for the worker, the primary, the offline restore tool, release
checksums, installers and the browser distribution.

```sh
OPD_SELF_VERSION=0.1.0 rust/scripts/build-linux.sh
```

The resulting bundle is under `rust/target/opendeploy-0.1.0-linux-<arch>.tar.gz`.
Use `OPD_STAGE` to choose the staging directory. Set `OPD_RUNTIME_DIR` to a
directory of the pinned containerd and runc downloads for offline provisioning.
The installer otherwise fetches them. It verifies the pins in both cases.

Extract the bundle on a dedicated Linux machine with systemd and run the
following from the extracted directory, replacing the host, network address
and PEM paths with those for the cluster.

```sh
sudo bash install-primary.sh --origin https://primary.example.org \
  --https 0.0.0.0:443 --cert /etc/tls/web-chain.pem --key /etc/tls/web-key.pem \
  --cluster 0.0.0.0:9443 --underlay-address 192.0.2.10
```

The installer runs `--init-only` before enabling the service so the first
root key goes to the terminal. It installs `opendeploy-primary.service`
and, by default, `opendeploy-worker.service` with a separate containerd
service. Use `--no-local-worker` to omit the local worker. For a private
web CA, supply `--web-ca /path/to/ca.pem` and configure browser trust.
The cluster CA remains separate. Invite each remote worker from the cluster
page, use its install command, and approve the enrollment. The primary
serves `/install-worker.sh` and the files in `/usr/local/lib/opendeploy/releases`.
Publish both binaries and both SHA-256 files there for each new version
and architecture. Only complete pairs appear in the release picker.

## State and disaster recovery

The default data directory is `/var/lib/opendeploy`. A single local
`master.key` unlocks the cluster secrets at startup. It is a private file
with mode 0600. Treat the entire data directory as sensitive. The current
root key can recover the master from its wrapped record in a restored log.
The local worker has a distinct client key. Its identity is reproducible
from the master. Cluster server certificate renewal reuses the existing
cluster CA and primary key. A supervisor restart occurs before expiry.

The primary follows committed S3 settings unless `--backup-directory DIR`
overrides the log destination. The Replication panel reports durable and
uploaded outer blocks. The [backup scheme](../../../docs/future-work/primary-log-backup.md)
stores objects under `physical-v1/<log-id>/`. After a disaster, copy one
complete history prefix, including compacted objects, into a directory.
Use a trusted source. The current block signature is a placeholder.

```sh
restore /srv/history /srv/restored --single
opendeploy-primary --data /srv/restored --init-only --root-key-file /run/private/root-key
```

The output directory must be new. A successful restore starts a new physical
history. Start the primary against the restored directory with the same
origin, TLS and web settings, and point the local worker at that directory.
Keep the restored primary isolated from any previous live primary.
Asset **content** needs its own copy. Preserve the local `assets/` directory
for local-only uploads or keep the referenced object bucket available.
A physical log backup contains asset records and hashes. It does not include
the files, certificates supplied by the host or worker observations.

## Verification and scope

Run [the forked tests](../../../testing-vms-rust) with
`testing-vms-rust/run.sh`, then `testing-vms-rust/run.sh systemd` on a
machine with Lima. The workspace tests cover the engine, transports,
recovery, worker storage and protocol independently.

The [integration differences](../../../docs/future-work/primary-go-divergences.md)
include operation ID changes and retired endpoints. Host-supplied web
certificates are supported. Workload certificates, shared unlock schemes,
operation signatures, authenticated block signatures, final hash design,
historical pruning and checkpointing are outside this build.
