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
state each limit, its default and where it is checked. The counts and
budgets of tunnels without a session and their deadline followed on
18 December 2026.

| Owner | Checks | When |
| --- | --- | --- |
| Listeners | Sockets by listener and by address block, accept rate by address block | At socket accept, before TLS work |
| Gateway | Client tunnels without a session, by tenant and by address block | Before handing the tunnel to an application thread |
| Application thread | Credential attempts by address block, queued bytes by host, tenant and kind of tunnel | When an opening is read, before its exchange exists |
| Application thread | Client tunnels with a session by tenant, and the time a tunnel without a session stays silent | Before a sign-in reaches the engine, and at the deadline |
| Engine thread | Request rate and write bytes, by tenant and by principal, apart for sessions and for tunnels without a session | Before executing the external operation |
| Engine thread | Request rate and write bytes of a member by node, apart for its instance statuses, its chunk records and the rest, and the tunnels it opens | Before executing the external operation, and when the tunnel registers |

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
- **Reservation after the read.** The application thread reserves when it
  has read the opening, because a refusal needs the exchange ID. The
  bytes of a message before that are bound by the read permits alone:
  four messages per tunnel, each up to 64 KiB before sign-in and 8 MiB
  after.
- **Room of a reservation.** The message length, and at least 16 KiB.
  An opening is read through [views](../engineering/encoded-entity-views.md)
  of its frame, so the frames of the queued openings of a tenant take no
  more than its pools: 8 MiB for its guests, 64 MiB for its sessions and
  64 MiB for its members, and 256 MiB over all tenants. A write holds a
  further 184 bytes for each mutation, which the reservation does not
  count. The request rates spend the message length.
- **Pools by kind of tunnel.** A tenant has one pool each for guest,
  session and member tunnels. One user can still fill the session pool of
  the tenant. While a commit is in flight nothing of that tenant runs, so
  other users are then refused until it lands.
