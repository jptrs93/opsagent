# OpenDeploy node

`opendeploy-node` is the Rust executable for self-hosted machines. It includes
the installer and the offline restore command. The [primary installation guide](../primary)
covers building a Linux bundle, TLS, root keys and disaster recovery.

| Install command | Roles in the Rust process | Reconciler |
| --- | --- | --- |
| `opendeploy-node install primary` | Primary and worker | Go child |
| `opendeploy-node install primary --no-local-worker` | Primary | None |
| `opendeploy-node install worker --cluster-addr HOST:PORT --invite LINK` | Worker | Go child |

Run installation as root. The primary installer expects the extracted
bundle. A remote worker can start from the node executable downloaded
from the primary. The [worker guide](../worker) covers enrollment. For a
private web CA, configure trust for that first download and pass `--web-ca`
to the installer.

## Startup and shutdown

The installer writes `run.json` in the node's data directory, normally
`/var/lib/opendeploy`. It selects the roles and records the paths and
addresses the host supplies. Cluster listener settings live in the log.
The invite lives in a separate private file until enrollment succeeds.
The installer prints a newly created root key to its caller once.

Systemd starts `/usr/local/lib/opendeploy/current/opendeploy-node run` with
the installed data directory. A combined node starts both roles on one Tokio
runtime. Once the primary binds its listeners, the worker dials the actual
cluster port. A wildcard bind uses the corresponding loopback address.
The worker uses its member certificate, the regular HTTP/2 client and the
same mTLS protocol as any remote worker. It starts its sibling
`opendeploy-reconciler` as a child. The installer also uses the reconciler's
`provision` command to prepare the machine's container runtime.

If either role exits, the node stops both roles and shuts down the engine
and appender. Systemd restarts `opendeploy-node.service`. Containerd runs
independently so running workloads can survive that restart.

## Releases

A release contains `opendeploy-node-<version>-linux-<arch>` and
`opendeploy-reconciler-<version>-linux-<arch>`, each with a `.sha256` file.
Use `amd64` or `arm64`. A primary uses its local releases directory. A remote
worker uses the release URL saved during installation.

The [installer crate](../installer) stages both files in a new directory,
verifies both digests, then checks both `--version` results. A single rename
changes the `current` symlink. The running process resolves its child relative
to its own executable, so switching releases cannot mix binary versions.

A worker follows the desired version and hashes on its node projection.
On successful activation it exits, leaving restart to systemd. Upgrading
a combined node briefly disconnects clients. The browser's worker rollout
still excludes the primary. To upgrade a primary from the command line,
run the following command as root.

```sh
/usr/local/lib/opendeploy/current/opendeploy-node upgrade --version 0.1.1
```

This explicit command requests a service restart after activation. The
executable upgrade leaves the web distribution, runtime and earlier release
directories in place. Install the matching web distribution separately
when it changes.

## Secret custody at initialization

For a fresh self-hosted cluster, `init --custody standard` selects trusted
holders. Select `tdh2a` for threshold custody. The default is
`standard`. A restart or restore uses the original suite. Read the
[custody guide](../custody/README.md) for the limits of the unsigned
implementation and the root recovery records.

## Scope

Roles are static for now. Changing roles through a cluster write, evicting
just the worker role of a combined node, and migrating a host from the
previous two services are outside this installer. Use a fresh host or an
offline restore. The foreground `init`, `run --observe-only` and `worker`
commands support development and the [self-hosted tests](../../../testing-vms-rust).
