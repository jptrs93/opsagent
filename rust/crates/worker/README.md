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
as their key, with instance zero reserved for node status. On an ordinary
reconnect the leader's watermarks select pending versions. Acknowledged
versions remain in the file until a [rebuild](#superseded-history).
Worker MatDB compaction is deferred.

The snapshots, the core replay with its cursor and the custody records
are a copy of what the primary sent. A release reads them in its own form
alone. At start the worker decodes each of them. If one is in another
form, it drops the unreadable view and replay caches, retains the last
view position and reloads the caches in the next session. Until that session the node has no local snapshot to
act on: running containers stay, and nothing reconciles them. The control
decisions the node accepted, its key material, its sealed inputs, its
reports and the observation store are never dropped this way. An evicted node
loads nothing again, so the worker keeps a mark that it dropped the leaves
of itself. A node evicted with that mark removes containers as a node
with the containers capability does.

A worker and a primary on different cluster protocol versions do not
work together. The primary refuses the greeting, and the worker tries
again every two seconds until the versions match. Roll a change of the
protocol version out on the workers first.

The development SQLite files have no migration path. Startup refuses
a directory containing either old database to avoid silently losing
custody material, control pins or report history.

## Joining and reconnecting

The dashboard generates the installation command for a remote node.

```sh
opendeploy-node install worker --cluster-addr HOST:PORT --invite LINK --trusted-genesis HEX
```

Supply the signed link with `--invite` or `OPENDEPLOY_NODE_INVITE`.
`--trusted-genesis` takes the cluster ID, 64 hex digits. Obtain it
independently of the link. `--trusted-checkpoint SEQ:HEX` pins a
[control checkpoint](../../../spec/index.html#control-checkpoints) in its
place or beside it: the sequence number of a decision and the digest of
its checkpoint. The leader logs `control checkpoint SEQ:HEX` at its start
and after each decision. Enrolment needs one of the two pins. Add
`--verify-history` to follow and verify core history. It needs the
cluster ID and excludes a checkpoint, because that verification starts at
block 1. The foreground `worker` command takes the same trust arguments.
Both trust modes use signed invitations.

The issuer registers a fresh public key with each copy of the link.
The fragment is unpadded base64url of `cluster ID || invite ID || key ID ||
seed`. Each ID except the cluster ID is an unsigned
8-byte big-endian integer. The other fields are each 32 bytes. The worker
checks the cluster ID against the pinned one, or against the cluster ID
of the pinned checkpoint once it has verified that checkpoint. It proves
possession of the copy key and checks the returned registration before
signing its request. The fragment stays on the worker.

Installation creates independent signing, TLS, WireGuard and local
storage keys in `node.keys` under the data directory. A standalone
worker does this on first run. Reinstallation preserves these keys.
The first log line of the
worker is `Worker identity <fingerprint> signing key <hex>`. Compare the
fingerprint with the pending request before approving it. The hex form
is what `root propose entitlement --key` and `root propose standby
--add-key` take. Include the TLS key fingerprint from the node inspector
as `--fingerprint` when appointing a standby. The request carries a signature by the signing key over
the cluster ID, the invite ID and the three public keys.
It checks enrollment status over the public web tunnel and requests
enrollment if the primary has no record of that identity. The private
key stays on the worker. Approval lets it collect the assigned identity and current routes.

HTTPS uses the web trust roots plus an optional PEM file named by
`--web-ca`. For development, HTTP is allowed on localhost. The web host
can be a DNS name or an IP address covered by the server certificate.
On collection the worker verifies the
[control sequence](../../../spec/index.html#control-sequence) of the
answer from its pin: from genesis under the cluster ID, or from the
checkpoint under the pinned digest. It stores the verified control history and
authenticates the leader by its TLS public key in every subscription mode.

The installer keeps the invite only in `member/invite` until enrollment
succeeds. Subsequent restarts use the assigned node ID and local TLS key.

When the leader also hosts a worker, they share a process and data
directory. The worker connects with its own node ID over the same
listener as other nodes.

`--enroll-only` exits after obtaining credentials. `--observe-only` connects
and follows the projection without starting a child or applying machine
changes. These modes are useful when testing enrollment and the tunnel on
a development machine.

## Control refresh and reconnection

A worker tries its installed member address followed by its saved member
routes. It connects only to a known candidate. The authenticated greeting
can prove a standby’s promotion. It cannot establish trust in an unknown
serving key.

After connection failure the worker can fetch control evidence over the
public listener. It uses the first configured source below, followed by
any other saved public routes.

1. `--recovery-endpoint wss://cluster.example.com/tunnel` on the worker
   or installer command.
2. The public tunnel address saved at enrolment in `member/recovery-endpoint`.
3. The public origin in an older `member/authority` file.
4. The release server's origin with path `/tunnel`.

The public read sends the verified control position, or the installed
checkpoint if the worker is starting from that pin. It never sends an
invitation. The worker verifies each page before using its keys. A
standby uses the same connector and requires the pinned cluster ID.
Without a public route, an operator can [import a control export](../../../docs/engineering/primary-networking.md#participant-routes)
while the worker is stopped.

## Core history and custody

The worker derives the body commitment from `unredacted` and
`commitments` for each [core mutation](../../../datamodel/wire/core_stream.dm).
The cache cursor includes the block format. After the
[history rewrite](../history-rewrite/README.md) the worker fetches a
new prefix, even when the cluster ID and head sequence are unchanged.

At founding the leader supplies projections. When distributors are
[appointed and advertised](../node/README.md#serving-worker-projections),
each worker starts at a position derived from its signing key and rotates
through authorised endpoints on reconnect. The leader is a candidate only
when permitted by control. A delegated worker retains its leader session
and takes a fresh snapshot from the distributor. Both sessions end on a
control change. Every distributor receives the combined worker scopes
and verifies them from genesis, or uses its verified standby replica.

Admission gives a worker no custodial key. A control decision that gives
the worker's principal a
[custody entitlement](../../../spec/index.html#custody-entitlements)
requires Entities on a remote worker. A standalone custodian uses
Core without a worker projection. The local agent shares the leader's engine
and vault and uses Projection by default.

A standby receives Full and authenticates canonical blocks before
appending them. Its local engine supplies the agent's projection. The
agent checks the common history with its core cache and verifies the
standby appointment before using the projection. It combines its replica
inventory with the separate keys of any custody entitlement in one node
report. After a verified departure it discards replica material and keeps
the log for a possible reappointment.

Use `--verify-history` to request Entities. The process override
`OPENDEPLOY_ENTITY_REPLAY=1` also requests this mode.
This mode replaces the supplied projection with full records for the node,
its profile and the exact deployment versions assigned to it. The worker
replays redacted core and combines it with those records to build the
projection locally. It rejects a weaker subscription mode and skips
offline snapshots. Each full version must match
the body commitment derived from core history.

The primary also sends the full body of every version of the worker's own
node: all of them at the snapshot and each new one with its block. The
profile and the key inventory of a node share one commitment, so the
worker compares the profile of each version with the one before. It ends
the session when the profile changed in a write other than `EntityWrites`.
A report of the node changes the key inventory only. A custody write of
the leader updates no node but the leader's own.

In both trust modes, an enrolled worker signs node and instance reports,
instance-session creation and ACME writes with its local signing key.
A local worker shares the leader's in-memory signer. A worker with no
pinned cluster ID takes it from the control sequence it verified, before
submitting any writes.

**Trust and verification.** A worker enrolled with `--trusted-genesis`
stores the cluster ID in `member/genesis`. A worker enrolled with
`--trusted-checkpoint` stores the pin in `member/checkpoint` and can
only follow Projection. A checkpoint shortens the control sequence
during enrolment and the member greeting. The pin stays fixed. Enrol
again with the cluster ID before taking custody or following history.
See [signed node invitations](../../../docs/engineering/signed-core.md#node-invitations).

`--verify-history` requests Entities even when the cluster permits
Projection. It persists the pin in `member/authority` across restarts.
`OPENDEPLOY_TRUSTED_GENESIS` requests the same for this process.
Conflicting pins are refused.

The worker enforces `worker_minimum`, its own request and any custody
entitlement at handoff and after every control change. A stronger
requirement prevents offline use of the cached rendering, even after
restart. The local worker can rely on the leader's engine.

Core and Entities always use [authenticated replay](../../../docs/engineering/signed-core.md).
The [subscription](src/subscription.rs) rebuilds the
[core verifier](../engine/README.md#redacted-core-state) from the pinned
genesis and saved prefix. It checks each block under the write trust policy
then in force, using the public origin and WebAuthn relying party ID from
cluster settings at that point. A failed batch or live update ends the
session without advancing the durable cursor. Projection checks the
control sequence alone.

Both modes with replay commit core frames, their control decisions, the
node's own record, custody records and the cursor together in MatDB.
During catch-up, frames can skip reported-only blocks. The worker checks
the core hash chain across gaps and stores the seal at the end of each
batch. Live updates pair a frame with each block, including
reported-only blocks.

The [member connector](src/connector.rs) authenticates a known leader
or standby key and advances the stored control position through
`Connect` before checking leadership. A projection snapshot adds
decisions since the greeting. Each delta carries its block's decisions.
See [participant routes](../../../docs/engineering/primary-networking.md#participant-routes)
for public refresh and offline import. The worker checks that a sequence repeats the decisions
it stored, verifies each later one against the position before it and
retains accepted decisions across mode changes. Full validation of
redacted block history remains deferred. A redacted cursor names the
control head in effect at its block. Where the leader holds no such
position it answers `Subscribe.Rebase` with the control sequence. The
worker checks the signed handover against the retained prefix before
dropping its replay cache and reconnecting. Replay verifies the exact
parent seal and handover before any replacement snapshot goes live.
A standby with a conflicting durable log requires a verified rebuild.

### Superseded history

The worker records the block and control position of its live view.
On reconnect it checks the first subsequent handover, even if it learnt
several decisions while disconnected. A handover at or beyond the
recorded block preserves the view. A handover from an earlier block
[supersedes it](../../../spec/index.html#superseded-history). The worker
cannot resume that snapshot offline.

After accepting the replacement snapshot the worker restarts its
reconcilers and stops old placements. This can restart an unaffected
workload too. An old container, sealed input or asset can have exactly
the ID and version of a different assignment. The worker clears those
caches and the old reports, keeps its membership and control history,
and reconciles the replacement assignments. The reset leaves persistent
volumes in place. It cannot reverse a workload's external effects.

Fresh node and instance reports start at the version after the new
leader's watermark, or 1 when no watermark exists. An ordinary
disconnect keeps the pending reports.

### Changes of mode

A change of mode requires a new connection. A projection-only welcome
suspends custody service. In every mode the worker deletes the stored
material that the entitlement in its verified control state does not
cover, when the stream goes live and after each decision. It keeps the
rest. When replay resumes, the member catches up from its
durable cursor before serving.

The [custodian](src/custodian.rs) reconciles the entitlement of the
node's principal, the key epochs and the pairs against local holdings.
The principal is the one with the node's signing key in the verified
control state, and the node's own record names it. The custodian drops
obsolete material and starts `AcquireCustody` for missing keys or
shares. A request names the principal, the entitlement and the control
head. The leader can select a mint, a join or a retry delay. It answers
a request under an earlier control head with `Stale`, and the next pass
signs under the current one. The worker checks a mint offer against its
own control state: the leader, the leadership epoch and the leader's
signature. It seals the recovery copy to the custody recipient of that
state and states a time two seconds before its own clock, as every write
of the worker does. The worker saves encrypted material before
confirmation. It keeps the material of a key that still reads as pending,
because the block that establishes the key can arrive after a reconnect.
A refused confirmation ends the attempt for that key alone. The worker
logs the key and the reason and tries again with its next pass. It serves
`TransferCustody` for a principal whose entitlement covers the key and
reports only IDs. The local storage key protects the stored bytes.
A node whose principal has no entitlement deletes them. Reconnects reuse
surviving material. See the [custody guide](../custody/README.md) for
the two release paths.

On `RewrapCustody` the leader asks, over the member connection, for a
recovery copy of a held key for the current custody recipient. The
worker answers with a signed write of the copy. It declines with `Stale`
a recipient that is not the one of its own control state.

### Secret releases

For each secret version in a runtime input request the node generates a
fresh recipient key and signs a request naming that version, its observed
block and a short expiry. The leader checks the node's instance
assignments. Runtime inputs require the requesting node to hold the
applicable custody material or the leader to hold it under its own
entitlement. If neither can supply the required contribution the request
fails. Only session reveals can route through a separate remote
custodian.

Before using a share, the [custodian](src/custodian.rs) checks its own
entitlement or pair and matches the supplied ciphertext, key ID and wrap
against the exact version's commitments. It refuses a request ahead of its
local history, an expired request or one expiring more than a minute
ahead. A contribution names its author principal and carries that
principal's signature. The worker signs its own and checks each one it
opens against its control state. In both modes the worker checks the
requester's signature and current signing authority against its local
verified history. In `TrustedLeader` the worker still relies on the leader
for ordinary write admission.
The leader remains responsible for access permissions. The observed
block sets a lower bound on replay and cannot reveal a withheld revocation.

### Source inputs

Before a new start, including from cache, check the assigned input
against the pinned source policy and the latest observed availability.
A private fetch binds the credential request to the exact assignment.
Check the cluster, observed head and permitted origin before releasing
or using the credential. An old pin cannot restore withdrawn access.
Availability changes alone do not terminate a running process.
See [source approvals](../sources/README.md).

## Application and recovery

1. The worker opens `Subscribe` after the greeting and receives the committed status watermarks
   and the API origin for instance session sockets. This exchange remains
   open for Nix store resets and eviction.
   If eviction happened while the worker was offline, an HTTP 410 authenticated by the last verified leader on the member tunnel triggers the same teardown. The worker
   marks the installation as evicted, asks the reconciler to stop the
   workloads and removes its cached snapshot, inputs, member files and
   `node.keys`. A machine that enrols again generates new keys, because a
   cluster accepts the fingerprint of a TLS key once.
   A node that held the containers capability starts the containers half
   for this teardown when it is not running yet. The node then exits
   with status 3, which the service unit does not restart after, and the
   marker keeps the unit from starting at boot.
   A generic access denial leaves the local identity intact.
   The engine evicts no node whose principal has an appointment. A worker
   whose verified control state gives its principal an entitlement, a
   standby assignment or the leader assignment therefore deletes nothing
   and ends the session with an error. The operator
   [removes the data directory](../../../docs/engineering/secrets.md#narrowing-or-removing-an-entitlement)
   when the eviction is real.
2. Projection starts with `Subscribe.Snapshot`. Core and Entities consume
   `Subscribe.Replay` through the handoff block. Core receives `CaughtUp`
   and a core frame per live block. Entities rebuilds its indexes from
   stored history, loads `EntitySnapshot` and applies each `EntityUpdate`
   as one core frame with matching additions and removals. Empty updates
   advance the sequence without entering the machine reconciler.
3. The parent assembles a full machine snapshot from the current view,
   including pinned deployments. It saves that snapshot in MatDB before
   sending it to the containers child. Only a
   successful network application releases the corresponding drain waits.
4. Node and instance statuses are recorded locally before submission.
   After reconnecting, the worker skips versions the primary has already
   committed, even if the corresponding receipt was lost. A version that
   has not left for the primary gives way to a newer status, so one
   version of an instance waits at most. See [a busy primary](#a-busy-primary).
5. After about 15 seconds without a live initial snapshot, the worker can
   use its last local snapshot. This disables volume sweeping and ACME
   orders until a live snapshot arrives. The Go reconciler seals cached
   secret and plain value pins with the local storage key and controls their
   retention. The Rust process stores the sealed rows in MatDB. A cache
   miss needs a live primary.
6. The [worker logs crate](../worker-logs) handles live reverse queries,
   log and metric chunk sealing and archive sync. The worker polls for archive
   work every 30 seconds.

## What a node states

A status of the node or of an instance holds no text. A failure is a
value of the [status of the node](../../../datamodel/entities/reported/node_reported_status.dm),
and `Unknown` stands for every failure with no value of its own. The
error is in the log of the agent, which the release and the proxy part
write with `log::warn!` and the reconciler under its tags.

The reconciler states what its machine holds, and the primary refuses a
value outside the form of its [scalar](../../../datamodel/entities/core/scalars.dm).
So the worker brings each value into the form before it sends it
([`normal.rs`](src/normal.rs)), and an honest node is never refused for
what its machine states:

| Value | What the worker does with a value out of form |
| --- | --- |
| A software version: of the proxy, a runtime, the NVIDIA driver, the NVIDIA Container Toolkit | Drops every character outside the form and cuts the rest to 64. A version with nothing left is absent. |
| The model of a device | Drops every character that is not printable ASCII, trims the spaces at both ends and cuts it to 64. A device with no model left is left out. |
| The id of a device | Leaves the device out. An id is never altered. |
| The name of an image | States no name. A name is never altered. |
| A missing account | Leaves the name out. The first 256 names are stated, in ascending order, each once. |
| Host addresses | States the first 256, in the order of the engine, each once. |
| Devices of the node and of a run | States the first 64, each once. |

A value that names something, such as an id, a name of an image or an
account, is exact: the worker sends it as it is or leaves it out.

The primary refuses a status that states what it holds of the instance
or the node, with the rule `Unchanged`. Two bodies of the reconciler can
state the same status: after a restart of the reconciler or of the
worker, after an upgrade whose stored body is in the form of the release
before, and when a value is brought into its form.
[`flush`](src/status.rs) therefore reads each body as the status the
primary would hold and compares it with the version the primary holds:

- The newest status equals the one the primary holds: nothing is sent,
  and the stored version takes the newest body.
- The next version equals it and a later one does not: the later one
  takes the number of the next version.
- The store does not hold the version of the primary, or holds it in a
  form this release cannot read: the status is sent. If the primary
  answers `Unchanged`, the worker logs a warning, keeps the status under
  the version the primary holds and carries on. The session stays open,
  and the next status takes the next version.

After a reconnect the worker starts from the versions the primary states
in its welcome, so it never sends a version the primary holds. A write of
such a version would be answered as stale, and that answer ends the
session.

A status of the node that waits for the primary in the form of an earlier
release is dropped at the start of a session
([`drop_unreadable_statuses`](src/store.rs)). The reconciler states the
status again at its start.

## A busy primary

The primary answers `Busy` when the node is over one of its
[rates](../../../docs/engineering/primary-networking.md#admission-limits).
It has then applied nothing.

| Request | What the worker does |
| --- | --- |
| Instance statuses | Keeps the version, puts the instance in a queue and tries the queue again every two seconds. A later status of the instance takes the place of the version that waits, under the same number. An instance with a new status goes behind the ones that wait and sends nothing until its turn. |
| Status of the node, and report of the node | Keeps it and sends the current one at the next try. A status that is again the one the primary holds is not sent. |
| Network progress | Never refused for a rate. |
| Chunk inventory | Waits ten seconds and reports the same day again. |
| Upload work and reports of uploads | Ends the pass. The next pass, 30 seconds later, asks again. |
| Custody | Tries again at its next reconciliation. |
| Inputs, assets, credentials, instance sessions and ACME writes of the containers half | Returns the error to the child, which retries each on its own schedule. |
| `Subscribe` | Ends the session. The worker connects again after two seconds. |

A session does not end for `Busy` on a status or a report, so a node over
its rates stays connected and its statuses lag. The queue holds each
instance once. The stored versions of an instance stay consecutive,
because only the last one is replaced and only before it is sent.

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
and optional `data`. The first frame of each child is `keys`: the
WireGuard private key and the local storage key, which the child
holds in memory. It reads no key file. The next frame of the containers
half restores the sealed inputs. On a [rebase](#superseded-history)
the parent sends `rebase` to the containers child and waits for it
to exit before starting the replacement. Snapshots, control messages,
status and metric reports are one-way events. Requests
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
