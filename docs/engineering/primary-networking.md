# Rust primary networking and connection ownership

## Execution model

Open the [interactive thread and queue diagram](rust-primary.html)
in a browser to trace a read, a write, native key login or an asset upload.

One shared multithreaded Tokio runtime runs [listener and handshake tasks](../../rust/crates/edge/README.md),
HTTP transfers, one task per live tunnel and asynchronous services. Each
application worker is an OS thread with private state and one inbox.
Engine threads and the single log appender stay synchronous.

```text
Tokio tunnel tasks ── messages ──┐               ┌─ queue A → task A
HTTP tasks ── claims, results ───┼→ owner inbox → worker ─── queue B → task B
Engine replies, service results ┘               └─ queue C → task C
                                                   │
                                     requests by tenant, service jobs
```

- Assign new tunnels round-robin across a fixed set of application workers,
  independently of tenant. Every tenant has one engine thread. A large
  single tenant can use all application workers.
- After the handshake, pass the tenant route, trusted peer identity and
  return sender to the owner. Register the connection before dispatching
  requests. A reconnect gets a fresh `ConnectionId { application, id }`.
- Producers send directly to the selected worker's MPSC inbox. The worker
  waits for the next event or deadline. It never scans connections.
  [Engine replies](../../rust/crates/runtime/src/router.rs) use the
  application index. Jobs carry a one-use completion handle.
- Each owner indexes its bounded return senders by connection. Only the
  matching task reads that queue. A million tunnels on 20 workers means
  20 application inboxes and a million return queues.
- After each sync the [appender](block-log-appender.md) sends one ordered
  batch of notices to each participating engine thread and wakes it once.
  The engine publishes all available completions before taking a bounded
  batch of requests and running one ready tenant.
- Application owners handle short operations inline, including local
  catalog lookups, passkeys and certificates. They perform no socket I/O
  or asynchronous waits. A dispatched service posts its completion to
  the owning inbox.
