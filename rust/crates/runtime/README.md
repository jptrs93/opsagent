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
Both inboxes remain unbounded. Per-tunnel credit limits inbound messages
from that tunnel. Blocking work has separate bounded admission. See the
[networking design](../../../docs/future-work/primary-networking.md).

## Starting and driving the threads

Start the primary inside a running multithreaded Tokio runtime or enter
its handle before calling `start_with_services`. The primary borrows that
runtime and leaves it running on shutdown. The host keeps it alive while
the primary runs. Synchronous callers outside Tokio get one owned runtime
with two async workers. Use `Runtime::io_handle()` to spawn the listener
on the same runtime. Shutdown stops the owned runtime in the background.

Open a log and start its appender once. Supply a newly created or reopened
`Engine` for each tenant. Recovery, primary startup and submission all run on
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

The runtime starts one [backup service](../../../docs/future-work/primary-log-backup.md)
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
`Request::operation_id()` returns the same ID that a write carries into
the event log. The [model](../../../datamodel/wire/operation_ids.dm)
assigns the upper 16 bits to Client (1), Cluster (2), System (3) and
Internal (32768). The lower 16 bits select the operation. Rust assigns
private IDs. An external handler can issue private requests, each with
its own operation ID and request number. Message tags are local to one
external operation.

| Operation ID | Meaning |
| --- | --- |
| `0x0001_0001` | Committed head query |
| `0x0001_0002` through `0x0001_0004` | ResumeSession, logout, subscribe |
| `0x0001_001e` | EntityWrites, one of the named writes accepted by the engine |
| `0x0001_0027` | ValidateRepository for Git or public images |
| `0x0001_0034` through `0x0001_0036` | ClusterCaFingerprint, EnrollmentRequest and EnrollmentStatus |
| `0x0002_0006` | RenewCertificate |
| `0x0002_000b` and `0x0002_000d` | FollowProjection and NetworkStatus |
| `0x0003_0003` | Primary-authored node observation |
| `0x0003_0009` and `0x0003_000a` | Cluster bootstrap and primary certificate renewal |
| `0x0003_000b` and `0x0003_000c` | Reconcile inventory and confirm archived chunks |
| `0x0003_000d` and `0x0003_000e` | Register and attach asset content |
| `0x8000_0001` | Application-only GitHub token usage check |
| `0x8000_0002` | Private unsubscribe targeting an engine registration |
| `0x8000_0003` through `0x8000_0006` | Password, passkey, login opening and own credential lookups |
| `0x8000_0007` through `0x8000_0009` | Saved deployment source, image and release checks |
| `0x8000_000a` through `0x8000_000c` | Asset upload, download and user link preparation |
| `0x8000_000d` through `0x8000_000f` | Root records, key rotation preparation and certificate input |
| `0x8000_0010` through `0x8000_0012` | Enrollment preparation, peer CA lookup and membership check before release |
| `0x8000_0013` and `0x8000_0014` | Prepare ACME validation and confirm verified archive objects |
| `0x8000_0015` and `0x8000_0016` | Prepare asset storage and register the worker result |
| `0x8000_0017` and `0x8000_0018` | NodeConnected and NodeDisconnected |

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
also cover account management, passkeys, root access, user links,
delegated agents, assets and secrets. The peer never chooses a worker
request number or sends a private operation.

For password login the application retains the password while the engine
resolves the user. Tokio runs the password check under the Argon2 limit. The application sends
the verified account revision and a new token digest to the engine. The
engine rechecks policy and that revision and commits a session. Only then
does the application return the credential to the caller.

