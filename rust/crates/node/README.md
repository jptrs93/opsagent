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

`--no-local-worker` is read once, when the cluster is founded: it gives
the first node no containers capability. The
[capabilities of a node](../../../datamodel/entities/core/node.dm) are fixed
for its life, so later starts read them from the node.

## Startup and shutdown

The installer writes `run.json` in the node's data directory, normally
`/var/lib/opendeploy`. It records whether the node hosts the feed of the
cluster state or subscribes to it, with the paths and addresses the host
supplies. Cluster listener settings live in the log. The invite lives in a
separate private file until enrollment succeeds. Each node keeps its
seed in the private file `node.seed`, from which it derives its signing,
TLS and WireGuard keys. The installer of a primary takes the public keys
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
address. The agent uses its member certificate, the regular HTTP/2 client
and the same mTLS protocol as the agent of any other node.

The agent starts its sibling `opendeploy-reconciler` as a child in `host`
mode on every node, and a second child in `containers` mode on a node that
holds the containers capability.

If a part exits, the node stops and shuts down the engine and appender.
Systemd restarts `opendeploy-node.service`. Containerd runs independently
so running workloads can survive that restart.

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

Whether a node hosts the feed is fixed at installation, and its
capabilities are fixed in the cluster state. Moving the feed through a
cluster write, evicting the node that hosts it, and migrating a host from
the previous two services are outside this installer. Use a fresh host or
an offline restore. The foreground `init`, `run --observe-only` and `worker`
commands support development and the [self-hosted tests](../../../testing-vms-rust).
