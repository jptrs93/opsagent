# Rust primary networking and connection ownership

## Execution model

Open the [interactive thread and queue diagram](rust-primary.html)
in a browser to trace a read, a write, password login or an asset upload.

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
  Argon2 password and root-key operations use `spawn_blocking` under two
  shared permits. Synchronous Git providers also use `spawn_blocking`
  under a separate provider budget. Tokio manages blocking threads.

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
decodes them, advances the [protocol](../../rust/crates/protocol/README.md)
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
without receiving a packet. Malformed input or a forbidden transition ends
the tunnel.

Exchange IDs are local to a tunnel. Clients open odd IDs and the primary
opens even IDs. Each internal step has a fresh owner-local request ID.
The owner manages exchange steps, admission and cancellation. A dropped waiter cannot undo a submitted write.

## Limits and lifecycle

- Start with four read permits per tunnel. Take one before reading a
  message and return it when the owner finishes that step. Awaiting credit
  suspends the task, freeing the Tokio thread. Keep servicing output and
  termination while reads are paused.
- Limit incoming inner messages to 64 KiB before authentication and 8 MiB
  after successful authentication. Restore the initial limit on logout.
  Verified cluster members start at the higher limit. The server can send
  up to 128 MiB per inner message for large snapshots. The 16 KiB WebSocket
  chunk limit is constant in both directions.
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
| Client tunnels of one tenant | 1,024 | Before the tunnel reaches an application thread | HTTP 503 |
| Credential attempts of one address block | One a second, burst of 10 | On the application thread, once the opening is decoded | `Busy` |
| Queued bytes of openings, over all tenants | 256 MiB | On the application thread, before the engine inbox | `Busy` |
| Queued bytes of one tenant, for its guest, session and member tunnels | 8, 64 and 64 MiB | The same | `Busy` |
| Requests of one tenant, and of one principal | 500 and 50 a second, bursts of 2,000 and 200 | On the engine thread, before the operation runs | `Busy` |
| Write bytes of one tenant, and of one principal | 16 and 4 MiB a second, bursts of 64 and 32 MiB | The same | `Busy` |

An address block is an IPv4 /24 or an IPv6 /64. The [shared admission state](../../rust/crates/runtime/src/admission.rs)
counts sockets, tunnels and queued bytes for the listeners and the
application threads. Each listener calls `Gateway::accept` and keeps the
result until the socket closes. Member tunnels are not counted as client
tunnels, and the member listener has its own socket count.

**Credential attempts.** These openings verify a password, a root key or
a link: password sign-in and change, listing, creating and recovering a
root admin, unlocking secrets, accepting an invite, redeeming a recovery
link, an agent's request for a session and a node's enrolment request.
A tunnel with no socket address is not limited.

**Queued openings.** Each opening of a client exchange holds a charge of
its message length, at least 16 KiB. The application thread takes the
charge before it creates the exchange. The engine returns it when it
takes the request from the queue of the tenant. A disconnect keeps the
queued request and its charge, so a reconnect gains no room. A tenant has
one pool for each kind of tunnel. Unauthenticated tunnels, sessions and
members cannot fill each other's pool. Later messages of an exchange,
stops, member replies and the internal steps of an exchange hold no
charge. The 64 exchanges of a tunnel bound them. The bytes of a message
before it is decoded are not charged. Four read permits per tunnel bound
those.

**Request rates.** The engine thread owns the [request limiter](../../rust/crates/runtime/src/limiter.rs)
of each tenant. An opening spends one request, and a write also spends
its message length. Both the tenant and the principal must have room
before either pays. An agent spends from its user and an instance from
its service account. Before sign-in the tunnel is the principal. A
refusal spends nothing. An operation that the engine then refuses keeps
what it spent. Members are not rate limited. The limiter reads the clock
of the turn.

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

Built on 14 December 2026. A worker reaches the primary over HTTP/2 on a
listener that requires cluster mutual TLS.

- The [member listener](../../rust/crates/edge/src/cluster.rs) reads the
  server name of the client hello and selects the tenant through the
  [name table](#tenant-hostnames) and its TLS configuration before the
  handshake. The configuration requires a client
  certificate of that tenant's cluster authority and offers `h2` alone.
  A connection without a verified leaf is dropped.
- `POST /tunnel` opens the tunnel of a member. The listener takes the node
  identifier from the verified leaf and finds its node ID in the member
  directory. A node that is not a member gets 403. The runtime checks
  membership again when it registers the connection.
- `POST /renewal` opens the tunnel on which a node renews its certificate.
  The listener passes the verified leaf to the runtime, which applies the
  renewal rules.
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
tenant is durable and before its replies leave. The directory reloads the
members when a node changed and the TLS configuration when the primary
certificate changed. A renewal of the primary certificate therefore needs
no restart.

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
- A worker sends the hostname of its cluster as the TLS server name. It
  checks the certificate as `primary` under its cluster authority whatever
  name it sent. The cluster authority also issues the certificate of every
  member, so the check of the name `primary` is what separates the primary
  from a member. The certificate does not hold the hostname, so a rename
  needs no reissue.
- The relying party of a tenant's passkeys is its hostname.
  `Names::relying_parties` builds them at startup.

Proposed by the assistant and not confirmed:

- The relying party is the full hostname of the tenant, not the parent
  zone. A move to a dedicated instance is then a DNS change. A change of
  hostname means each user registers a passkey again.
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