- **Members.** Member openings are charged to the member pool, and to
  the [rates of the node](#member-rates). The members of a tenant share
  no budget.
- **Credential attempts.** One bucket per address block covers key and
  passkey login, root proofs, signed link checks and submissions, agent
  session requests and enrolment. See the [charged openings](../engineering/primary-networking.md#admission-limits).
  Session resumption and agent session collection are exempt.
- **Address blocks.** An IPv4 /24 and an IPv6 /64, as the [security report](../security-reviews/evidence/findings.py)
  recommends. Loopback is not exempt.
- **Clock.** The request limiter reads the clock of the turn, which is
  the wall clock of the host. A step back adds no tokens.
- **Write size.** A write spends its message length. A write of a peer
  holds at most 4,096 mutations, see the
  [admission limits](../engineering/primary-networking.md#admission-limits).
- **Later messages of an exchange.** A continuation spends no request and
  holds no charge.
- **Items of a list.** A handler that copies a list out of a message
  holds it to 4,096 items, the cap of the mutations of a write. A list
  over that is answered as a refused request. The answer of a worker
  that the primary sends on as bytes is not held to it.
- **Defaults.** Every number in the table of limits.

## Member rates

Built and measured on 19 December 2026. A size is the length of the
encoded message of one request, taken with the encoder of the protocol.

| Message | Bytes |
| --- | --- |
| Write of one instance status while it prepares, with an image named by digest | 173 to 175 |
| The same once it starts or runs | 298 |
| The same after a crash, with the exit code, the reason and the count of restarts | 310 |
| The five statuses of one start | 1,119 |
| Report of the node, signed | 524 |
| The same with 8 host addresses, 4 devices and 40 keys in its inventory | 998 |
| Status of the node, with its proxy running and with two failures | 146 and 284 |
| Instance session | 113 |
| Chunk inventory of one day, for a node with 1, 10, 50, 300 and 1,000 deployments | 256, 1,698, 8,098, 48,034 and 159,898 |
| Chunk inventory of 4,095 files, one under the most of an inventory | 327,146 |
| Report of 16 uploads, and of 64 | 138 and 522 |
| Request for upload work, with none and with 512 excluded | 10 and 4,111 |
| Hello of a connection | 61 |
| Request for runtime inputs, with 5 secrets and 5 plain values | 146 |
| Request for an asset, for the credentials of a repository and for custody | 13, 8 and 117 |

A chunk record is 80 bytes. A day of a node holds one log file and one
metric file for each deployment and one metric file of the node. A node
keeps 30 days of log files and 90 days of metric files.

| What a node with 300 instances sends | Requests | Bytes of writes |
| --- | --- | --- |
| A start of every instance, five statuses each | 1,500 | 328 KiB |
| A restart of the agent, or a reconnect with one status of each instance waiting | 300 | 88 KiB |
| The inventory of all days at the start of a connection | 90 | 2.7 MiB |
| A day with no deployment: the inventory of the day before, sent twice, and its uploads | About 3,000 | 74 KiB |
| A day on which every instance is deployed once, with its sessions and its inventory | About 6,000 | 0.43 MiB |
| One instance that runs 15 seconds and crashes, for a day | 16,200 | 4.8 MiB |

A healthy node writes no status while nothing changes. The reconciler
publishes a status at a change of the preparation or of the run alone.
Of the 3,000 requests of a quiet day 2,880 ask for upload work, one in
each pass of 30 seconds, and write nothing.

- **Bursts.** The burst of the statuses covers the start of every
  instance of that node, and the burst of the chunk records the inventory
  of all its days. The burst of the rest covers 100 certificates of
  five KiB. A node with more instances lags after the burst. A message
  never exceeds the burst of its budget: the largest inventory is a tenth
  of it.
- **Rates.** 256 bytes a second is one status in a little over a second
  and 21 MiB a day. A crashed container starts again after one second
  once it ran for 15, so an instance in such a loop writes 58 bytes a
  second. Four of them use nearly all of the rate. Beyond that the
  statuses of the node lag, and each instance reports its newest status
  in turn.
- **Split.** One budget for everything let a run of statuses hold back
  the report of the node, its sessions and its ACME reports.
- **What a node can add.** 768 bytes a second over the three budgets, so
  63 MiB of messages a day after bursts of 4 MiB. A healthy node stays
  under half a MiB.
- **What a write adds to the log.** The table below gives it. A block
  costs 245 bytes beside its writes, and 62 more on disk when its group
  holds it alone. A write that shares its block adds about its message.
  A node that spends all three budgets on writes that each take a block
  of their own adds about 2.5 KB a second, which is 210 MiB of log a day
  and 3.3 times its messages.
- **Tunnels.** A connect and a disconnect are one write each. 30 tunnels
  at once and one in 20 seconds after that is 8,640 writes a day at most.
- **Custody joins.** The confirmation of a join is 185 bytes and spends
  them, so a node confirms 1.4 joins a second at most, and 2,800 from a
  full budget.
- **Refused writes.** The engine thread prints one line of bounded length
  for a write that the engine refuses. A node that sends refused writes at
  its request rates causes 5.5 lines a second, after the 10,300 of its
  bursts.

The bytes of log are those of the record of a block, with a seal
signature of 64 bytes. The stored state is the pages in use after a sync.

| Write | Message | Log, alone in its block | Log, in a turn of 64 | Stored state |
| --- | --- | --- | --- | --- |
| One instance status | 298 | 538 | 297 | About 310 |
| Report of the node | 279 | 516 | Not measured | About 260 |
| Chunk inventory of 301 records | 24,402 | 28,953 | Not measured | 41,984 |
| Chunk inventory of 601 records | 48,636 | 58,493 | Not measured | 81,920 |
| The same inventory again | 48,636 | Nothing | Nothing | Nothing |
| Confirmed upload, for each record | 8 | 104 | Not measured | Not measured |
| Empty inventory that releases 601 records with no archive copy | 22 | 7,480 | Not measured | 32,768 |
| Empty inventory that releases 301 records with an archive copy | 22 | 29,552 | Not measured | Not measured |
| Custody join under the threshold suite, in a cluster of 20 spaces, by its request and its confirmation | 116 and 185 | 815 | Not measured | Not measured |

A chunk record costs 81 bytes of inventory and adds 96 bytes of log when
it is created, 104 when its upload is confirmed and 98 each time the node
drops or lists the archived file again. A join rewrites the pair of the
custodian and the whole node of the primary. The node of the primary in
this measurement is a small one, and a node with addresses and devices
adds its size again.

A status that states what the primary holds of its instance or of its
node is refused with the rule `Unchanged`, and it adds nothing to the
log. A worker compares a status with the one the primary holds and does
not send such a status.

The limiter was measured on one core of an Apple M4 Pro, in a release
build.
One entry of its map is 56 bytes, and a node has four at most. With
100,000 entries one request takes 40 to 80 nanoseconds. The request that
finds the map doubled also sweeps it, which takes 1.3 milliseconds when
every entry stays and 0.9 when every entry leaves. With 400,000 entries,
the four of 100,000 nodes, the sweep takes 5 milliseconds.

Open points of the member rates:

- The first inventory on every connection states all days again and
  spends 2.7 MiB of the chunk budget for 300 deployments, although it
  changes nothing. The budget regains that in three hours. A node that
  reconnects more often, or one with more deployments, reports its files
  late and uploads them late. Keeping what the primary holds across
  connections would remove it. So would charging an inventory by what it
  changes.
- A custodian under the threshold suite can join the custody of a key
  again and again. Each join adds 815 bytes of log or more for the 185
  bytes that it spends, so a node that spends the write bytes of the rest
  on joins adds 1.1 KB a second, which is 93 MiB a day. The engine cannot
  refuse a join for a pair that exists: a worker that lost its share, or
  the answer to its confirmation, joins again to replace the pair.
  Charging the join by what it writes would bound it, and so would a
  write that does not restate the node of the primary.
- A record whose upload the primary confirmed stays for ever, and the
  count of a node has no bound for those. Each needs a real object in the
  bucket and is bound by the rate alone, at 276,000 records a day.
- A chunk record is not checked against the deployments that the node
  hosts. A node keeps files of a deployment that has left it, and the
  state holds no history of placements to check them against.
- A node with more than 1,111 deployments and no archive passes 100,000
  metric files within 90 days. The primary then refuses the inventory of
  each new day.
- The number of assets and inputs that a start reads was not measured.
  The request burst of the rest assumes about 25 for an instance.
- A refused tunnel still takes the place of the tunnel that the node had,
  since the application thread replaces it before the engine decides.
- Rates by tenant settings, and a budget that a group of nodes shares.

## Not built

- Room for what an exchange holds after its opening: a later message, a
  member reply and what a service task keeps after the first engine
  step. The frame limit of one message and the 64 exchanges of a
  tunnel bound them.
- A hard bound on bytes before a message is read. If measurements show a need, a
  waiting byte allowance for messages above the guest limit is a separate
  mechanism from the queue reservation.
- Shares for the users of one tenant, and a request rate per session.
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
  the guest count refuse with `Busy` or HTTP 503.
- A sign-in moves a tunnel from the guests to the sessions and a logout
  moves it back. Full sessions refuse a sign-in with `Busy`.
- A silent guest is closed at its deadline, later with a recent message
  or an open exchange. A session is not closed.
- A listener closes a socket over the count of its address block.

The [member limit tests](../../rust/crates/runtime/tests/runtime/member_limits.rs)
run through real member tunnels, with the node of the primary and one
worker.

- A member over its requests, and one over its write bytes, is answered
  `Busy` on every tunnel of its node. Its other budgets, the other member
  and a user are not. Network progress and the answer to a log query of
  the primary still pass.
- A member over its statuses still writes its report.
- A member over the write bytes of the rest is answered `Busy` to the
  confirmation of a custody join, and no pair is written.
- A member over its tunnels is closed, and the other member connects.

The [tunnel tests](../../rust/crates/runtime/src/tunnel.rs) run under a
counting allocator. The thread that reads a write of 4,096 of the
smallest mutations asks for no more than its frame length, one change
for each mutation and 16 KiB. The thread that reads an 8 MiB log answer
of empty records and sends it on, and the same for a metrics answer of
a million gaps, asks for no more than the frame length and 16 KiB. A
write of 4,097 mutations is answered as malformed.

A [member](../../rust/crates/runtime/tests/runtime/members.rs) answers
a log query with a malformed message through a real member tunnel. The
tunnel closes, the log query is unavailable, a metrics query of two
nodes answers with a warning, the user keeps the tunnel, and the member
answers again once it reconnects.

The [worker tests](../../rust/crates/worker/src/tests.rs) answer a write
with `Busy` from an in-memory primary. The worker then sends the newest
status of the instance under the next version, and an instance behind it
waits its turn. While an instance waits, the status and the report of
the node still leave, and the next try sends them ahead of the instance.
No test runs a worker against a primary under these rates.

The [chunk tests](../../rust/crates/engine/src/integration/chunks.rs)
accept the day of a node with 300 deployments. They refuse an inventory
and a report of uploads over their counts, a file over one tebibyte and a
file over the count of its node, the last two by their laws.

The first test stops the engine thread of the tenant, so the openings
wait in the engine inbox. A stalled appender leaves them in `Tenant.pending`
under the same reservation. That path has no test with a stalled appender.
The VM suite has not run against these limits.
