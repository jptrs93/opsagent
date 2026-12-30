# Rust primary exchanges

Use the [protocol declarations](../../datamodel/protocols/) for the
operation catalogue and message graphs. Run `bunait operations datamodel`
for the current IDs. The [Rust protocol crate](../../rust/crates/protocol/README.md)
describes framing and the [runtime](../../rust/crates/runtime/README.md)
describes execution.

The [in-memory protocol](../../rust/crates/runtime/src/protocol.rs) uses typed
messages. Register, disconnect, close, stop and commit notifications have no
operation ID. The [application](../../rust/crates/runtime/src/application.rs)
accepts decoded external openings. The GitHub token query stays private to
the application and engine. The [external protocol](../../rust/crates/protocol)
and [Rust client](../../rust/crates/client) share generated messages and
transitions. The [runtime tunnel](../../rust/crates/runtime/src/tunnel.rs)
translates between external exchanges and the application inbox.

## Integration limits

- Native and browser clients can drive a binary WebSocket connection.
  The [HTTP/1.1 listener](../../rust/crates/edge) handles upgrades and
  separate transfers. The host supplies TLS, tenant routing and relying parties.
- The [cluster exchanges](../../rust/crates/runtime/src/enrollment.rs)
  use the immutable node identifier to find an enrollment across restarts.
  The [member listener](primary-networking.md#worker-listener) serves the
  primary certificate, requires mutual TLS under the tenant's cluster
  authority and passes the verified leaf to the renewal tunnel. It reloads
  the certificate when a renewal is published. A self-hosted primary
  renews at startup when fewer than 30 days remain and requests a
  supervisor restart two weeks before expiry.
- The [member adapter](../../rust/crates/runtime/README.md#member-exchanges)
  accepts an authenticated identity in memory or from the member listener
  over HTTP/2. The member verifies control through `Connect`. The primary
  selects the subscription mode in `Subscribe.Welcome`.
  The same exchange carries history and projection updates. The worker
  reports applied and persisted sequences separately with `NetworkStatus`.
  The [worker](../../rust/crates/worker) handles reverse requests for
  logs, metrics, preparation output and [custody contributions](secrets.md#trace-a-write-and-reveal).
  The archive uses the configured store.
  With self-hosted backup off and no separate archive bucket, logs and
  metrics stay on their originating nodes.
- Genesis provisions an independent workload CA.
  [Workload certificate issuance](../future-work/workload-certificates.md) is deferred.
- Deployment history returns the full retained timeline for one deployment.
  Deleted pages use the current committed head on each request. The primary
  sends repository generations in `Subscribe.Resets` on opening and on change.
  The Rust worker forwards the version and timestamp. The Go reconciler
  still orders reset requests by timestamp.

## Operation ID allocation

The [operation registry](../../datamodel/wire/operation_ids.dm) defines
the partitions and durable system operations. Rust [generates the IDs](../../rust/crates/datamodel/generate_operations.py)
from the registry, the external protocols and the [control module](../../datamodel/control/write.dm).
Private calls such as [engine queries](../../rust/crates/engine/src/query.rs)
have local assignments.

Each external invocation executes one operation graph. Its handler can
call private operations as needed. It cannot invoke another external
operation as a step. Message tags belong only to the enclosing operation.
For example, `Proof@3` in PasskeyLogin neither starts an operation nor
identifies a write. Several independent invocations may share a connection.

An external write keeps its operation ID when the engine accepts it.
[Client writes](../../datamodel/protocols/client/writes.dm) and
[node writes](../../datamodel/protocols/cluster/writes.dm) share a
[`ProposedWrite` payload](../../datamodel/protocols/common.dm). The
proposal header names the operation explicitly. Check it against the
action permitted by the exchange before accepting any write, signed or
unsigned. [Signed link exchanges](../../datamodel/protocols/client/links.dm)
carry proposals for the operations named in their declarations. Copy
the verified header into the event. Rust's `Request::Write` is an
in-process carrier.

The Control partition has one operation, `Control.EntityWrites`. A control
decision states it inside its signed changes, never in a write header. The
header of the write that stores the decision names
[`System.ApplyControl`](../../spec/index.html#applying-a-control-write).

Private call IDs stay inside the runtime. A read produces no event.
An accepted external write and its system consequences have distinct IDs.
For example, a successful `Client.AcceptInvite` creates the user. The leader
records `System.ConsumeUserInvite` as the next write in that block.

Reassigning persisted IDs requires rewriting the affected hash chain
and addressing any signatures.

Keep an explicit set of operations available to each client type and session
state. Partition membership alone never grants access. HTTP-only resources and
local function calls need no tunnel IDs.

## Exchange and request lifetimes

| Identifier | Scope and purpose |
| --- | --- |
| Operation ID | Stable name of an action. An accepted write records it in the log. |
| Message tag | One message kind in the graph of one operation. |
| `ConnectionId` | One live tunnel, identified by its application thread and local connection number. |
| `ExchangeId` | One invocation on that tunnel, chosen by the initiating peer and shared by both peers through the final message. |
| `RequestId` | One engine or service call, allocated by the application thread across its connections. |
| Request nonce | Eight random bytes in `ProposedWrite.header.nonce`. With author kind, author ID and author time they identify one proposal across exchanges, connections and signatures. |

After a lost write receipt, preserve the proposal, including its time
and nonce. A duplicate submission is refused. A refusal alone cannot
establish whether the earlier submission committed. This also applies to
[link registration](../../spec/index.html#link-key-registration). If
the copy ID is lost, register a fresh pair before sharing a new URL.

The [application thread](../../rust/crates/runtime/src/exchange.rs) owns the
mapping from engine requests to exchanges. Exchange and request IDs are
transient. Neither goes into the log. The Rust transport allocates odd IDs for client openings
and even IDs for server openings. Two connections can use the same
exchange ID. Reopening a live ID on the same connection closes that
connection because the two replies would be indistinguishable.

One opening may lead to several engine and service calls. The application
retains the exchange state across messages. Worker and network completions
enter the same inbox as engine results. Each private call gets a
fresh request ID. The engine sees the connection and the call.
It owns authentication, session
expiry and authorization. The application decides which exchanges may
coexist and can enforce future timeouts and budgets. Disconnect discards
the exchange state. A submitted write can still commit.

### Subscription example

1. The client opens Subscribe on exchange 41. The application reserves the
   connection's subscription slot immediately and sends engine request 7.
   A refusal releases the slot. Success returns the head and keeps it open.
2. The client tries SubscribeState on exchange 43. The application refuses 43
   locally. Commits on request 7 continue to reach exchange 41.
3. The client sends Stop on exchange 41. The application moves from
   Following to Stopping and sends private Unsubscribe request 8 targeting
   request 7. Updates already in flight still reach exchange 41.
4. The engine ends 7 and acknowledges 8. The application sends Stopped
   on 41 and releases the slot when it receives the end of 7. The
   acknowledgement of 8 stays private. The client can now subscribe again.

The [graph](../../datamodel/protocols/client/tunnel.dm) has one initiator.
After the opening, outgoing transitions determine which peers can send.
In Following, the client can send Stop while the server sends commits or
ends the stream. Logout ends the stream and clears the binding. A Stop
crossing Stopped has no further effect. The application enforces the limit
through Opening, Following and Stopping. The engine can track several
registrations for one connection and stop them individually.

Stop is a local message tag.

## Session resumption

`ResumeSession@2` retains the ID of the original Login operation. It checks
an existing credential and binds one unauthenticated connection. Authentication
returns the numeric session ID, kind, expiry and principal ID needed for
authored writes. A user or delegated agent acts for a user. An instance acts
for a service account. The engine checks that binding on subsequent writes.

The client retains this result for the tunnel lifetime. On reconnect it
presents the credential again. Logout clears the binding. Display names
and other mutable account details belong to the viewer or account query.

## Passkey login

[Client.PasskeyLogin and Client.KeyLogin](../../datamodel/protocols/client/authentication.dm)
each run as one invocation. The client sends Begin, the server issues a
Challenge, the client returns Proof and the server answers Authenticated.
The server may refuse at either turn. [Client.ResumeSession](../../datamodel/protocols/client/tunnel.dm)
binds a session using an existing credential.

A passkey login uses a fresh 32-byte challenge. A passkey [write endorsement](signed-core.md#what-the-worker-checks)
uses a separate challenge containing a 16-byte prefix from the leader
and a 32-byte proposal digest. Both ceremonies use the cluster's
committed `auth.public_origin` and its hostname as the relying party ID.

For a native key, the server sends the tenant and a fresh 32-byte
challenge valid for five minutes. The [login digest](../../rust/crates/datamodel/src/authority.rs)
binds both to the username and public key. Ed25519 signs the digest.
The P-256 API takes the preimage and computes the same SHA-256 digest
internally. `RootAdmins` uses a separate signing domain and authorises
only the listing of administrators. Login proofs stay out of history.

The application owns transient progress. The graph imposes no general
transaction boundary. A server can record an audit event for each attempt,
including invocations that never reach a terminal reply. The session
commit rule below is specific to successful login.

### Observable requirements

- An unauthenticated tunnel can begin login. A successful invocation
  authenticates that tunnel. Refusal leaves it unauthenticated.
- A proof is valid only for the pending, unexpired challenge of this
  invocation. A second proof, a message from the wrong role or any message
  after completion is outside the graph. No invalid step can authorize a
  session. Expiry while awaiting proof invalidates the challenge. A late
  proof can only lead to refusal.
- Only report success after the new session has committed. No transaction
  stays open while waiting for the client.
- Losing the connection or the server discards the unfinished conversation.
  Start a fresh invocation with a fresh challenge. A lost success reply
  does not undo a commit. A new login can create another session. Operations
  where duplication is unacceptable need a durable way to identify the
  effect or check its outcome before retrying.

### Application and engine responsibilities

1. The application thread owns the invocation state. It reserves one
   login slot on the tunnel for the whole exchange, shared by ResumeSession,
   PasskeyLogin and KeyLogin. A concurrent login on that tunnel is refused.
2. On Proof the application consumes the challenge once. For a passkey
   it looks up the credential ID and checks the WebAuthn assertion against
   the registered key. For a native key it verifies the signature before
   looking up the username and public key together.
3. A trusted internal completion request supplies the key ID, account
   revision and new bearer digest. The engine rechecks the revision,
   account status, key ownership and key status before issuing the
   reported `UserSession`. This covers account changes and revocations
   committed while the application was verifying the proof.
4. After publication the runtime binds the still-live tunnel. The
   application can now send Authenticated. A disconnect drops pending
   application context even when a submitted write must finish.

The [dispatcher](../../rust/crates/runtime/src/dispatch.rs) permits
unauthenticated discovery and credential proofs. The [application](../../rust/crates/runtime/src/services.rs)
owns the challenge and verifies login proofs inline. Fresh sign-in
returns `SignedIn` with session metadata and a resumption credential.
Resumption returns only the metadata.
