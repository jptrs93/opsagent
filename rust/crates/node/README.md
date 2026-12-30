# OpenDeploy node

`opendeploy-node` is the Rust executable for self-hosted machines. It includes
the installer, the [`root` commands](../../../docs/engineering/secrets.md#the-root)
of a trusted device and the offline restore command. The [primary installation guide](../primary)
covers building a Linux bundle, TLS, the root and disaster recovery.

## Linux host requirements

The packaged node targets modern `amd64` and `arm64` Linux servers with
systemd, **glibc 2.34 or newer** and `libgcc_s.so.1`. Ubuntu Server 24.04
is the reference distribution for the [VM tests](../../../testing-vms-rust).
Other distributions must provide the same runtime libraries. A musl-only
host cannot run this build.

The Rust node uses the host's glibc for name resolution and links OpenSSL
statically. A node release supplies OpenSSL updates. The Go reconciler
is fully static.

## Installation

| Install command | Feed of the cluster state | Containers capability |
| --- | --- | --- |
| `opendeploy-node install primary` | The node hosts it | Yes |
| `opendeploy-node install primary --no-local-worker` | The node hosts it | No |
| `opendeploy-node install worker --cluster-addr HOST:PORT --invite LINK --trusted-genesis HEX [--verify-history]` | The node subscribes to it | Yes |

Run installation as root. The primary installer expects the extracted
bundle. A remote worker can start from the node executable downloaded
from the primary. The [worker guide](../worker) covers enrollment.
`--trusted-checkpoint SEQ:HEX` pins a control checkpoint in place of the
cluster ID and excludes `--verify-history`. For a
private web CA, configure trust for that first download and pass `--web-ca`
to the installer.

The installer provisions systemd alone. The node installs the container
runtime itself, once the cluster state tells it that it holds the
containers capability. A bundle with a `runtime` directory, or
`OPENDEPLOY_RUNTIME_DIR` at installation, supplies the runtime archives
for a host that cannot download them.

With `--no-local-worker` the founding leader has a control principal
and no `Node` record. The default installation also enrols a worker
on the same machine.

### Standalone standby, custodian or distributor

1. Run `opendeploy-node root prepare-participant --data DIR` on the
   target machine. It generates the local keys once and prints the public
   signing key and TLS fingerprint. Keep the private keys on the target.
2. Verify both values on a trusted channel. Use them in
   `root propose standby --add-key KEY --fingerprint PIN`,
   `root propose distributor --add-key KEY --fingerprint PIN` or
   `root propose entitlement --key KEY --fingerprint PIN --all-spaces`
   with the usual signer and cluster arguments. Choose the required
   scopes for custody. To add a role to an existing principal use its ID.
3. After the decision commits, use the principal ID from `root status`.
   Run `opendeploy-node install worker --data DIR --principal ID --cluster-addr HOST:PORT --trusted-genesis HEX --release-url URL`
   on the target. Use the same directory as in step 1 and the cluster’s
   release directory URL. No invitation is needed. For a direct-only
   connection, export the control sequence with `root status --control-out control.txt`
   and pass `--control control.txt` during installation. Otherwise use
   the public origin or `--recovery-endpoint` for the initial control read.

A standby follows Full and keeps the complete log. Other distributors
follow Entities and verify the combined worker scopes. A standalone
custodian with neither appointment follows Core. Running workloads
requires separate worker enrolment.

### Serving worker projections

Use the participant directory and signed control export from the steps
above. Advertise the address workers can reach before starting the
distributor. Configure the local bind address separately.

```sh
opendeploy-node root advertise --data DIR --trusted-genesis HEX \
  --control control.txt --cluster-addr LEADER:PORT --member HOST:9444
opendeploy-node worker --data-dir DIR --principal ID --trusted-genesis HEX \
  --control control.txt --cluster-addr LEADER:PORT --distributor-listen 0.0.0.0:9444
```

The installer also accepts `--distributor-listen`. It persists in the
participant directory. The listener starts only after verified replay
and a current appointment. Each distributor can read the combined
worker scopes, including node profiles and deployment configuration.

Direct leader projections are enabled at founding. After checking that
distributors are reachable, use `root propose trust --leader-projections false`
with the usual signing arguments to require independent suppliers. With
no reachable supplier, projection workers wait. Re-enable with `true`.
Use `root propose distributor --remove ID` to end an appointment.

## Startup and shutdown

The installer writes `run.json` in the node's data directory, normally
`/var/lib/opendeploy`. It records installation settings including the release
source, upstream address or local paths. The [supervisor](src/supervisor.rs)
uses recovered control history, the machine identity, local admission and
the retirement fence to determine whether to host the cluster.
Cluster listener settings live in the log. The invite lives in a
separate private file until enrollment succeeds. Each node keeps its
independent signing, TLS, WireGuard and local storage keys in the
private file `node.keys`. The installer of a primary takes the public keys
of the root from `--root-bundle FILE`, which `opendeploy-node root create`
writes. Each other signer of a root with several signers adds its
signature with `root sign-bundle`, and the installer refuses a file that
lacks one. Without `--root-bundle` the installer generates a root phrase
and prints it once, before the first block. See [creating a root](../../../docs/engineering/secrets.md#creating-a-root).

Systemd starts `/usr/local/lib/opendeploy/current/opendeploy-node run` with
the installed data directory. One unit serves every node. Every node runs
the [agent](../worker), which follows what the cluster states of the node.
A node that hosts the feed also runs the engine and the public listener on
the same Tokio runtime. Once it binds its listeners, its agent dials the
actual cluster port. A wildcard bind uses the corresponding loopback
address. The agent uses the same pinned member TLS connection as any
other node.

The agent starts its sibling `opendeploy-reconciler` as a child in `host`
mode on every node, and a second child in `containers` mode on a node that
holds the containers capability.

If a part exits, the node stops and shuts down the engine and appender.
Systemd restarts `opendeploy-node.service`. Containerd runs independently
so running workloads can survive that restart.

## Lost leader recovery

Isolate the former writer and [verify the backup history](../../../docs/future-work/leader-identity-and-root-recovery.md#choosing-the-history-to-extend).
Use `root replace-leader-identity` offline with the accepted head and
root approval. [Unlock earlier keys](../../../docs/future-work/leader-identity-and-root-recovery.md#unlock)
on the stopped leader with `root unlock-leader`. A standby promotion
still requires the outgoing writer's retirement receipt.

## Planned handover

Appoint a standalone participant as above, or use an enrolled worker’s
signing key and TLS fingerprint. The standby needs the pinned cluster
ID and enough space for a complete log. A checkpoint alone is insufficient.
Wait for `Replica material ready` on the target. A standby opens neither
listener and runs no leader operators. It can also act as a custodian.
An enrolled worker continues to run its own workloads.

Schedule downtime. Withdraw routing, drain writes and stop
`opendeploy-node.service` on both machines. Keep other copies of the old
writer offline. Each command below uses `opendeploy-node handover` as
its prefix. For a nondefault directory add `--data DIR` before the action.
Move files between machines over a private channel. The tail contains
full cluster records.

1. Run `position` on each machine. If the target is behind, run
   `export --after TARGET_POSITION --out tail` on the old leader and
   transfer the file to the target. Stop if the target is ahead or the
   histories diverge.
2. On the target run `propose --out decision --control-out control`.
   Add `--tail tail` when catching up. Transfer both files to the
   trusted signing device.
3. Each required signer reviews and signs the same file using
   `opendeploy-node root sign decision --control control --url URL --trusted-genesis HEX --phrase-file FILE`.
   With the saved sequence this runs offline. Confirm the intended
   successor and boundary. Return the signed decision to both machines.
4. On the target run `check --decision decision --out ready`. A machine
   installed as a subscriber can supply `--host FILE` with local primary
   options in JSON, including `underlay_address` and absolute paths for
   local TLS, web content, release files and backups as appropriate.
   These settings are saved in `host.json`. Set up any required
   external services and ensure the committed addresses can bind here.
   If keys are missing, resume replication and prepare a new decision.
5. Give the target's readiness receipt to the old leader. Run
   `retire --decision decision --ready ready --cluster-addr NEW_HOST:PORT --out retired`
   there. **This durably fences the old epoch on this machine.** The
   address is the new leader's cluster listener. To recover a lost
   receipt, repeat the same command with a fresh output path.
6. Give the retirement receipt to the target and run
   `promote --decision decision --retired retired`. Start its service,
   verify both listeners, move routing and start the former leader.
   It now follows as a standby. Other subscribers need a reachable
   upstream, normally a stable cluster address.

A stale boundary or incomplete signatures prevent retirement. Promotion
rechecks the target and records the decision in the first block of the
new epoch. After retirement, finish that handover. Never delete a fence
to restart the old writer. A local fence cannot stop a separate copy of
the data directory. There is no automatic election or failover.

## Releases

A release contains `opendeploy-node-<version>-linux-<arch>` and
`opendeploy-reconciler-<version>-linux-<arch>`, each with a `.sha256` file.
Use `amd64` or `arm64`. The node holds the browser code, so a release
replaces the browser code with the node.

The [release workflow](../../../.github/workflows/build.yml) builds both
files for both architectures on a `v*` tag and publishes them on GitHub,
with the install archive `opendeploy-<version>-linux-<arch>.tar.gz`.

| Node | Reads a release from | A file that is not there |
| --- | --- | --- |
| The node that hosts the feed | Its releases directory | The published release. The file is kept in the directory once its hash is checked |
| Any other node | `/releases/` of the primary, the URL saved during installation | The published release |

The primary offers the published releases together with the releases its
directory holds. A binary the directory holds stands in place of the
published binary of the same version and architecture, since a node reads
the directory first. When the publisher cannot be reached, the primary
offers what the directory holds.

A node that holds neither the directory nor a way to the published
releases cannot be upgraded until one of them holds the files.

The [installer crate](../installer) stages both files in a new directory,
verifies both digests, then checks both `--version` results. A single rename
changes the `current` symlink. The running process resolves its child relative
to its own executable, so switching releases cannot mix binary versions.

Every node follows the release its entity states, with the version and
both hashes. On successful activation it exits, leaving restart to
systemd. Upgrading the node that hosts the feed briefly disconnects
clients, so the rollout in the browser takes that node last.

To install a release on the machine, run the following command as root.

```sh
/usr/local/lib/opendeploy/current/opendeploy-node upgrade --version 0.1.1
```

This explicit command requests a service restart after activation. The
upgrade leaves the runtime and the earlier release directories in place.

### An install made on the machine

`install` and `upgrade` write `external-install.json` in the data
directory, with the version and the time of the install, and print the
time. While the node runs that install it states the time as
`reported.release.external_time`. A release the cluster states carries the
time of its write, and the later time wins:

- A stated release with a later time is installed, and the record is
  removed.
- A stated release with an earlier or equal time is left. The node keeps
  the install and reports that version of its entity as reconciled. The
  rest of the node is reconciled as usual.
- A later statement of the release that already runs removes the record
  and installs nothing.

`--external-time MILLISECONDS` states another time than now. An install
with a time far in the future holds until an install with a corrected time
replaces it.

## Secret custody at initialization

For a fresh self-hosted cluster, `init --custody standard` selects trusted
holders. Select `tdh2a` for threshold custody. The default is
`standard`. A restart or restore uses the original suite. Read the
[custody guide](../custody/README.md) for the trust boundary of each
suite and the recovery copies.

## Scope

A handover preserves each node's installed release source and container
capability. The operator manages routing and any site-specific files.
The foreground `init`, `run --observe-only` and `worker`
commands support development and the [self-hosted tests](../../../testing-vms-rust).