An administrator submits a [cross-space move](../engine/README.md#cross-space-moves)
through `Exchange::Write`. The engine checks the current version, unchanged
content ID and administrator access. Asset moves need no storage I/O. Secret
moves use the host vault to reseal without sending a value to the client.

## Enrollment and cluster certificates

The [enrollment module](src/enrollment.rs) uses the host clock in Unix
milliseconds and the unlocked tenant vault. On first startup, call
`enrollment::bootstrap` with the configured primary node after
`Engine::start_primary`. Commit through the normal committer before calling
`enrollment::load`. On restart, catch up from the log and load the existing
identity. If the server certificate needs replacing, the host can call
`enrollment::renew_primary` offline, commit and load again, including after
expiry. Loading never generates keys.

1. A session allowed to create nodes obtains `ClusterCaFingerprint` for the
   invite. The secondary retains that pin and its own private key.
2. On an anonymous connection, send `EnrollmentRequest` with the node invite,
   protocol version, signed CSR and invite-authored node create. The owner
   checks that the key, common name and node identifier agree. The engine
   admits the write and accounts for invite use. When the adapter provides
   a peer IP via `connect_from`, the primary records that IP in the same
   block under `System.ObserveNode@3`. Only the new node appears
   in the committed receipt.
3. Poll `EnrollmentStatus` with a CSR signed by the same key. The reply is
   unknown, pending, rejected or accepted. Approval is a node update. After
   a lost reply or certificate expiry, poll again without using the invite.
4. For `RenewCertificate`, the trusted transport calls `Application::connect_node`
   with the peer leaf from a mutual TLS handshake that proved possession of
   the key. Never accept this metadata from request fields. The in-memory
   adapter keeps this renewal entry point separate from member registration.

The application owner verifies the key, checks committed membership,
signs a fresh client certificate and checks membership again before
release. Eviction during signing therefore prevents collection. The private
signer reply stays inside the application. See the [lifecycle tests](tests/runtime/enrollment.rs).

## Member exchanges

`Application::connect_member(tenant, node)` is the trusted adapter for an
already authenticated node, including a local worker. The cluster listener
identifies the node by its verified client certificate. Use `Exchange::Node`
for member calls.
A connection cannot switch between browser and member operations.
Pass the socket peer IP with `Gateway::connect_from` or
`Application::connect_from` and `Peer::Member(node)`. The engine records
the connection and its address. Only the latest connection can mark the
member disconnected. Eviction closes that connection.
[Node writes](src/node.rs) retain the cluster operation ID. The application
checks ACME certificate material inline before submission. The engine
authorizes the attempt, seals the secret and commits both mutations together.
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

`ChunksSync` goes directly to the engine. Upload work and completion use
the async [archive service](src/archive.rs) on shared Tokio. Configure
`Services::archives` per tenant. With persisted settings, backup and
archive must both be enabled. Without a target the runtime returns no
upload work and still reconciles inventory. See the [member tests](tests/runtime/members.rs).

## Execution and subscriptions

`EngineRuntime` can also be driven directly in deterministic tests. Call
`try_accept` to publish all waiting log completions, then drain `outbox`.
Call `receive` with a bounded batch of ordered inputs and drain any
immediate replies. Run one ready tenant with `run_ready` and drain its output. When idle, wait for input, a durable
completion or `next_wakeup` in Unix milliseconds. Both input producers
and the appender wake the owner after enqueueing.

The [appender](../../../docs/future-work/block-log-appender.md) sends one
ordered batch per participating committer per sync. The publication pass
can drain multiple batches. Each tenant has at most one outstanding block
until the engine runs it again, independently of the request budget.

`ResumeSession` binds the host-verified caller before the next request.
The engine returns the principal ID and expiry together with the session.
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
principal and delegation class share an update by reference. A change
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

A member opens `Exchange::FollowProjection` for a snapshot and subsequent
updates. A stream stop, disconnect or replacement ends its participation in
[drain waits](../../../docs/future-work/route-flips-and-instance-draining.md).
`Exchange::NetworkStatus` reports successful application or a reconciliation
error. The engine thread handles these reports while log sync is pending.
They create no log event. A release runs at the next writable turn, ahead
of ordinary requests.

The [worker](../worker/README.md) opens `Connect.Hello`. The runtime checks
the cluster protocol version and returns the status watermarks and the
configured API endpoint in `Connect.Welcome`. The same exchange delivers
the full reset set on opening and whenever a reset commits. The
`Connect.Resets` message carries the repository, time and version of
each request. Eviction sends `Connect.Evicted` before closing the tunnel.

The tunnel maps write errors to the classes exposed by the engine. Access
and version errors lack per-mutation details. The engine reports a general
invalid, missing or referenced record without a law identity. The tunnel
currently returns a truncated violation list in those cases.

The [member listener](../edge/README.md#member-listener) performs the live
cluster handshake over HTTP/2. Heartbeat scheduling and
backpressure remain separate work. See [workload certificates](../../../docs/future-work/workload-certificates.md)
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
