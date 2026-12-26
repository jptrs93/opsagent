# Primary runtime

`Runtime::start` starts one thread per application and one per group of tenants.
The caller supplies the log appender.
An application can serve connections for any tenant. All connections for
a given tenant reach the same engine thread. The assignments last for the life of the runtime.

```text
Shared Tokio runtime and blocking threads
      ▲ job      │ completion
      │          ▼
Application threads          Engine threads                  Log appender
  connections, exchanges      tenant sessions
  request IDs     ──input──▶  pending requests
  inbox           ◀─output──  subscriptions
                              committer and engines ──block──▶ sync
                                                   ◀─durable─
```

The [network edge](../edge) takes a cloneable `Runtime::gateway()`.
A Tokio task registers with `Gateway::connect`, reserves credit before
reading each frame and submits complete inner bytes. The worker owns
the [tunnel](src/tunnel.rs) and the exchange table. It sends encoded
commands back through the bounded return queue. Dropping the connection
handle sends a disconnect. The same gateway works in memory. Tests can
also submit typed exchanges through `Application`.

Each application and engine thread has one shared inbox for its producers.
Neither inbox has a capacity. Per-tunnel credit limits inbound messages
from that tunnel. The [admission limits](../../../docs/engineering/primary-networking.md#admission-limits)
bound the client tunnels of a tenant, with and without a session, the
openings that wait for an engine and the rate of each tenant and
principal. Blocking work has separate bounded admission. See the
[networking design](../../../docs/engineering/primary-networking.md).

## Starting and driving the threads

Start the primary inside a running multithreaded Tokio runtime or enter
its handle before calling `start_with_services`. The primary borrows that
runtime and leaves it running on shutdown. The host keeps it alive while
the primary runs. Synchronous callers outside Tokio get one owned runtime
with two async workers. Use `Runtime::io_handle()` to spawn the listener
on the same runtime. Shutdown stops the owned runtime in the background.

Open a log and start its appender once. Supply a newly created or reopened
`Engine` for each tenant. `TenantConfig::primary` names the node bound to
the leader principal and the leadership epoch. A founded engine refuses
any other pair. Recovery, primary startup and submission all run on
the owning engine thread. The host factory constructs a host for each engine
thread. Hosts provide the clock, credential checks, log signature verification,
signing and secret unsealing.

```rust
use blocklog::Appender;
use runtime::{Credential, Exchange, ExchangeId, Host, Runtime, TenantConfig};

fn example<H: Host + Send + 'static>(
    appender: Appender,
    tenant: TenantConfig,
    host: impl FnMut() -> H,
    credential: Credential,
) -> engine::Result<()> {
    let id = tenant.id;
    let mut runtime = Runtime::start(
        appender, 4.try_into().unwrap(), vec![vec![tenant]],
        64.try_into().unwrap(), host,
    )?;
    let app = runtime.application(0);
    let tunnel = app.connect(id)?;
    app.open(tunnel, ExchangeId(41), Exchange::ResumeSession(credential))?;
    app.open(tunnel, ExchangeId(43), Exchange::Head)?;
    // Read the replies before initiating shutdown.
    for _ in 0..2 { let _ = app.outputs.recv().unwrap(); }
    runtime.shutdown()
}
```

## Write and shutdown contract

1. One write is atomic across all its mutations. Recovery includes the
   entire operation or none of it, even after a hard crash.
2. During normal operation the engine processes submitted writes in order,
   including writes queued before a peer disconnect. On shutdown it may
   abandon queued requests without processing them.
3. A successful receipt follows durable log append and publication of the
   complete batch. Losing the connection cannot undo a durable write.
4. During normal operation a live caller receives a receipt or refusal.
   During shutdown or a crash either reply can be lost. A missing response
   leaves the outcome unknown. Check committed state before retrying.

Shutdown stops application work without waiting for exchanges or service
calls. Only the engine finishes outstanding log appends and syncs the
materialised state to reduce startup work. Recovery still has to tolerate
an incomplete log tail and replay complete blocks after the last durable
MatDB root. Use explicit shutdown to observe errors and drop any other
appender handles before joining the log thread.

## Disaster recovery

The runtime starts one [backup service](../../../docs/engineering/primary-log-backup.md)
per log on shared Tokio. A dedicated unmanaged primary follows committed
backup settings. Supply `Services::backup` for shared or managed logs, or
to override the tenant setting. Use `Some(backup::Config::Enabled(target))`
with an `Arc<assets::ArchiveBucket>` or `Arc<backup::Directory>`, or
`Some(backup::Config::Disabled)` to disable backup explicitly.

Each sync notifies the owner. `Services::backup_policy` defaults to two
immediate uploads and one new credit every five seconds. Inspect
`Runtime::backup.status()` for the durable and uploaded positions or
subscribe through `Runtime::backup.updates`. Compaction runs independently
of uploads. For offline recovery from one copied physical history see
the [restore command](../node/src/restore.rs).

## Exchanges and engine requests

The initiating peer chooses an `ExchangeId` unique among live exchanges
on that connection. It can reuse the ID once the exchange ends. Reusing
a live ID closes the tunnel because a reply would be ambiguous.

The [application thread](src/application.rs) checks which exchanges can
coexist before dispatch. It refuses another login while one is pending.
It also refuses another subscription while one is opening, active or stopping.
In both cases the first exchange continues. The engine owns the
authenticated identity and checks whether the session permits each request.

The [tunnel](src/tunnel.rs) reads the header of an incoming frame and
asks the exchange graph before it reads the message. A message that the
peer may not send in the state of its exchange closes the tunnel
unread, as a malformed frame does. The tunnel validates an accepted
message and reads it through a [view](../protocol/README.md) of its
frame, on client and member tunnels alike. A handler reads the fields
it needs into a type of its own and holds a list it copies to 4,096
items. The entities of a write are validated in the same pass. Each
keeps the bytes of the frame, so the frame lives until the engine has
run the write. A malformed message closes the tunnel. A write of more
than 4,096 mutations or with a malformed entity is answered as
malformed, and the tunnel stays open. The opening holds its message
length among the [queued openings](../../../docs/engineering/primary-networking.md#admission-limits).

The answer of a worker to a log, metrics or output query is validated
and sent on as the bytes it arrived in. The [observability service](src/observability.rs)
joins the encoded lists of the metrics answers of several nodes.

The registration and redemption of signed links reach the engine as an
`Operation`, as a write does. The engine checks the operation that each
names. A control decision and the root writes of recovery copies are
read into owned messages, each held to the item limit of its operation.
A list over that limit in a message that continues an open exchange,
such as the commit of a cluster CA rotation, closes the tunnel.

The [exchange table](src/exchange.rs) maps client-visible results to the
peer's exchange. The application allocates a fresh `RequestId` per call
across all its connections. It translates `Output<RequestId>` back to
`Output<ExchangeId>` and consumes private acknowledgements locally.

The application resolves the tenant once on connect. The engine receives
a tenant, a connection ID and an `Incoming` message. Clients use
`Register` and `Disconnect`. Members use `NodeConnected` and
`NodeDisconnected`. Both send calls through `Request`.
The return route uses only the connection ID, which includes the application
index. Replies, commit notifications and stream ends carry the request ID.
A close instruction applies to the whole connection.

A peer disconnect releases the binding, exchanges and subscriptions.
The engine orders the offline observation after earlier requests.
The runtime removes a disconnected member from drain waits immediately.
Late replies are discarded. An engine close can cross a peer disconnect.

The enums in [protocol.rs](src/protocol.rs) carry the typed payloads.
Each `ProposedWrite` names its operation in `header.operation_id`.
The [tunnel](src/tunnel/requests.rs) checks that ID before translating
the proposal, including unsigned writes. The engine checks proposals
it receives directly. [Signed link exchanges](../../../datamodel/protocols/client/links.dm)
can carry a different operation. For example, `CreateSignedLink` accepts
a `CreateInvite` or `CreateRecovery` proposal for the corresponding parent.
The log records the proposed operation ID.

`RegisterLinkKey` requires a user session belonging to the signer. Each
copy registers its own public key under the invitation or recovery record
before the issuer shares the URL. `CheckSignedLink` checks a signature
over the redemption operation and registered key ID. An agent instead
signs `AgentAccessIntent`, which names both the parent and the key ID.
The leader checks the registered key and applies the parent's use limit
across all copies.

The [model](../../../datamodel/wire/operation_ids.dm)
assigns the upper 16 bits to Client (1), Cluster (2), System (3),
Internal (4) and Control (5). The lower 16 bits select the operation.
A control decision states its Control ID in its changes, never in a
write header. Rust assigns private IDs. An external handler can issue private requests, each with
its own operation ID and request number. Message tags are local to one
external operation.

See the [generated IDs](../datamodel/src/operation_id.rs) for client
and cluster operations. Check private calls in [the runtime](src/protocol.rs)
and system writes in [the engine](../engine/src/).

The [external decoder](src/tunnel/requests.rs) maps public operations to
typed requests. Never expose the internal token query or forward its response to
a client. The configured token is for an application performing repository
validation. The engine checks deployment creation access in a live space
and resolves the configured secret version. Only then does the host unseal
it. A permitted query returns `None` when no token is configured. This
operation makes no network request.

## Application services

`Runtime::start` shares one [Services](../application/src/lib.rs) instance
across application threads. Its default catalog starts empty. Use
`Runtime::start_with_services` to supply a populated catalog or an in-memory
provider. See the [application guide](../application/README.md) for the
execution model and an example.

A GitHub exchange first requests permission, then submits a lookup.
The application accepts other messages while the lookup runs. Its
completion arrives on the same inbox with a new request number. The
[service steps](src/services.rs) consume the private replies. The
[typed openings](src/exchange.rs) and [continuations](src/exchange.rs)
also cover account management, passkeys, root access, control decisions,
recovery copies, user links, delegated agents, assets and secrets. The
peer never chooses a worker request number or sends a private operation.

For `KeyLogin` the application keeps a random 32-byte challenge for
one exchange, for up to five minutes. It verifies the Ed25519 or P-256
signature over the cluster, challenge, username and public key. The
engine looks up the active permanent key, rechecks the account and key
at commit, and records a read session. Only after publication does the
application return a bearer. A separate `EnableWrites` proposal delegates
signing authority. Passkeys use their own WebAuthn login exchange.

`RootAdmins`, `RootRecovery` and `RecoveryCopies` each use a challenge
and a signing domain of their own. One root signer answers, and the
engine checks the answer against the root signers of the control state.
The root signs administrator admission and recovery on the client. These
writes return no session. The new credential signs in independently.

[`SubmitControl`](src/root.rs) relays a [control decision](../../../spec/index.html#control-authorisation)
with no session. Delivery confers no authority: the engine checks the
signatures against the control state. A decision, the commit of a
cluster CA rotation, `RewrapRecovery` and `RetireRecoveryCopies` each
start at a committed boundary and close their block. Each of these
openings, each of the preceding paragraph and `RestoreCustody` is a
credential attempt of its [address block](../../../docs/engineering/primary-networking.md#admission-limits).
`RootRecovery` returns the control sequence, from genesis or from the
[control checkpoint](../../../spec/index.html#control-checkpoints) that
the signer pins, with the recovery coverage and the pending work of the
key reconciler. `ControlStatus` returns the control state with the same
summary to a session with cluster view. `RestoreCustody` checks one root
signer, parks the join requests of the principal it names and relays the
transfers of the root. The leader takes a transfer with no sender only as
the answer of the root to such a request. The custodian that asked checks
the material against the established key that its own node holds.

Every [secret release](src/secrets.rs) requires a requester signature
in both trust modes. The leader checks the key against the authenticated
caller, the pinned version against permissions or the instance
assignments of a node, and the request expiry against its clock. It
repeats those checks after a remote exchange and checks the contribution
of the custodian under the key of the principal that it names as its
author. A [remote custodian](../worker/README.md#secret-releases)
also checks the requester against its own history.

For a [cross-space move](../engine/README.md#cross-space-moves) the engine
checks the current version and administrator access. Asset moves preserve
the content ID without storage I/O. To move a secret the [client](../client/src/secrets.rs)
reveals the source version and encrypts it under the destination scope key.
The secret guard seals the new wrap against the assigned ID.

## Enrollment and cluster certificates

The [enrollment module](src/enrollment.rs) uses the host clock in Unix
milliseconds and the unlocked tenant vault. On first startup, call
`enrollment::bootstrap` in block 1 after the founding decision. Pass the
control state that the decision founds and the TLS key fingerprint of
the leader's node: the engine publishes neither before the block
commits. Commit through the normal committer before calling
`enrollment::load`. On restart, catch up from the log and load the existing
identity. If the server certificate needs replacing, the host can call
`enrollment::renew_primary` offline, commit and load again, including after
expiry. Loading never generates keys.

1. An authorised user registers a fresh copy public key. The worker gets
   its [trust pin](../../../spec/index.html#trust-anchor), the cluster ID
   or a control checkpoint, independently of the invitation.
2. On an anonymous connection, prove possession of the copy key with
   `CheckSignedLink`. Send `EnrollmentRequest` with the protocol version,
   signed CSR and node create signed by the registered copy key. The owner
   checks that the key, common name and node identifier agree. The engine
   admits the write and accounts for invite use. When the adapter provides
   a peer IP via `connect_from`, the primary records that IP in the same
   block under `System.ObserveNode@3`. Only the new node appears
   in the committed receipt.
3. Poll `EnrollmentStatus` with a CSR signed by the same key. The reply is
   unknown, pending, rejected or accepted. Approval is a node update. After
   a lost reply or certificate expiry, poll again without using the invite.
   Acceptance returns the certificates with the control sequence, from
   genesis or from the [control checkpoint](../../../spec/index.html#control-checkpoints)
   that the request pins. The worker verifies the sequence from its trust
   pin and checks the issuing CA against the cluster identity of the
   resulting state before using mutual TLS.
4. For `RenewCertificate`, the trusted transport calls `Application::connect_node`
   with the peer leaf from a mutual TLS handshake that proved possession of
   the key. Never accept this metadata from request fields. The in-memory
   adapter keeps this renewal entry point separate from member registration.

The application owner verifies the key, checks committed membership,
signs a fresh client certificate and rechecks membership and the cluster
CA fingerprint of the control state before release. Eviction or CA
replacement during signing prevents collection. The private signer reply
stays inside the application. See the [lifecycle tests](tests/runtime/enrollment.rs).

[Cluster CA rotation](src/root/ca.rs) follows the [protocol rule](../../../spec/index.html#cluster-ca-rotation).
The leader keeps one candidate for each tenant and offers it again to
each root signer that asks under the same control head, so the signers
of one decision sign the same fingerprint. The candidate goes when its
decision commits, when the control head moves, after 24 hours or at a
restart. Only a decision at the current head that sets the fingerprint
of the candidate activates its four sealed values.

## Member exchanges

`Application::connect_member(tenant, node)` is the trusted adapter for an
already authenticated node, including a local worker. The cluster listener
identifies the node by its verified client certificate. Use `Exchange::Node`
for member calls.
A connection cannot switch between browser and member operations.
Each opening spends from the [rates of its node](../../../docs/engineering/primary-networking.md#admission-limits),
and so do a later message that the engine writes from and each tunnel
that the node opens. See the [member limit tests](tests/runtime/member_limits.rs).
Pass the socket peer IP with `Gateway::connect_from` or
`Application::connect_from` and `Peer::Member(node)`. The engine records
the connection and its address. Only the latest connection can mark the
member disconnected. Eviction closes that connection.
[Node writes](src/node.rs) retain the cluster operation ID. The application
checks ACME certificate material inline before submission. The issuer encrypts the private key under system custody. The engine
authorizes the attempt and commits the sealed wrap and encrypted value
together with the issued attempt.
The node receives assigned IDs in mutation order after commit.

A browser opens `Exchange::Observe`. The engine authorizes the scope and
returns the target nodes. [Application threads](src/application/reverse.rs)
route requests through their inboxes. Read `Application::node_requests` on
the application's member side and use `Application::respond` with the
connection and server exchange ID. Each direction has an independent ID
space. No worker waits for a reply. Logs and metrics have a single result.
Preparation output forwards chunks until completion or failure. A stopped
run report retains its status even if fetching the last 20 log lines fails.

Disconnect, logout, local cancellation and a 30-second idle timeout cancel
outstanding node queries. Each output chunk refreshes that timeout. A
replacement member connection closes its predecessor. Late responses
cannot complete another browser exchange with the same ID.

The [key reconciler driver](src/secrets/reconcile.rs) runs on the engine
thread, one item a turn. It reads `Engine::key_work` at start and after
each block that changes a control decision, a node, a space, a key, a
pair or a recovery copy. The leader seals the missing [recovery copies](../../../spec/index.html#recovery-copies)
of the guard versions and of the keys that its own principal holds. For
a key that another principal holds it opens `Cluster.RewrapCustody` on
the member connection of the node bound to that principal, writes the
copy that the holder signs and answers with the receipt once the block
is published. A request with no copy after 30 seconds is made again.

A full return queue closes the connection of a member. The leader
therefore has at most eight [requests](src/secrets/requests.rs) open with
one member, a quarter of its queue, and sends the next when the member
answers one. The limit counts three kinds together: the copies that the
key reconciler asks for, the keys that the [custodian of the leader](src/secrets/local.rs)
lacks, and the keys that another custodian acquires through the leader.
That custodian asks again after two seconds when every holder has eight.

When a decision takes a scope from the leader's own entitlement, the
leader removes the keys of that scope from its local store and reports
its inventory. A principal acquires its own keys in its own loop. Work that needs an
operator stays in the summary of `ControlStatus` and `RootRecovery`.

`ChunksSync` goes directly to the engine. Upload work and completion use
the async [archive service](src/archive.rs) on shared Tokio. Configure
`Services::archives` per tenant. An enabled archive uses an explicit bucket
or the host store. A self-hosted cluster needs backup enabled to archive
through the host store. Without a target the runtime returns no
upload work and still reconciles inventory. See the [member tests](tests/runtime/members.rs).

## Execution and subscriptions

`EngineRuntime` can also be driven directly in deterministic tests. Call
`try_accept` to publish all waiting log completions, then drain `outbox`.
Call `receive` with a bounded batch of ordered inputs and drain any
immediate replies. Run one ready tenant with `run_ready` and drain its output. When idle, wait for input, a durable
completion or `next_wakeup` in Unix milliseconds. Both input producers
and the appender wake the owner after enqueueing.

The [appender](../../../docs/engineering/block-log-appender.md) sends one
ordered batch per participating committer per sync. The publication pass
can drain multiple batches. Each tenant has at most one outstanding block
until the engine runs it again, independently of the request budget.

`ResumeSession` binds the host-verified caller before the next request.
The engine returns the ID of the user or service account and the expiry
together with the session.
A reconnect repeats resumption using an existing credential. Logout
clears identity and subscription. Expiry closes the
connection even during a pending commit. When a commit affects session
validity the runtime rechecks authenticated connections before publication
to subscribers.

Queries and subscription changes read a committed head. Consecutive writes
share a batch. The committer retains all its replies until log sync and
MatDB publication succeed. A read behind a write sees the resulting head.
Other tenants can run during the wait.

Subscribe returns the head at registration and keeps the exchange open.
It follows all blocks or one entity series. After `Subscribed`, the peer
can call `app.send(tunnel, id, Continuation::Stop)` using the original
exchange ID. The application asks the engine to stop that registration
and continues forwarding commits until `End` (the model's `Stopped`).
The peer can then open another subscription. A stop outside Following
has no effect, including one that crosses an end sent during logout.

The [subscriptions module](src/subscriptions.rs) tracks independent
registrations by connection and opening request ID. Logout ends all of
them. The module uses the commit's change index to send one notification
per matching registration even when several entities in one series changed.

`Exchange::StateSnapshot` returns one scoped `Reply::State` without
reserving the subscription slot. `Exchange::SubscribeState` shares the
slot with `Subscribe`. It sends `Message::Sidecars` with node access,
then `Reply::Following` with the snapshot at that same head, then
`Message::Update` for visible changes until stop or logout. A block
that changes only node access sends a sidecar. Invisible blocks are skipped. Sessions of the same
user or service account and delegation class share an update by reference. A change
to grants can reveal or remove unchanged paths.

`Reply::Written` keeps its internal mutation headers. After publication
the runtime attaches a scoped core receipt for the touched entities at
the final block version. A revoked caller receives no projected data.
The [forests](../projection) are disposable. The runtime builds them
from committed records after log catch-up.

`Exchange::DeploymentHistory(id)` returns a retained timeline for one
visible deployment, including deleted deployments. Both configuration
and status entries carry write metadata. `Exchange::RecentlyDeleted`
accepts a `DeletedFilter` with an optional space, offset and limit. Each
page counts visible deletions at the committed head used for that read.

`Exchange::ResetNixStore(repo)` requires cluster update permission. It
trims the repository, accepts 1 through 512 bytes and returns a scoped
write receipt. Each request increments the repository's reset version.

### Node subscriptions

The [worker](../worker/README.md) opens one [Connect](../../../datamodel/protocols/cluster/connection.dm)
exchange over the member tunnel. It supplies the protocol version, the last
durably consumed block of each available history and the control
checkpoint it pinned, if any. `Welcome` returns the
committed status watermarks, API endpoint, mode and published head at
admission. The leader chooses the mode from the control state and the
committed node record. Cursors confer no access. A cursor that is not on
the leader's history is answered with `Connect.Rebase` and the control
sequence. The handoff block H can advance during replay.

| Mode | Replay | At handoff | Live |
| --- | --- | --- | --- |
| Projection | None | Snapshot at H | Projection delta every block |
| Redacted | Core batches through H | Projection snapshot at H | Projection delta with the same block's redacted core |
| Entities | Core batches through H | Full records in the worker's scope at H | Scoped upserts and removals with the same block's redacted core |
| Full | Canonical blocks through H | `CaughtUp(H)` | One `Full` block per publication |

The node of a standby receives Full. A worker can opt into Entities in
its hello, and the leader selects the records for that authenticated
node. A node whose principal holds a [custody entitlement](../../../spec/index.html#custody-entitlements)
receives Redacted, except the leader's own node. Every other node
receives Projection.

A Projection snapshot carries the [control sequence](src/decisions.rs),
from genesis or from the checkpoint of the hello, and a delta carries
the decision of its block. A checkpoint whose digest differs from the
one the leader rebuilds is answered from genesis. The other modes
find the decisions in their history. A node with no cursor replays it
from block 1, whatever the hello pins.

An entity entry carries the type, ID, version and full encoded logical
record. A missing payload withdraws that record from the worker's scope.
This includes losing relevance when another record changes. A fresh
snapshot replaces the scope after replay, including on reconnect.
An empty live delta still accompanies its core frame.

[The follower](src/replication.rs) persists blocks and acquires the
[control material](../../../spec/index.html#control-material) through
`Cluster.AcquirePrimaryMaterial`: the guard versions, the leader share
of each live pair and the keys of the leader scope.
For each subscription the caller opens a [standby transport](../worker/src/standby.rs)
and passes its client and the control position that the transport
verified to `Follower::connect`. The replicated control sequence must
continue that position before the follower synchronises material. Each
request names the control head, the principal and its standby
assignment. The leader answers a request under another head with
`Stale`, and the follower signs the next one under the head it has
reached.
`Runtime::apply_control` submits a signed decision to the tenant owner.
For a promotion withdraw external routing, drain outstanding
turns, then call `Runtime::retire` with the signed decision. The target
checks its exact head and local material in `Inventory::promote`, which
commits the block of the decision before returning an engine ready for
attachment. No host calls these three or the follower: a production
path for promotion is **planned**.
See [deployment responsibilities](../../../docs/future-work/primary-replication-and-acceptance-rule.md#rust-implementation).

Redacted and Entities subscribers receive the same core frames. Each
write that changes core state keeps its global write sequence and all
its mutations, including any reported mutations. Each [mutation](../../../datamodel/wire/core_stream.dm)
carries a header, optional `unredacted` bytes and an ordered `commitments`
list. A reported-only block has an empty event list.

Both histories use `Connect.Replay(ReplayBatch)`. The inclusive range
`first..=through` starts immediately after the previous cursor. In the
only current format, `Plain`, `data` is the canonical length-prefixed list
of full blocks or redacted frames selected by the welcome.
The [batch decoders](../datamodel/src/replay.rs)
check the range and record order before the consumer advances its cursor.
The reader copies full block payloads straight from the log.

For Redacted and Entities replay, the range counts blocks scanned.
The reader sends genesis, each block with core changes, the exact
predecessor of every change of leadership epoch and the final block of
the batch.
It skips the remaining reported-only blocks. Subscribers check the core
hash chain across gaps. Buffered one-block batches and live updates
retain every block. [Sparse proofs](../../../docs/future-work/event-log-storage.md#sparse-proofs)
would further reduce the number of historical seals sent.

The [subscription](src/node_subscription.rs) lives on the engine thread.
It schedules one read at a time over the whole remaining `(after, target]`
range up to a published block. A shared, concurrency-limited blocking pool
reads and redacts a prefix. Today it stops after 64 blocks or 1 MiB of
source payload, finishing the last record. This lets a future reader choose
a precompressed batch boundary. There is no compression on this wire path.

After a long replay the engine retargets the published head. For the last
64 blocks or fewer it retains newly published history by shared reference.
If this tail exceeds 4 MiB of source records it drops the tail and goes
back to the log. Once the queued history reaches the head, the engine
captures the projection or entity snapshot and registers live delivery in one turn.
A completion or a credit return can finish the handoff on an idle tenant.
No historical projection or entity deltas are queued.

Each connection can have 16 subscription frames outstanding. The engine
pauses replay at 4 MiB of undrained delivery charges. It charges replay
by the size of the batch's data field and live publications by source
log record size. The application
also limits outstanding encoded live messages to a 4 MiB soft window to
account for projection size. Each window admits a final indivisible message
that can cross its threshold. One cutover snapshot occupies a frame slot
with its own 128 MiB server message limit. Every frame has this hard limit.
Credit returns when the last owner of the encoded buffer releases it.
A slow live subscriber exceeding its window reconnects. The engine ignores
late reads and credit for the previous connection.

When a control decision requires a different mode for a node the leader
closes its connection before delivering the block of the decision. The
replacement negotiates again. Eviction sends `Connect.Evicted`. `Connect.Resets` carries the full
set of repository reset times and versions on opening and on change.

Live Projection, Redacted and Entities subscribers participate in [drain waits](../../../docs/engineering/route-flips-and-instance-draining.md).
Disconnect or replacement ends participation. `NetworkStatus` reports
successful application or a reconciliation error independently of delivery
credit. The engine handles these reports even during log sync. They create
no event. A release runs at the next writable turn before ordinary requests.

The tunnel maps write errors to the classes exposed by the engine. `Busy`
has a class of its own, which says that nothing was applied. Access
and version errors lack per-mutation details. The engine reports a general
invalid, missing or referenced record without a law identity. The tunnel
returns a truncated violation list in those cases. An operation that
answers a refusal with a `Failure` names the broken law in `detail`. A
decision, a write of the root or a key request signed under a control
head that has moved is answered `Stale`, and the requester signs again
under the current head.

The [member listener](../edge/README.md#member-listener) performs the live
cluster handshake over HTTP/2. See [workload certificates](../../../docs/future-work/workload-certificates.md)
for the deferred workload CA design.

`Host::published` runs after each block of a tenant is durable and before its
replies leave. A host refreshes there what it derives from the committed
state, such as the member directory and the listeners of a self-hosted
primary. A host that returns true from `Host::managed` fixes the
[host sections](../engine/src/hosting.rs) of the cluster settings. The
runtime then refuses a settings update that changes one of them.

## Tests

From the Rust workspace run

```sh
cargo test -p runtime
cargo test -p runtime --test runtime million_connections -- --ignored
```

The threaded test uses four application threads, two engine threads, ten
tenants and a real appender. The separate capacity test registers a million
idle logical connections in one engine runtime, authenticates the last
one, queries its head and disconnects them all.
