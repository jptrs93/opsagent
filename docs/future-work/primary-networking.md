# Rust primary networking and connection ownership

## Execution model

Open the [interactive thread and queue diagram](../engineering/rust-primary.html)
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
each have a ten-second deadline.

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
  inboxes remain unbounded.
- Queue up to 32 return commands per tunnel. The owner sends output and
  size changes without blocking. Graceful close drains queued output.
  Overflow terminates the tunnel. Termination wakes the task independently
  of queue space, read permits and stalled writes. Notify the owner of
  disconnect once and discard late results.
- Preserve the [write and shutdown contract](../../rust/crates/runtime/README.md#write-and-shutdown-contract).
  Application work can be abandoned at shutdown. The engine finishes
  outstanding appends and attempts to sync materialised state. Recovery
  must preserve whole-write atomicity.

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
listener that requires cluster mutual TLS. The user chose HTTP/2 over a
WebSocket for this connection, as the Go primary does today.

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

Not built or not decided:

- Cluster 10 (`Connect`), reset notices and the providers of a live worker.
- Session recovery. A node should reconnect with jittered backoff.
- QUIC comes later.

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
  supervisor starts it again. This is the rule of the Go primary. No
  listener has a stop method.
- Custom domains are for a primary that serves one tenant. A managed
  primary that serves several tenants does not offer them.
- A tenant of a managed primary cannot configure a backup of its own.

On 15 December 2026 the specification took another form: the host is a
union in the settings, a managed host or a self-hosted cluster, and the
alternative never changes. The code below is not changed to it. See
[areas-of-work.md](areas-of-work.md#settings-the-host-and-the-stores).

Built on those statements. The split of the sections is the assistant's
reading and is not confirmed in detail:

- The host sections of the cluster settings are `http_web`, `https_web`,
  `cluster` and `backup`. The other sections (`repo`, `auth`,
  `large_assets`, `archive`) belong to the tenant.
- A self-hosted primary derives its
  [listeners](../../rust/crates/engine/src/hosting.rs) from the committed
  settings of its one tenant. The
  [watch](../../rust/crates/edge/src/listeners.rs) compares them with the
  bound values at each publication that changed the settings and signals
  the host to exit when they differ. A reference to a plain value is
  pinned to a version, so only a settings write changes the result.
- A managed host returns true from `Host::managed`. The runtime then
  [refuses](../../rust/crates/runtime/src/settings.rs) a settings update
  that changes a host section. The refusal is an admission in the caller.
  The engine holds no hosting mode, so a replay needs none.
- `Engine::provision_settings` installs the settings of a tenant that has
  none. A session can only update them.
- The [certificates](../../rust/crates/edge/src/certificates.rs) of the
  public listener are read by server name at each handshake, so a renewed
  certificate needs no restart.

Not built or not decided:

- No primary binary exists. Nothing calls `Watch::new`, binds the
  listeners or exits the process yet.
- A managed primary takes its listeners from its own configuration. That
  configuration has no format yet.
- `archive` reads `backup.enabled`, and assets use the backup bucket
  unless `large_assets` names a separate one. With the backup fixed and
  off, a managed tenant has no archive and needs a separate asset bucket.
  Whether a managed host supplies these is open.
- ACME and the self-managed certificate of `https_web` are not connected
  to the certificate table.
- The provisioning write uses the root key author and operation
  `SYSTEM | 15`. Not confirmed.

## Remaining decisions and measurements

- Integrate the public listener with production certificate provisioning
  and deployment routes. The [worker listener](#worker-listener) and the
  [host configuration](#host-configuration-and-settings) list their own
  open points.
- Decide whether to add transfer resumption, multipart or direct object
  storage transfers. Plan cleanup of unregistered bytes.
- Measure resident bytes per idle tunnel (including queues, TLS and kernel
  buffers), handshake bursts, one busy tenant, mixed tenants, stalled
  readers and p99 latency during transfers and large subscription pushes.
  Tune limits and thread counts from those measurements. Consider a
  specialised single-producer return queue only if its cost warrants it.
- Separate engine work includes publication and shared encoding, aggregate
  queue limits, online materialised-state sync and standby acknowledgements.
