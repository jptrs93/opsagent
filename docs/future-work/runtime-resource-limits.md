# Runtime resource limits and backpressure

## Agreed scope

Protect the primary from resource exhaustion and misbehaving clients. Start
with coarse limits held in memory. Restarting the runtime resets them.
Keep admission decisions outside the state laws, MatDB and replay. A
previously accepted write must remain replayable under different limits.

Treat asset content separately. Keep the existing [transfer limits](../engineering/primary-asset-content.md)
and defer storage quotas and bandwidth accounting. Defer per-entity prices,
persistent usage accounting and configurable fair shares.

## First implementation

Built on 16 December 2026. The [admission limits](../engineering/primary-networking.md#admission-limits)
state each limit, its default and where it is checked.

| Owner | Checks | When |
| --- | --- | --- |
| Listeners | Sockets by listener and by address block, accept rate by address block | At socket accept, before TLS work |
| Gateway | Client tunnels by tenant | Before handing the tunnel to an application thread |
| Application thread | Credential attempts by address block, queued bytes by host, tenant and kind of tunnel | When an opening is decoded, before its exchange exists |
| Engine thread | Request rate and write bytes, by tenant and by principal | Before executing the external operation |

A refusal after the tunnel is open answers `Busy`, a reason of [Failure](../../datamodel/protocols/common.dm)
and a class of [OperationError](../../datamodel/wire/write.dm). It says
that nothing was applied.

## Queued work and inbound credit

The queue reservation is option C below. A and B were the alternatives.

**A. The application keeps a read permit until each step finishes.**
A slow commit then pauses the tunnel after four messages. Each kind of
exchange needs its own point of release, and a permit must never wait for
another message on the same tunnel. Not built.

**B. The read permit moves with the engine request.** Queued work stays
charged after a disconnect. Not built.

**C. A separate reservation for queued work.** The four read permits per
tunnel stay as they are. An opening reserves room shared by all tunnels
of the tenant and of the host, and the reservation travels with the
request until its engine takes it from the queue.

C was chosen for three reasons.

- The runtime [keeps queued writes after a disconnect](../../rust/crates/runtime/tests/runtime.rs).
  A permit of a tunnel, as in A and B, is gone or renewed when the client
  reconnects. A shared reservation is not.
- A tunnel is already bound to 64 open exchanges with one outstanding
  step each. A would replace the close at the 65th opening with a pause
  at the fifth message. The gap was across tunnels and reconnects.
- C needs no rule per kind of exchange. Only openings reserve. Stops,
  proofs, member replies and disconnects are never refused for room.

Add A later if measurements show that one tunnel takes too much of its
pool, or that pausing a writer until its commit is durable would help.

## Choices made while building

These were not discussed. Each is open to change.

- **One refusal.** `Busy` covers a full queue, a rate limit and a full
  blocking work budget. The proposal named a separate `RateLimited`.
- **Reservation after decode.** The application thread reserves when it
  has decoded the opening, because a refusal needs the exchange ID. The
  bytes of a message before that are bound by the read permits alone:
  four messages per tunnel, each up to 64 KiB before sign-in and 8 MiB
  after.
- **Pools by kind of tunnel.** A tenant has one pool each for guest,
  session and member tunnels. One user can still fill the session pool of
  the tenant. While a commit is in flight nothing of that tenant runs, so
  other users are then refused until it lands.
- **Members.** Member openings are charged to the member pool. Members
  have no request rate. How a worker handles a refused report is not
  checked for every exchange. Custody acquisition retries on `Busy`.
- **Credential attempts.** One bucket per address block covers every
  opening that verifies a password, a root key or a link. The Go primary
  has a bucket per route with the same burst and refill. Resuming a session, a passkey challenge and
  collecting an agent session are not counted.
- **Address blocks.** An IPv4 /24 and an IPv6 /64, as the [security report](../security-reviews/evidence/findings.py)
  recommends. Loopback is not exempt.
- **Clock.** The request limiter reads the clock of the turn, which is
  the wall clock of the host. A step back adds no tokens.
- **Write size.** A write spends its message length. The number of
  mutations is not limited.
- **Later messages of an exchange.** A continuation spends no request and
  holds no charge.
- **Defaults.** Every number in the table of limits.

## Not built

- A hard bound on bytes before decode. If measurements show a need, a
  waiting byte allowance for messages above the guest limit is a separate
  mechanism from the queue reservation.
- Shares for the users of one tenant, and a request rate per session.
- Request rates for members.
- Limits from host configuration or from tenant settings. They are
  fields of `Services::limits` with fixed defaults.
- Metrics. `Gateway::queued` holds the queued bytes, their peak and the
  refused openings. Nothing exports them, and the socket, tunnel and rate
  refusals are not counted.
- A limit on requests of the public site and on transfer claims beyond
  the socket limits.

## Tests

The [limit tests](../../rust/crates/runtime/tests/runtime/limits.rs) run
through real tunnels.

- A commit of one tenant is held at signing. Openings on three tunnels
  fill the session and guest pools, the next ones are refused, a stop
  still passes, a reconnect gains no room and another tenant still reads.
  After the commit every reservation is returned.
- Request rates by principal, credential attempts by address block and
  the tunnel count refuse with `Busy` or HTTP 503.
- A listener closes a socket over the count of its address block.

The first test stops the engine thread of the tenant, so the openings
wait in the engine inbox. A stalled appender leaves them in `Tenant.pending`
under the same reservation. That path has no test with a stalled appender.
The VM suite has not run against these limits.