- The [shared Tokio runtime](../../rust/crates/application/README.md#execution)
  drives network discovery, archive metadata, S3 and file transfers.
  Synchronous Git providers use `spawn_blocking` under a provider
  budget. Tokio manages blocking threads.

## Tunnel contract

The public listener uses TLS with HTTP/1.1. The host supplies certificates
and maps HTTP authorities to tenants. A browser upgrades `GET /tunnel` to
a WebSocket. Check the HTTPS origin against the authority when supplied.
Limit concurrent TLS handshakes to 256. TLS, HTTP headers and the upgrade
each have a ten-second deadline. Sockets and tunnels are counted under the
[admission limits](#admission-limits).

The [tunnel task](../../rust/crates/edge/src/tunnel.rs) owns transport
framing, reassembly, keepalive and pending writes.
It sends complete inner message buffers to the owner. Only the owner
reads them, advances the [protocol](../../rust/crates/protocol/README.md)
and dispatches the exchange in the same turn. Replies, pushes and reverse
requests follow the same sequence checks and encoding path back. The
in-memory host can exercise this boundary without a socket.

```text
u32 big-endian byte count | exchange ID | operation ID | body length | body
                           <----------- existing protocol frame ---------->
```

The outer count excludes itself. The inner IDs and body length retain
their existing varint encoding. Use consecutive WebSocket binary messages
of at most 16 KiB, counting the prefix in the first. Fill all non-final
chunks. Never mix two inner messages in a chunk. Check the advertised
length before allocating for reassembly. Finish a started message
within 30 seconds. Ping every 25 seconds and close after 90 seconds
without receiving a packet. A tunnel without a session also has a
[deadline for messages](#admission-limits). Malformed input or a forbidden
transition ends the tunnel.

Exchange IDs are local to a tunnel. Clients open odd IDs and the primary
opens even IDs. Each internal step has a fresh owner-local request ID.
The owner manages exchange steps, admission and cancellation. A dropped waiter cannot undo a submitted write.

## Limits and lifecycle

- Start with four read permits per tunnel. Take one before reading a
  message and return it when the owner finishes that step. Awaiting credit
  suspends the task, freeing the Tokio thread. Keep servicing output and
  termination while reads are paused.
- Limit incoming inner messages to 64 KiB before authentication and 8 MiB
  after successful authentication. A successful `RootRecovery` proof also
  allows the larger frame and queue budget for the requests of the root
  that follow. It grants no read session. An unbound connection retains guest idle and
  write rate limits. Logout restores the initial frame limit.
  Verified cluster members start at the higher limit. The server can send
  up to 128 MiB per inner message for large snapshots. The 16 KiB WebSocket
  chunk limit is constant in both directions.
- Check the header of an incoming message against the exchange graph
  before reading its body. A message the peer may not send closes the
  tunnel unread. An accepted message is validated where it arrived and
  read through [views](encoded-entity-views.md) of its bytes. No owned
  form of the whole message is built, so the memory a message holds is
  the frame that the peer sent. A handler copies values of a fixed size,
  the strings and bytes it keeps, and lists of at most 4,096 items. A
  malformed message closes the tunnel. The entities of a write are
  validated in the same pass and keep the bytes of the frame. A write
  with a malformed entity is answered as malformed, and the tunnel stays
  open.
- The engine opens three proposals itself: a signed link, its key and
  its redemption.
  Each reaches the engine as the operation of a write: the header, the
  signature and a view of each entity over the bytes of the frame. A worker, a
  standby and a client decode owned records. They decode what the
  primary encoded, and they trust the primary.
- The answer of a worker to a log, metrics or output query is validated
  and sent on to the user as the bytes it arrived in. A query of the
  metrics of several nodes joins the encoded lists of their answers.
- A worker that answers a query with a malformed message loses its
  tunnel. Every query that the primary had open on that tunnel then
  ends as it does at a disconnect: a query of one node is unavailable,
  and a query of several nodes answers with a warning that names the
  node. The tunnel of the user and the other workers are not affected.
- Allow up to 64 simultaneous client exchanges per tunnel. Each has one
  outstanding step. A subscription can also issue a stop. These limits
  bound messages from that source only. The application and engine
  inboxes have no capacity of their own. The [admission limits](#admission-limits)
  bound the openings that wait in them.
- Queue up to 32 return commands per tunnel. The owner sends output and
  size changes without blocking. Graceful close drains queued output.
  Overflow terminates the tunnel. Termination wakes the task independently
  of queue space, read permits and stalled writes. Notify the owner of
  disconnect once and discard late results.
- Preserve the [write and shutdown contract](../../rust/crates/runtime/README.md#write-and-shutdown-contract).
  Application work can be abandoned at shutdown. The engine finishes
  outstanding appends and attempts to sync materialised state. Recovery
  must preserve whole-write atomicity.

## Admission limits

The primary refuses work beyond fixed limits. Every count is held in
memory and a restart resets it. The numbers are [`Services::limits`](../../rust/crates/application/src/limits.rs)
of the host process. No state law reads them and replay never applies
them, so a block accepted under one set of limits replays under any other.

| Limit | Default | Checked | Over the limit |
| --- | --- | --- | --- |
| Open sockets of the public listeners, and of the member listener | 4,096 each | At accept, before TLS | The socket closes |
| Open sockets of one address block | 256 | At accept | The socket closes |
| Accepted sockets of one address block | 32 a second, burst of 128 | At accept | The socket closes |
| Client tunnels of one tenant without a session | 128 | Before the tunnel reaches an application thread | HTTP 503 |
| The same of one address block | 16 | The same | HTTP 503 |
| Client tunnels of one tenant with a session | 1,024 | On the application thread, before the request that binds the session reaches the engine | `Busy` |
| Time without a message on a tunnel without a session | 60 seconds, and five minutes while an exchange is open | On the application thread | The tunnel closes |
| Credential attempts of one address block | One a second, burst of 10 | On the application thread, once the opening is read | `Busy` |
| Mutations of one write of a peer | 4,096 | On the application thread, before an entity of the write is validated | `Malformed`, or the tunnel closes |
| Queued bytes of openings, over all tenants | 256 MiB | On the application thread, before the engine inbox | `Busy` |
| Queued bytes of one tenant, for its guest, session and member tunnels | 8, 64 and 64 MiB | The same | `Busy` |
| Requests of the sessions of one tenant, and of its tunnels without a session | 500 and 100 a second, bursts of 2,000 and 400 | On the engine thread, before the operation runs | `Busy` |
| Requests of one principal | 50 a second, burst of 200 | The same | `Busy` |
| Write bytes of the sessions of one tenant, and of its tunnels without a session | 16 and 1 MiB a second, bursts of 64 and 4 MiB | The same | `Busy` |
| Write bytes of one principal | 4 MiB a second, burst of 32 MiB | The same | `Busy` |
| Requests of one member, for its instance statuses, for its chunk records and for the rest | 1, 0.5 and 4 a second, bursts of 2,000, 300 and 8,000 | The same | `Busy` |
| Write bytes of one member, for the same three | 256 bytes a second each, bursts of 512 KiB, 3 MiB and 512 KiB | The same | `Busy` |
| Tunnels that one member opens | One in 20 seconds, burst of 30 | On the engine thread, when the tunnel registers | The tunnel closes |

An address block is an IPv4 /24 or an IPv6 /64. The [shared admission state](../../rust/crates/runtime/src/admission.rs)
counts sockets, tunnels and queued bytes for the listeners and the
application threads. Each listener calls `Gateway::accept` and keeps the
result until the socket closes. Member tunnels are not counted as client
tunnels, and the member listener has its own socket count.

**Mutations of a write.** A write that a peer sends holds at most 4,096
mutations. [`mutations_per_write`](../../rust/crates/application/src/limits.rs)
returns the limit for an operation, so one operation can state its own.
None does. The [tunnel](../../rust/crates/runtime/src/tunnel.rs) asks
the message for every write it carries, through an accessor generated
from the protocol declarations, so a message added later is covered. A
write over the limit that opens an exchange is answered as malformed
with the reason `TooManyMutations`, and the tunnel stays open. The
engine thread does no work for it and the request limiter is not
charged. A later message of an exchange has no refusal of its own, so
one over the limit closes the tunnel. A write that the engine authors is
not limited, and neither is the offline replacement of a leader.

**Client tunnels.** A client tunnel is a guest from its connect until it
binds a session. Guests and sessions have separate counts, so tunnels
that never sign in cannot take the places of signed-in users.

- The gateway counts a new tunnel among the guests of its tenant and of
  its address block, and refuses it when either count is full. One HTTP/2
  connection carries 64 tunnels, so the socket counts alone do not bound
  them. A tunnel with no socket address is counted for its tenant alone.
- The application thread holds the place of the tunnel. It takes a place
  among the sessions before a request that binds a session leaves for the
  engine: a resumed session, which an agent and an instance also use, the
  session issued after a native key login or a passkey login. With the
  sessions full it refuses the sign-in with `Busy`. The
  engine has then written nothing, and the tunnel stays a guest.
- The tunnel holds both places until the engine answers. A bound session
  returns the place among the guests and the place of the address block.
  A refused sign-in returns the place among the sessions.
- A logout makes the tunnel a guest again. It is counted whatever the
  guest limits, so the guest counts can pass their limits until tunnels
  close. An expired or revoked session closes its tunnel.
- A closed tunnel returns its places when the application thread handles
  the disconnect.

**Idle guests.** The application thread closes a tunnel without a session
that has sent no message for 60 seconds. While one of its exchanges is
open the deadline is five minutes from the last message. That covers a
passkey sign-in that waits for its user, and it stops an open exchange
from holding a tunnel for ever. A reply of the primary, a ping and a pong
are no message. The primary sends a WebSocket close, and the places of
the tunnel return at the deadline even if the peer does not read. Each
application thread keeps a deadline for each guest and checks it against
the last message when it is due. A tunnel with a session is not checked.

Each client sends a message within the deadline or opens a new tunnel:

- The [browser](../../frontend-rust/README.md) opens a new tunnel at its
  next request and shows nothing for the close. It sends a request every
  30 seconds while a passkey prompt is open in a flow that has no open
  exchange.
- A [worker](../../rust/crates/worker/src/enrollment.rs) polls its
  enrolment every two seconds.
- The [agent module](../../rust/crates/agent-pages/README.md) polls for
  its session every three seconds. A program that keeps one client between
  its request and a later collect finds the tunnel closed after a minute.

**Credential attempts.** The application charges the address block for
`KeyLogin`, `PasskeyLogin`, `RootAdmins`, `RootRecovery`,
`SubmitControl`, `RecoveryCopies`, `RewrapRecovery`,
`RetireRecoveryCopies`, `RestoreCustody`, `CheckSignedLink`,
`SubmitSignedLink`, `RequestAgentSession` and `EnrollmentRequest`, and for the writes
`AdmitAdmin` and `RecoverRootAdmin`.
A tunnel with no socket address is not limited.

**Queued openings.** Each opening of a client exchange holds a charge of
its message length, and at least 16 KiB.
The application thread takes the charge before it creates the exchange.
The engine returns it when it has run the request. A disconnect keeps the
queued request and its charge, so a reconnect gains no room. A tenant has
one pool for each kind of tunnel. Unauthenticated tunnels, sessions and
members cannot fill each other's pool.

The frames of the queued openings of a tenant therefore take no more
than its pools. What a handler copied from a frame comes on top: the
strings and bytes at no more than the message length, and the lists at
no more than 4,096 items. A write also holds one indexed change of 184
bytes for each mutation, which is 736 KiB at the cap of 4,096. The
charge does not count it.

Later messages of an exchange, stops, member replies and the internal
steps of an exchange hold no charge. The 64 exchanges of a tunnel bound
them, each at the frame limit of one message. The bytes of a message
before it is read are not charged. Four read permits per tunnel bound
those.

**Request rates.** The engine thread owns the [request limiter](../../rust/crates/runtime/src/limiter.rs)
of each tenant. An opening spends one request, and a write also spends
its message length. A tenant has one budget for its sessions and one for
its tunnels without a session, so a guest never spends what the signed-in
users draw on. Both the budget of the tenant and the principal must have
room before either pays. An agent spends from its user and an instance
from its service account. Before sign-in the address block is the
principal, so a new tunnel gets no new bucket. A tunnel with no socket
address is its own principal. A refusal spends nothing. An operation that
the engine then refuses keeps what it spent. The limiter reads the clock
of the turn.

**Members.** A member spends from its node, so another tunnel of the node
gets no new budget. The members of a tenant share none. One node cannot
spend what another draws on, and the cost of a request does not grow with
the number of nodes.

- A node has three budgets, so that a run of statuses cannot hold back
  its other writes. The first is for writes of instance statuses. The
  second is for the chunk requests of the [archive](chunk-archive.md).
  The third is for the rest: the hello, the status and the report of the
  node, instance sessions, ACME reports, custody, and the inputs, assets
  and credentials that the node reads.
- Every opening spends one request. A write also spends the length of its
  message: an authored write, a chunk inventory, a report of uploads and
  the certificate of an ACME attempt.
- A later message of an exchange that the engine writes from spends one
  request and its length from the rest. There is one: the confirmation
  of a custody acquisition.
- Network progress and an answer to a query of the primary spend nothing.
- The primary writes that a node connected and that it left, so a tunnel
  that a member opens spends from a fourth budget of the node. Over that
  budget the engine thread closes the tunnel and writes nothing.
- The node of the primary is a member like the others and has the same
  budgets. Its worker connects to the member listener of its own process,
  so its messages are counted like those of any node.

An accepted write of a member is appended to the log, which is never
shortened. The write bytes of a node therefore bound what it adds: 768
bytes a second at most, which is 63 MiB a day, after bursts of 4 MiB.
The log grows by one to two bytes for a byte of most messages, and by
more than four for a custody join. The
[measurements](../future-work/runtime-resource-limits.md#member-rates)
give each. A
node with 300 instances that restarts all of them sends 1,500 statuses
of 328 KiB together, and it sends about 0.4 MiB on a day on which every
instance is deployed once. A [worker](../../rust/crates/worker/README.md#a-busy-primary)
that is over a budget keeps the newest status of each instance and sends
it when the primary has room.

The limiter holds an entry of 56 bytes for each budget in use, so four at
most for a node. When the map has doubled it drops every entry that is
full again at the rates of its own principal. It has no timer and no
task.

**Refused writes.** The engine thread prints one line for each
[refused write](../../rust/crates/engine/README.md#refusals), and the
logger writes it before the thread goes on. The line names the first
eight mutations and counts the rest. For a write with no session it holds
the operation and the number of mutations alone, and the dispatcher
builds no summary of them. The length of the line therefore does not grow
with the message.

`Busy` is a reason of [Failure](../../datamodel/protocols/common.dm) and a
class of [OperationError](../../datamodel/wire/write.dm). Nothing was
applied, so the client can send the same request again. The
[blocking work budgets](../../rust/crates/application/README.md#execution)
answer with the same reason.

`Gateway::queued` reports the queued bytes, their peak and the number of
refused openings. Exporting them as metrics is **planned**. See the
[open points](../future-work/runtime-resource-limits.md).

## File transfers

A separate HTTP request and Tokio task handle each upload or download.
The original tunnel exchange stays open. File bytes bypass both the
application inbox and the engine. Use `PUT /transfer` with an exact
Content-Length for uploads up to 4 GiB and `GET /transfer` for downloads.
Send the ticket in the HTTP Authorization header as a bearer credential.

1. The owner negotiates the transfer and returns a single-use token with
   a decimal owner index, a dot and a random 256-bit value encoded in hex.
   The owner indexes the pending claim by the digest of that value and
   retains the originating connection, request, direction, size and pinned
   download version. The request identifies the live exchange even when
   the client reuses an exchange number later. Unclaimed tickets expire
   after five minutes.
2. Route the HTTP claim directly to that owner. Validate the agreement
   and claim it before streaming. Resolve the authorised store through
   the engine. The HTTP task waits for approval before consuming the body.
3. Reserve one of 32 transfer permits before reading the body or creating
   a spool. Spool to temporary disk using buffers of at most 64 KiB. Check upload
   length and compute the digest. Verify pinned downloads before releasing
   bytes. Report the result to the owner by internal request ID. Downloads
   finish when the HTTP adapter takes the last bytes. The client must
   also check that its HTTP body completed.
4. For an upload, report success on the tunnel after the engine commits
   [unclaimed AssetContent](primary-asset-content.md). Attaching it to
   an asset is a separate write. HTTP 204 confirms storage only.
   Logout and disconnect invalidate pending and active transfers. Restart
   interrupted transfers with a new exchange. A storage job already
   running can leave unregistered bytes.

## Worker listener

The [member listener](../../rust/crates/edge/src/cluster.rs) accepts
HTTP/2 over mutual TLS 1.3. A remote worker presents its own key and
pins the current leader and standby keys in its verified control state.
A co-located worker pins the installed listener key. The TLS server
name selects the tenant. The server checks the connecting key against
current membership and control appointments.

- `Connect` sends the worker’s verified control position and receives
  the signed extension in pages. The worker checks the resulting leader
  pin against the authenticated peer before servicing reverse requests.
  It then uses `Subscribe` to negotiate operational replay. A one-off
  publisher can send `PublishConnectivity` after the same greeting
  without taking over a worker subscription.
- `POST /tunnel` opens the tunnel of a member. The listener takes the
  TLS key fingerprint from the verified leaf and finds its node ID in the
  member directory. A known evicted key can complete the handshake to
  receive 410. It cannot open a tunnel or start a transfer. The runtime checks
  membership again when it registers the connection.
- A transfer is a further request to `/transfer` on the same connection.
- The [tunnel](../../rust/crates/edge/src/h2.rs) is one request with
  streaming bodies. Each body carries messages as a 32-bit big-endian count
  and the inner message. The count is checked against the limit of the
  connection before the body is buffered. Read credit, the limits, the
  30-second assembly deadline and termination match the WebSocket tunnel.
  HTTP/2 keepalive pings replace WebSocket pings.
- The [client](../../rust/crates/client/src/http2.rs) drives the same
  tunnel over a pair of byte streams.

The host keeps the [member directory](../../rust/crates/edge/src/cluster.rs)
current. `Host::published` runs on the engine thread after each block of a
tenant is durable and before its replies leave. The directory refreshes the
accepted transport pins on node and control changes. Retiring a member
key or replacing the leader key closes the affected tenant's tunnels
and handshakes. The member listener suspends service if the local
machine lacks the new leader key.

The application returns internal delivery credit to the engine when the
last owner of an encoded subscription message releases the buffer. This
can happen after the HTTP/2 task dequeues it. The node sends no wire
acknowledgement for this. Its `NetworkStatus` reports successful application
and persistence separately.

See [worker reconnects](../../rust/crates/worker/README.md#joining-and-reconnecting)
and [member exchanges](../../rust/crates/runtime/README.md#member-exchanges)
for reset notices, projection updates and reporting after reconnect.

## Tenant hostnames

Settled with the user on 14 December 2026:

- A managed primary that serves several tenants gives each tenant a
  subdomain of one zone. One wildcard certificate serves all of them.
- A customer chooses the name at signup. Signups are controlled. The name
  of a lapsed trial returns to the pool.
- The wildcard DNS record points at the lowest-tier shared instance, so a
  trial needs no DNS change. A tenant on another partition gets a record
  of its own.
- A dedicated or custom domain belongs to a single-tenant instance.
- A managed primary starts with a configured set of tenants. Creating,
  removing and moving a tenant in a running primary comes later, through
  a local connection from a service beside the primary. Not designed.

Built on those statements:

- The [name table](../../rust/crates/edge/src/names.rs) maps a hostname
  to a tenant for both listeners and changes in place. A self-hosted
  primary sets its one tenant as the default, which answers any name and
  a client that connects by address.
- The public listener routes by the host of the HTTP Host header. A name
  without a tenant gets 403 on every path. The member listener drops such
  a connection before the handshake.
- A worker with a verified cluster ID sends that ID as two hexadecimal
  labels followed by `.member.invalid` in the TLS server name. This stable
  routing hint permits multiple clusters on one listener. Address changes
  and changes of the public hostname leave the member key check intact.
- The [public origin](signed-core.md#credentials) of each cluster is
  recorded in `SystemConfig.settings.auth.public_origin`. Its full
  hostname is the WebAuthn relying party ID. A reverse proxy may
  terminate TLS. Use the browser-facing origin, including a non-default
  port. An origin change revokes every live passkey.

Proposed by the assistant and not confirmed:

- The key of the wildcard certificate stays on the shared instances. A
  dedicated instance gets a certificate for its one name. The DNS
  credential for the wildcard challenge lives in an issuer outside the
  primary.
- The zone holds tenants alone. Tenant workloads never get names in it.
- A list of reserved names. No reuse of the name of a deleted paying
  tenant.

Not built: a tenant with a second name (a rename keeps the old name for a
time), the signup and name registry, and DNS changes. These belong to a
service outside the primary.

## Host configuration and settings

Settled with the user on 14 December 2026:

- A change of what the process binds exits the process, and its
  supervisor starts it again. No listener has a stop method.
- Custom domains are for a primary that serves one tenant. A managed
  primary that serves several tenants does not offer them.
- A tenant of a managed primary cannot configure a backup of its own.

Genesis fixes the host kind. A self-hosted primary resolves the public
and cluster [listeners](../../rust/crates/engine/src/hosting.rs) from
committed settings. The [watch](../../rust/crates/edge/src/listeners.rs)
signals a restart if an address or the public transport changes. The
engine rejects overlap between the listener address sets on the same port.
The managed runtime keeps control of its host settings.

The [settings sprint](../future-work/areas-of-work.md#settings-the-host-and-the-stores)
covers host storage. The primary loads a pinned certificate secret
when selected. Local CA and ACME modes still require a launch-time bundle.
See the remaining work on [Web UI TLS](../future-work/rust-primary-remaining-work.md#web-ui-tls).

## Remaining decisions and measurements

- Integrate the public listener with production certificate provisioning
  and deployment routes. See [host configuration](#host-configuration-and-settings).
- Decide whether to add transfer resumption, multipart or direct object
  storage transfers. Plan cleanup of unregistered bytes.
- Measure resident bytes per idle tunnel (including queues, TLS and kernel
  buffers), handshake bursts, one busy tenant, mixed tenants, stalled
  readers and p99 latency during transfers and large subscription pushes.
  Tune limits and thread counts from those measurements. Consider a
  specialised single-producer return queue only if its cost warrants it.
- Separate engine work includes publication and shared encoding, online
  materialised-state sync and standby acknowledgements.

## Participant routes

In the cluster settings, **Leader discovery** accepts comma-separated
external routes. Set public HTTPS origins and member addresses separately.
A stable member address must pass TLS through to the current leader.
Its transport key is authenticated against verified control history.
The public web certificate and passkey origin remain independent.

Leave an external list empty to use the corresponding participant routes.
[Distributor member addresses](../../rust/crates/node/README.md#serving-worker-projections)
remain available even when a stable external address routes to the leader.
The distributor listener requires its own reachable port.
A self-hosted member can use the underlay address of a node that has
never advertised. The leader, standby and distributor principals can
publish their own addresses. First export the signed control sequence
on a trusted device with `opendeploy-node root status` and its usual
arguments plus `--control-out control.txt`. Copy the export to the
participant and supply a reachable member address for the leader.

```sh
opendeploy-node root advertise --data "$data" --trusted-genesis "$cluster_id" \
  --control control.txt --cluster-addr "$leader_addr" \
  --public https://node.example.org --member 192.0.2.14:9443
```

Repeat either address flag to add routes. Omit both to withdraw the
routes. The command signs with the local participant key and takes the
next version from the greeting. No root phrase or settings edit is
required to publish. An unchanged publication is refused.

Keep a known route reachable during a change. A member that cannot
authenticate a known candidate can refresh its signed control history
through the public origin or `--recovery-endpoint wss://host/tunnel`.
The member listener accepts no unauthenticated discovery traffic.

If all trusted serving keys changed without a reachable public route,
stop the member, copy a current control export to it and run

```sh
opendeploy-node import-control --data "$data" --file control.txt
```

Restart with a reachable member address. Import checks the installed
trust anchor and accepted history. For a new standalone participant,
pass `--control control.txt` with `--principal ID` and `--trusted-genesis`
to `worker` or `install worker` for direct bootstrap.
