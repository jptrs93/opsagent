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

The snapshots, the core replay with its cursor and the custody records
are a copy of what the primary sent. A release reads them in its own form
alone. At start the worker decodes each of them. If one is in another
form, it drops all four series, logs that once and loads them again in
the next session. Until that session the node has no local snapshot to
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

Installation creates the machine seed in `node.seed` under the data
directory. A standalone worker does this on first run. The seed is the
one key file of the node: the worker derives its signing key, its TLS
key, its WireGuard key and the key of its local store from the seed in
memory. Reinstallation preserves the seed. The first log line of the
worker is `Worker identity <fingerprint> signing key <hex>`. Compare the
fingerprint with the pending request before approving it. The hex form
is what `root propose entitlement --key` and `root propose standby
--add-key` take. The request carries a signature by the signing key over
the cluster ID, the invite ID and the three public keys.
It checks enrollment status over the public web tunnel and requests
enrollment if the primary has no record of that identity. The private
key stays on the worker. Approval lets it collect its member certificate.

HTTPS uses the web trust roots plus an optional PEM file named by
`--web-ca`. For development, HTTP is allowed on localhost. The web host
can be a DNS name or an IP address covered by the server certificate.
On collection the worker verifies the
[control sequence](../../../spec/index.html#control-sequence) of the
answer from its pin: from genesis under the cluster ID, or from the
checkpoint under the pinned digest. It checks the internal CA against the
fingerprint in the control state that results and verifies the
certificate against its own TLS key. This applies in every subscription
mode. The worker saves the decisions with the certificate before marking
enrolment complete. A restart with a valid certificate needs no invite.

The installer keeps the invite only in `member/invite` until enrollment
succeeds. Subsequent restarts use the assigned node ID and certificate.

The agent of the node that hosts the cluster shares the process and the
data directory with the primary. It reads the host-provisioned member
identity and connects as the node of the leader over the same HTTP/2
listener as other nodes.

`--enroll-only` exits after obtaining credentials. `--observe-only` connects
and follows the projection without starting a child or applying machine
changes. These modes are useful when testing enrollment and the tunnel on
a development machine.

## Certificate recovery

After [cluster CA rotation](../../../spec/index.html#cluster-ca-rotation)
the old member TLS connection closes. A CA fingerprint in the verified
control state that differs from the installed CA, a rejected TLS
handshake or an expired certificate triggers a public `EnrollmentStatus`
request using the installed TLS key. Recovery uses no invitation. The
member must still be enrolled. Public TLS uses the normal web roots and
optional `--web-ca`. The internal CA must match the fingerprint in the
verified control state.

The worker uses the first available address in this order.

1. `--recovery-endpoint wss://cluster.example.com/tunnel` on the worker
   or installer command.
2. The public tunnel address saved at enrolment in `member/recovery-endpoint`.
3. The public origin in an older `member/authority` file.
4. The release server's origin with path `/tunnel`.

Use the override if the public host differs from the release server.
The public address contains no invitation fragment. The worker needs
its cluster ID: the pinned one, or the one of the control sequence it
stored. It states its checkpoint pin in the request. It rejects an answer
whose sequence omits or conflicts with the decisions it accepted, and a
CA that is not the one of the state that results, even when it missed
several rotations. The verified decisions and the certificate share a
MatDB transaction. Startup repairs the PEM copies from that record.

[Standby connections](src/standby.rs) use the same recovery path and
require the pinned cluster ID. The caller opens a new connection
for each Full subscription. The local worker on the leader obtains its
replacement directly from the host.

## Core history and custody

The worker derives the body commitment from `unredacted` and
`commitments` for each [core mutation](../../../datamodel/wire/core_stream.dm).
The cache cursor includes the block format. After the
[history rewrite](../history-rewrite/README.md) the worker fetches a
new prefix, even when the cluster ID and head sequence are unchanged.

By default the primary supplies a projection snapshot and deltas.
Admission gives a worker no custodial key. A control decision that gives
the worker's principal a
[custody entitlement](../../../spec/index.html#custody-entitlements)
selects Redacted for a remote worker, adding core history. The local
worker uses Projection by default, whatever its entitlement, because the
leader runs its own custodian. A node whose principal has a standby
assignment receives Full, which this subscription refuses: a standby
follows through its [standby connection](src/standby.rs).

Set `OPENDEPLOY_ENTITY_REPLAY=1` on the worker process to request Entities.
This mode replaces the supplied projection with full records for the node,
its profile and the exact deployment versions assigned to it. The worker
replays redacted core and combines it with those records to build the
projection locally. It rejects a different subscription mode and skips
offline snapshots originally built from a supplied projection. Unset the
variable or set it to `0` to use the default. Each full version must match
the body commitment derived from core history.

The primary also sends the full body of every version of the worker's own
node: all of them at the snapshot and each new one with its block. The
profile and the key inventory of a node share one commitment, so the
worker compares the profile of each version with the one before. It ends
the session when the profile changed in a write other than `EntityWrites`.
A report of the node changes the key inventory only. A custody write of
the leader updates no node but the leader's own.

In both trust modes, an enrolled worker signs node and instance reports,
instance-session creation and ACME writes with the signing key of its
seed.
A local worker shares the leader's in-memory signer. A worker with no
pinned cluster ID takes it from the control sequence it verified, before
submitting any writes.

**Authenticated replay** is an independent worker setting. With
`--trusted-genesis` alone, the worker stores the cluster ID in
`member/genesis` and verifies control decisions. `--trusted-checkpoint`
stores its pin in `member/checkpoint`. The worker never moves that pin,
and it refuses another one once it holds a pin or is enrolled. A
checkpoint shortens the control sequence of enrolment, certificate
recovery and a projection snapshot. Core replay starts at block 1
whatever the worker pinned. With `--verify-history` the
worker persists the replay pin in `member/authority`. Restarting or
reinstalling without the flag preserves an existing replay policy. The
existing `OPENDEPLOY_TRUSTED_GENESIS` override also enables replay for
the process. The worker rejects conflicting pins. See
[signed node invitations](../../../docs/engineering/signed-core.md#node-invitations).
The verifier obtains the public origin and
WebAuthn relying party ID from cluster settings as of each write.
Authenticated replay forces Entities mode and disables offline rendering from
the cached snapshot. In `VerifiedWrites` the worker always verifies
signed user invitation, recovery and node enrolment proofs. See
[signed core replay](../../../docs/engineering/signed-core.md).

The worker ends a session whose mode is below the verification minimum
of its control state ([trust modes](../../../spec/index.html#trust-modes)):
`worker_minimum`, or `custodian_minimum` where its principal holds an
entitlement and that level is higher. In `VerifiedWrites` the minimum of
a principal with an entitlement is always `AuthenticatedReplay`, the
level at which a custodian can check a [release](#secret-releases).
Entities with authenticated replay counts as `AuthenticatedReplay`. The
worker checks the minimum when its stream goes live and after each
decision it stores, before it acts on that position. The error names
`--verify-history`, or for a worker with a pinned checkpoint what to do
in its place. The local worker is exempt. The leader does not enforce the minimums
(**planned**).

In Redacted and Entities modes the [subscription](src/subscription.rs)
rebuilds the [core state verifier](../engine/README.md#redacted-core-state)
from the saved prefix on connection. It validates a replay batch before
saving it and checks each live frame before applying the paired update.
A failure ends the subscription without advancing the durable cursor for
that batch or update. Redacted still trusts the supplied projection.
Projection mode receives no core history and skips these checks.

Both modes with replay commit core frames, their control decisions, the
node's own record, custody records and the cursor together in MatDB.
During catch-up, frames can skip reported-only blocks. The worker checks
the core hash chain across gaps and stores the seal at the end of each
batch. Live updates pair a frame with each block, including
reported-only blocks.

A projection snapshot carries the control sequence from the worker's
anchor, and a delta carries the decision of its block. A worker with no
pin takes the cluster ID from the first sequence it receives over
enrolled mTLS. The worker checks that a sequence repeats the decisions
it stored, verifies each later one against the position before it and
retains accepted decisions across mode changes. Full validation of
redacted block history remains deferred. A redacted cursor names the
control head in effect at its block. Where the leader holds no such
position it answers `Connect.Rebase` with the control sequence. The
worker verifies it against the decisions it stored, drops its core
replay and connects again.

A change of mode requires a new connection. A projection-only welcome
suspends custody service. In every mode the worker deletes the stored
material that the entitlement in its verified control state does not
cover, when the stream goes live and after each decision. It keeps the
rest. Once the stream is Redacted again, the worker catches up from its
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
reports only IDs. The machine key of the seed protects the stored bytes.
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
history. In `VerifiedWrites` it requires authenticated replay. In
`TrustedLeader` it trusts the leader for that history.
The leader remains responsible for access permissions. The observed
block sets a lower bound on replay and cannot reveal a withheld revocation.

## Application and recovery

1. The worker opens `Connect` and receives the committed status watermarks
   and the API origin for instance session sockets. This exchange remains
   open for Nix store resets and eviction.
   If eviction happened while the worker was offline, an authenticated
   HTTP 410 on the member tunnel triggers the same teardown. The worker
   marks the installation as evicted, asks the reconciler to stop the
   workloads and removes its cached snapshot, inputs, member files and
   `node.seed`. A machine that enrols again makes a new seed, because a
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
   committed, even if the corresponding receipt was lost. A version that
   has not left for the primary gives way to a newer status, so one
   version of an instance waits at most. See [a busy primary](#a-busy-primary).
5. After about 15 seconds without a live initial snapshot, the worker can
   use its last local snapshot. This disables volume sweeping and ACME
   orders until a live snapshot arrives. The Go reconciler seals cached
   secret and plain value pins with the machine key of the seed and controls their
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
| `Connect` | Ends the session. The worker connects again after two seconds. |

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
WireGuard private key and the machine key of the seed, which the child
holds in memory. It reads no key file. The next frame of the containers
half restores the sealed inputs. Snapshots,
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
