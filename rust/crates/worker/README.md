# Worker

The [installer](../node/src/install.rs) activates a matching pair of
binaries. Systemd starts `opendeploy-node`. This process owns the node
identity, the Rust client connection, the durable projection and the report
streams. Its [Go children](../../reconciler/cmd/reconciler) run the machine
reconciler: one for the host, with the profile and the container runtime,
and one for networks, container management and ACME on a node that runs
containers. All run as part of the same systemd service. If a child exits
unexpectedly the parent exits too, so systemd can restart them together.

Build a matching Linux pair from the repository root with
[build-linux.sh](../../scripts/build-linux.sh). The script links OpenSSL
statically, checks the node's dependencies against the
[Linux host requirements](../node#linux-host-requirements) and verifies
that the Go reconciler is fully static. The
[VM build script](../../../testing-vms-rust/build-linux.sh) uses the same
packaging path. Ordinary native Cargo builds use the host's defaults.

```sh
OPD_SELF_VERSION=0.1.0 rust/scripts/build-linux.sh
```

## Local storage

The worker opens one [MatDB](../worker-store) file per node identity in
the data directory. The observation store receives a clone of that handle.
Core replay, custody, inputs, snapshots and reports have separate series
from the [observation store](../worker-logs). Each batch commits and syncs
before the worker acknowledges it. Reports use the instance ID and version
as their key, with instance zero reserved for node status. The primary's
watermarks select pending versions on reconnect. Acknowledged versions
remain in the file. Worker MatDB compaction is deferred.

The development SQLite files have no migration path. Startup refuses
a directory containing either old database to avoid silently losing
custody material, control pins or report history.

## Joining and reconnecting

Run `opendeploy-node install worker` on a remote node. Supply `--cluster-addr HOST:PORT` and the node invite
link through `OPENDEPLOY_NODE_INVITE`. The installer also accepts
`--invite`. Installation creates the TLS key in `member/key.pem`, the
signing seed in `member/signing.key` and `wireguard.key` under the data
directory. A standalone worker does this on first run. Reinstallation
preserves these keys. Compare the printed TLS fingerprint with the
pending request before approving it.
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

The agent of the node that hosts the cluster shares the process and the
data directory with the primary. It reads the host-provisioned member
identity and connects as node 1 over the same HTTP/2 listener as other
nodes.

`--enroll-only` exits after obtaining credentials. `--observe-only` connects
and follows the projection without starting a child or applying machine
changes. These modes are useful when testing enrollment and the tunnel on
a development machine.

## Core history and custody

In cluster protocol 29 the worker derives the body commitment from
`unredacted` and `commitments` for each [core mutation](../../../datamodel/wire/core_stream.dm).
Upgrade primaries and workers together. The [cache reader](../datamodel/src/records/cached.rs)
checks the stored digest when loading a protocol 28 frame. New frames
omit it.

By default the primary supplies a projection snapshot and deltas. A custody
assignment selects Redacted for a remote worker, adding core history.
The current self-hosted policy designates every admitted worker. The local
worker uses Projection by default because the primary hosts its own custodian.

Set `OPENDEPLOY_ENTITY_REPLAY=1` on the worker process to request Entities.
This mode replaces the supplied projection with full records for the node,
its profile and the exact deployment versions assigned to it. The worker
replays redacted core and combines it with those records to build the
projection locally. It rejects a different subscription mode and skips
offline snapshots originally built from a supplied projection. Unset the
variable or set it to `0` to use the default. Each full version must match
the body commitment derived from core history.

**Experimental authenticated replay** requires a signed history.
[Signed node invites](../../../docs/engineering/signed-core.md#node-invitations)
automatically enable it. The worker saves the genesis digest and web
origin in `member/authority`. Use a trusted link and installer. For
manual configuration set
`OPENDEPLOY_TRUSTED_GENESIS` to the independently obtained 64-hex-digit
genesis statement digest and `OPENDEPLOY_AUTH_ORIGIN` to the exact HTTPS
origin without a trailing slash. Its DNS host is the WebAuthn RP ID. The
local test fixture can use HTTP on `localhost`.
These settings force Entities mode and disable offline rendering from
the cached snapshot. Set `OPENDEPLOY_VERIFY_INVITES=1` to verify pending
user invitation signatures too. Node and recovery proofs are always mandatory in this
mode. An enrolled worker uses `member/signing.key` to sign node
reports, instance-session creation and ACME operations. A local worker
shares the primary node identity through an in-memory signer. Legacy accounts
and unpinned workers can still emit unsigned events. A pinned worker
will reject those histories. See
[signed core replay](../../../docs/engineering/signed-core.md).

In Redacted and Entities modes the [subscription](src/subscription.rs)
rebuilds the [core state verifier](../engine/README.md#redacted-core-state)
from the saved prefix on connection. It validates a replay batch before
saving it and checks each live frame before applying the paired update.
A failure ends the subscription without advancing the durable cursor for
that batch or update. Redacted still trusts the supplied projection.
Projection mode receives no core history and skips these checks.

Both modes with replay commit core frames, relevant membership and custody
records and the cursor together in MatDB. Every block has a frame,
including reported-only blocks. Projection-only snapshots carry control history and
deltas carry signed changes. Workers pin genesis at first contact over
enrolled mTLS, check successor signatures and retain accepted decisions
across mode changes. Full validation of redacted block history remains
deferred. A conflicting cursor stops the session pending a rebuild.

A change of mode requires a new connection. A projection-only welcome
suspends custody service and leaves stored material intact. On reassignment
the worker catches up from its durable cursor before serving again.

The [custodian](src/custodian.rs) reconciles assignments, epochs and
pairs against local holdings. It drops obsolete material and starts
`AcquireCustody` for missing keys or shares. The primary can select a
mint, a join or a retry delay. The worker saves encrypted material
before confirmation, serves `TransferCustody` for assigned peers and
reports only IDs. The local `member/custody.key`
protects the stored bytes. Reconnects reuse surviving material. See the
[custody guide](../custody/README.md) for the two release paths.

## Application and recovery

1. The worker opens `Connect` and receives the committed status watermarks
   and the API origin for instance session sockets. This exchange remains
   open for Nix store resets and eviction.
   If eviction happened while the worker was offline, an authenticated
   HTTP 410 on the member tunnel triggers the same teardown. The worker
   marks the installation as evicted, asks the reconciler to stop the
   workloads and removes its cached snapshot, inputs and member keys.
   A node that held the containers capability starts the containers half
   for this teardown when it is not running yet. The node then exits
   with status 3, which the service unit does not restart after, and the
   marker keeps the unit from starting at boot.
   A generic access denial leaves the local identity intact.
2. Redacted and Entities consume `Connect.Replay` up to a snapshot at the
   same block. Projection goes straight to `Connect.Snapshot`. Redacted
   pairs every live projection delta with a core frame. Entities rebuilds
   its in-memory indexes from stored core history on each connection, loads
   `Connect.EntitySnapshot` and applies each `Connect.EntityUpdate` as one
   core frame with matching additions and removals. Empty updates advance
   the sequence without entering the machine reconciler.
3. The parent assembles a full machine snapshot from the current view,
   including pinned deployments. It saves that snapshot in MatDB before
   sending it to the containers child. Only a
   successful network application releases the corresponding drain waits.
4. Node and instance statuses are recorded locally before submission.
   After reconnecting, the worker skips versions the primary has already
   committed, even if the corresponding receipt was lost.
5. After about 15 seconds without a live initial snapshot, the worker can
   use its last local snapshot. This disables volume sweeping and ACME
   orders until a live snapshot arrives. The Go reconciler seals cached
   secret and plain value pins with `member/inputs.key` and controls their
   retention. The Rust process stores the sealed rows in MatDB. A cache
   miss needs a live primary.
6. The [worker logs crate](../worker-logs) handles live reverse queries,
   log and metric chunk sealing and archive sync. The worker polls for archive
   work every 30 seconds.

## Process boundary

Each desired snapshot carries the latest `state.ingress` records for this
publisher, independent of the deployment versions pinned by its instances.
The Go reconciler updates routes and certificate inputs from that list
alongside the network service catalog. A stopped deployment can keep its
published hostname and certificate with no active backends. Removing the
last publication sends an empty list. Older assignments cannot restore it.
Ingress changes leave the workload version untouched. Offline snapshots
from before the split can start cached workloads, but publishing waits
until a fresh snapshot supplies the standalone records.

Host forwarding delivers every address on a TCP port to a single proxy
listener. The worker checks that each hostname on that port permits the
entire set of forwarded addresses. A mismatch rejects the desired snapshot
before it reaches the machine.

Stdin and stdout carry newline-delimited JSON objects. Each has a `kind`
and optional `data`. The first frame restores the sealed inputs. Snapshots,
control messages, status and metric reports are one-way events. Requests
from the child for runtime inputs, assets, GitHub credentials, instance
sessions and ACME writes carry a nonzero `id`. The parent replies with
that ID and either `data` or `error`. Requests can complete in any order.
Asset transfers stream into private temporary files. The child opens the
file and unlinks it before consuming the bytes.

## The parts of the agent

Every node runs the agent, whatever its capabilities. Each part is a task
that follows the latest state of the node's own entity: the node with its
version, the cluster prefix and the profile, resolved from the projection
to the content the node applies. The state is saved in MatDB. A node that
gets no live state within about 15 seconds of its start acts on the saved
one.

| Part | Runs on | What it does |
| --- | --- | --- |
| Release | Every node | Installs the release the node states and restarts the node. |
| Host | Every node | The `host` child: facts, the profile and what the capabilities run on. |
| Containers | A node with the containers capability | The `containers` child, started once the host reports the machine ready. |
| Reporter | Every node | States one status of a version of the node once every part has an outcome of it. |

The facts of the machine are reported apart from the status, when they
change. A part that fails ends the process, and systemd restarts the node.

The [release of a node](../../../datamodel/entities/core/node.dm) pins the
node binary and its reconciler. The node prepares it through the
[shared installer](../installer), using the version and both SHA-256 values
from its entity. It switches `current` and exits. Systemd restarts the
entire node, including a primary in the same process. A failure is
reported as a failure of the release. The node keeps
[an install made on the machine](../node#an-install-made-on-the-machine)
over a release stated at an earlier time.

The profile is a reference to a shared profile at a version, or a profile
held by the node itself. A change of a shared profile is one write that
also moves every node referencing it to the new version, so the version of
a node covers the profile it applies.

The containers capability may state a proxy release. With none, the node
runs the proxy of the release it runs. The node stores the proxy release's
reconciler binary in `proxy/<version>`. On first use it copies its own
reconciler there. For another release it downloads the binary, checks its
SHA-256 and moves the `proxy/current` link. It sends the path and digest
to the reconciler, which checks the bytes again before building the proxy
image. A failed download leaves the running proxy in place.

When the desired proxy version matches the latest node report in MatDB,
the worker includes the saved runner and preparer status in the desired
state. This lets a restarted reconciler reattach to the running proxy
after a change of the release alone.

The node retries a failed release or proxy after five minutes or on a
change to what it states, and the host child retries the container
runtime after a minute.

## Checks

Run these from the repository root. The Rust and Go tests both check
the same [projection fixture](../../reconciler/cmd/reconciler/testdata/desired.json).

```sh
(cd rust && cargo test -p worker -p client -p projection -p runtime --all-features)
(cd rust/reconciler && go test ./...)
```

Run [testing-vms-rust/remote.sh](../../../testing-vms-rust/remote.sh) for
the remote installation test. It starts a local primary and a temporary
Linux VM with Lima. The guest downloads both binaries over HTTPS using a
temporary web CA, enrolls over the public tunnel and runs a real container.
The test checks invite removal, upgrades the node service and verifies that the same workload
survives and its logs can still be read over the cluster tunnel. It then
evicts the stopped worker, checks teardown on reconnect and checks that
the service comes to rest. With an
existing Linux release stage, set `OPD_PREBUILT=true` to skip rebuilding
the guest binaries.
