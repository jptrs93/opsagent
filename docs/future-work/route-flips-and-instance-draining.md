# Route flips and instance draining

**Implemented in the Rust primary · 14 December 2026.** The runtime
tracks which worker sessions still need to apply a route withdrawal.
The scheduler receives released instance IDs. The live mTLS handshake
remains part of [cluster integration](primary-protocol.md#integration-limits).

## When can the old instance stop?

During a rolling upgrade the scheduler promotes a replacement from
`RunStandby` to `RunServing` and moves the old instance to `RunDraining`.
Workers may still route traffic to the old instance. The scheduler must
decide when to move it to `Terminate`.

The wait protects clients on a worker that is behind and that dial the
inbound address directly. Without it their new connections fail until the
worker applies the change. The wait gates the termination alone. It never
delays the promotion.

### Terms

| Term | Meaning |
| --- | --- |
| Worker | A node that receives its projection from the primary and reports what it applied. |
| Session | The connection that holds the frame stream of a worker. A worker has one session at a time. |
| Serving entry | The entry of the [route tree](../../datamodel/projections/node_projection_tree.dm) that names a node serving an ordinal of a deployment. Its path holds the space, the deployment, the ordinal and the node. |
| Target | An instance is a target while an entry directs traffic to it: the serving entry of its ordinal and node, or its ordinal in the DNS entry of its deployment. |
| Route flip | A block that removes a draining instance as a target. |
| Drain | One instance in `RunDraining`, with the block that decided it. |
| Wait set | The sessions a drain still waits for. |
| Release | The statement that a drain's wait set is empty. |

### What a drain depends on

A drain depends on the entries that made its instance a target. Two other
changes under the routes branch do not concern it.

- A placement entry appears or leaves, for this deployment or another.
- A worker gains or loses visibility of an entry that remains.

The scheduler can make several decisions while building a block. Workers
see the final projection of the block alone. A route that changes from A
to B and back to A in one block needs no acknowledgement.

## Current behaviour

### Go

At [block publication](../../backend/storage/primarydb/state/write.go)
the primary takes the projection changes and updates the scheduler before
it notifies subscribers. [NodeRouteChanged](../../backend/lib/projection/fold.go)
checks for a snapshot or a change under the routes branch of the node's
projection. The [scheduler](../../backend/storage/primarydb/state/scheduler.go)
keeps two sequence numbers per reporting node.

- `routeChanged[node]` is the latest block that changed any route the node takes.
- `applied[node]` is the highest sequence the node reported applying successfully.

For a drain decided in block D, every reporting node with
`routeChanged[node] >= D` must have `applied[node] >= routeChanged[node]`
before the drain can finish early. The [session handler](../../backend/app/primary/clusterhandler/session.go)
ignores failed reconciliations. A persisted or sent frame is no evidence
of a successful apply.

Nodes that have never reported do not hold a drain. A disconnect removes
the node's progress. On reconnect the worker receives a snapshot. The
[Go barrier tests](../../backend/storage/primarydb/state/barrier_test.go)
state these policies.

### Rust

The [node forest](../../rust/crates/projection/src/node.rs) compares the
committed projections on either side of a promotion. The [drain tracker](../../rust/crates/runtime/src/drains.rs)
waits for sessions that took a withdrawn target, including a subscribed
session that has yet to send its first report. Unrelated changes leave
each wait set alone. A promotion that keeps its target can finish draining
in the next block without a report.

### Which promotions flip a route under the present laws

Three facts limit the cases. Go has the same limits: its
[deployment rules](../../backend/lib/deployrules/rules.go) refuse a change
of the node and its scheduler uses ordinal 0 alone.

- A deployment has one node, fixed after creation (`fixed_after_creation`
  of the placement in the [deployment model](../../datamodel/entities/core/deployment.dm),
  refused in [validation](../../rust/crates/engine/src/validation/deployment.rs)).
- The scheduler uses ordinal 0 alone and places each replacement on the
  node of the deployment.
- The [node forest](../../rust/crates/projection/src/node/topology.rs)
  keys a serving entry by ordinal and node, and renders each instance from
  the configuration of its own version.

Every promotion is a promotion on one node. The networking mode can
change between versions, and a host-mode instance contributes no route.

| Old instance | New instance | Serving entry in the promotion block |
| --- | --- | --- |
| Virtual | Virtual | Kept. The old and the new instance produce the same entry. |
| Virtual | Host | Removed. A route flip on one node. |
| Host | Virtual | Added. The old instance was no target. |
| Host | Host | None before or after. |

The [projection tests](../../rust/crates/projection/src/tests.rs) cover
all four combinations and simultaneous loss of visibility.

The cross-node rollover of [the networking document](../engineering/networking.md#cross-node-rollover)
describes a mechanism that no write can reach.

### Where the Go rule couples independent rollouts

| Block or report | What happens |
| --- | --- |
| 100 | Deployment A switches destinations. Workers 1 and 2 need new routes. |
| 101 | Unrelated deployment B switches destinations. Workers 3 and 4 need new routes. |
| Report | Workers 1 and 2 have applied 100. Worker 3 has applied 101. Worker 4 is still at 99. |

The Go rule keeps A draining because worker 4 has a route change at or
after 100. A later change for B on worker 2 raises the sequence that A
waits for, after worker 2 applied A's switch. A placement entry of any
deployment has the same effect. Under steady change in a large cluster
the condition may never hold at one instant, and drains run to the
timeout. A promotion that keeps its serving entry waits for these
unrelated changes alone.

## Origin of the design

Stated by the user on 14 December 2026:

- The design allows a deployment to move between nodes and an ordinal to
  be served from several nodes. The scheduler part of the design works
  for that future state.
- A hook at publication that updates scheduler state "feels a little
  unclean".
- A release that is an ordinary queued request competes with every other
  request for its block. This is not a deal breaker.
- The design below is accepted ("I think I'm happy with this", and later
  "it's extensible for that future state").
- "We should not handle state that cannot exist, and we don't need to
  handle state of arbitrary future schedulers of unknown behaviour." The
  fallback of the node forest is removed on this ground.

Proposed by the assistant and accepted as part of that design:

- The drain tracker beside node publication, the release, and the place
  of the release before the queued requests of the tenant's turn.
- One required sequence per drain, the block of its decision.
- The removal of the fallback of the node forest.

Found by the review of another thread on 14 December 2026 and taken into
the design:

- A promotion on one node can flip a route, when the networking mode
  changes from virtual to host.
- A wait belongs to a session and not to a node.
- A release makes the wake step run when no timer is due.
- The termination need not be the first event of its block.

The implementation follows the policies below. The placement law and
the scheduling of several ordinals remain separate decisions.

## The chosen design

### Where each fact lives

| Fact | Place | Lifetime |
| --- | --- | --- |
| Which instances are draining, and since when | The `drains` index of [TenantIndexes](../../rust/crates/engine/src/lib.rs), from committed state | Rebuilt on open |
| The released instances and the deadline of each drain | The engine scheduler | Memory |
| The wait set of each drain and the releases not yet passed to the engine | The drain tracker, in the tenant's state on its engine thread, beside the node streams | Memory |
| What each worker was sent | The node forest, while a worker is subscribed | Memory |

The engine retains node observations for other operators. Worker routing
progress and projection subscription identity live entirely in the runtime.

### What the tracker relies on

The block that moves an instance to `RunDraining` is the block that
removes it as a target, or the instance stays covered by an entry of its
successor. One block D per drain then suffices.

- The scheduler writes both halves of a promotion in one event.
- The node forest publishes a serving entry for a node with a serving
  instance alone. Its fallback, which publishes a draining instance while
  the ordinal has a standby and no serving instance, is removed. The
  scheduler writes no such state.
- The design holds no rule for a state the scheduler does not write. A
  scheduler change that separates the two blocks changes this design.

### The drain tracker

The tracker holds one entry per drain: the instance, the block D of its
decision and its wait set. The engine thread of the tenant is the only
thread that reads or writes it.

1. **Publication of block D.** The rule for each instance that entered
   `RunDraining` in D has two parts.
   - Block D removed the instance as a target: its serving entry left the
     tree, or its ordinal left the DNS entry.
   - The wait set is then the sessions subscribed at D whose workers took
     the routes of the deployment before D. A worker takes the routes of
     a deployment as a whole, so the rule needs nothing finer per
     ordinal.

   When D removed nothing the wait set is empty. A worker that lost
   visibility in D of an entry that remains is in no wait set. A worker
   that lost visibility in D of a removed entry is in the set, because it
   took the routes before D.
2. **A report of a worker.** A clean report with applied sequence S
   removes its session from the wait set of every drain with D at or
   before S. A drain decided after S keeps the session. A report with a
   reconciliation error changes nothing.
3. **The end or replacement of a session.** The session leaves every wait
   set. A late report or disconnect from a replaced connection matches no
   member and leaves the waits of the new session intact.
4. **An empty wait set.** The drain is released, at publication or later.
5. **The instance leaves draining.** The entry is deleted.

The tracker needs no progress per worker. The engine thread creates the
wait set of D in the step that sends the frames of D. A report that
covers D arrives after the set exists. A scan of the entries serves a
report. A reverse index follows only if the number of simultaneous drains
makes the scan expensive.

```text
drain A, decided at 100, waits for workers 1 and 2
drain B, decided at 105, waits for workers 2 and 3
worker 2 reports 100   leaves A, stays in B
worker 2 reports 105   leaves B
```

### The path of a report

1. The worker sends `NetworkStatus` on its tunnel, under its existing
   operation ID.
2. The application thread that holds the connection decodes the message
   and checks the exchange. The node identity comes from the
   authenticated connection.
3. The application thread sends it to the inbox of the tenant's engine
   thread, as it sends every other node call.
4. The engine thread updates the tracker when it takes the message from
   its inbox, and sends the empty reply. This holds while a block of the
   tenant awaits its sync. The message does not enter the tenant's request
   queue or the engine. Nothing is written to the block log.

### The release

1. The engine thread marks the drain released and the tenant ready. A
   tenant with a pending release is ready when it has no queued request.
2. The tracker holds pending releases while a block of the tenant is in
   flight.
3. The tenant's next turn begins with the [wake step](../../rust/crates/runtime/src/engine_thread.rs)
   of the engine, before any queued request. A pending release makes the
   wake step run when no [timer](../../rust/crates/engine/src/operations.rs)
   is due. The scheduler reconciles the deployment of each released
   instance and writes the termination.
4. The scheduler terminates a draining instance when it is released or
   when its deadline passes, 30 seconds after acceptance. The startup
   sweep treats inherited drains as already released.

The scheduler processes releases before the queued requests of the turn,
and the termination shares their block. Other operators also write in the
wake step, so the termination is not always the first event. Two
conditions delay it.

- A block of the tenant is in flight. The termination waits for its sync
  and enters the block after it.
- Other tenants of the engine thread are ready. The loop runs one ready
  tenant per pass.

A drain with an empty wait set at publication of D ends in block D + 1.

### What triggers what

```text
write ──► scheduler in the block ──► promotion (old: RunDraining)
                                          │ seal, append, sync
                                          ▼
                     MatDB commit ──► drains index
                                          │
                                          ▼
     publication ──► node forest ──► frames to workers
                          │
                          └──► drain tracker: wait set of each new drain
                                          ▲                 │ empty
        report of a worker, session end ──┘                 ▼
                                             release, tenant ready
                                                            │
                                                            ▼
                             wake step of the next turn ──► Terminate
```

### Policies

- **A later change never reopens a wait.** A draining instance has no
  transition back to `RunServing`. When the route returns to its node,
  the node directs the inbound address to the serving instance there. If
  A hands over to B in block 100 and B to C in block 105, a worker that
  applied 100 owes nothing to A and can still hold B.
- **An earlier removal is not retained.** A worker that lost visibility
  before D owes nothing. It loses visibility when its workload in the
  space ended or a policy removed its reach. Its traffic to the instance
  is not traffic to preserve.
- **A worker without a session does not hold a drain.** This keeps the
  Go policy and the first refinement of
  [the rollover barrier at scale](networking.md#the-rollover-barrier-at-scale).
  With no subscribed worker the node forest does not exist, the wait set
  is empty and the drain is released.
- **A withdrawn address gets the same wait.** A promotion from virtual to
  host networking withdraws the inbound address. The rule of the wait set
  covers it without a special case. Immediate termination in this case is
  a separate decision and is not taken.
- **Restart.** No projection session survives a primary restart. The
  startup sweep moves inherited drains to `Terminate` before processing
  requests. Reconnecting workers receive fresh snapshots. Standby
  promotion still follows the normal readiness rules.

### The future state

The scheduler's rule is per instance: terminate a draining instance when
it is released or its deadline passes. Nothing ties it to a promotion, an
ordinal or a node. Each form of draining meets the same rule.

| Form | What block D removes | Wait set |
| --- | --- | --- |
| Rollover on one node, virtual to virtual | Nothing | Empty |
| Rollover on one node, virtual to host | The serving entry and the ordinal in DNS | The sessions that took the routes |
| Rollover onto another node | The serving entry of the old node | The sessions that took the routes |
| Rolling recreate of one ordinal | The serving entry and the ordinal in DNS | The sessions that took the routes |
| Scale-down through draining | The serving entry and the ordinal in DNS | The sessions that took the routes |

A rolling recreate needs no new signal. The scheduler waits for the
release, then for the old instance to stop, then places the replacement
and moves to the next ordinal.

### Implementation and tests

- [Publication](../../rust/crates/runtime/src/engine_thread.rs) starts waits
  after commit. The same loop handles progress independently of log sync.
- [Session tests](../../rust/crates/runtime/src/drains.rs) cover overlapping
  waits, partial progress, failed reconciliation, stop and replacement.
- [Runtime tests](../../rust/crates/runtime/tests/runtime/members.rs) exercise
  both kinds of rollover, the binary exchanges, disconnect ordering and
  acknowledgements while the appender holds a block.
- [Scheduler tests](../../rust/crates/engine/src/integration/scheduler.rs)
  cover release, timeout and restart.

## Considered and not taken

| Form | Reason |
| --- | --- |
| The Go rule | It waits for unrelated changes. It holds session facts in the engine and enters the write path on each report. |
| A MatDB index for the affected workers | An index is a function of committed state. It cannot hold what a worker applied, and it would repeat the scope rules of the forest. |
| Scheduler hooks on the write pathways | They run on intermediate decisions of a block that can be discarded. Workers see the final projection alone. |
| A hook at publication that updates scheduler state | The scheduler would hold facts of sessions. The tracker keeps them where they arise and sends the conclusion. |
| A routing index owned by the engine | A second implementation of scope and serving rules. The lazy node forest suffices, because a worker without a session holds no drain. |
| A required sequence per worker and a reverse index | One sequence per drain suffices. Draining instances are few and a scan of the entries serves a report. |
| The release as a queued request | It would wait behind the queue of the tenant, for several blocks under load. |
| A wait set keyed by node | A late disconnect from a replaced connection would end the waits of the new session. |
| The fallback of the node forest, or a rule for it in the tracker | It serves a state the scheduler does not write. |
| Releasing every drain at publication as a first step | A promotion from virtual to host flips a route under the present laws. |

## Open points

- **Entries of later balancing.** The ready set and the service address
  will direct traffic to an instance. The definition of a target then
  includes them.
- **The pace of a rolling recreate.** Each ordinal waits for its release.
  A worker that is behind costs up to 30 seconds per ordinal. The
  liveness window matters at that point.
- **Liveness window.** The first refinement of the barrier at scale drops
  a connected worker that applies nothing within a short window. The
  tracker is the place for it. Deferred until there is a policy for a
  stalled worker.
- **Scale-down.** A retired instance goes to `Terminate` at once. That
  suits a stopped deployment. A scale-down goes through `RunDraining` to
  use the wait.
- **What a report covers.** In a rollover onto another node the new node
  claims the inbound address. A report states that the network was
  applied. It may need to state that the whole frame was applied,
  instance rows included.
- **Placement per ordinal.** The scheduler assumes one node and ordinal 0
  in its host lookup, its eviction check and its version comparison. That
  work is outside this design and does not touch draining.
