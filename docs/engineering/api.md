# Request handling in the Rust primary

Start with [cluster state](../../user-docs/src/routes/design/cluster-state/+page.svelte)
and the [client](../../datamodel/protocols/client/) or
[cluster](../../datamodel/protocols/cluster/) operation being changed.
Use `bunait operations datamodel` for the operation catalogue.

## Connection ownership

The [edge](../../rust/crates/edge/README.md) hands a connection to the
[runtime](../../rust/crates/runtime/README.md#exchanges-and-engine-requests).
The application tracks exchanges and correlates private calls.
The engine thread owns the tenant's committed state, validates the
[caller](auth.md) and orders the mutations. See
[connection ownership](primary-networking.md) for queues and
[exchange lifetimes](primary-protocol.md#exchange-and-request-lifetimes)
for identifier scope.

## The write log

Trace a write from [submission](../../rust/crates/engine/src/submission.rs)
through [validation](../../rust/crates/engine/src/validation.rs),
[commit](../../rust/crates/engine/src/commit.rs) and
[publication](../../rust/crates/runtime/src/engine_thread.rs).
A disconnect can discard the exchange while a submitted write still
commits. See the [write and shutdown contract](../../rust/crates/runtime/README.md#write-and-shutdown-contract).

## Subscriptions

| Consumer | Opening | After the opening |
| --- | --- | --- |
| [Commit notifications](../../datamodel/protocols/client/tunnel.dm) | `Subscribe` returns the published head. | A block number for each commit or each block touching the selected series. |
| [Viewer](../../datamodel/protocols/client/state.dm) | `SubscribeState` sends sidecars then the scoped snapshot at the same head. | Visible path changes and sidecars. Losing access removes paths. Invisible blocks can be skipped. |
| [Member](../../datamodel/protocols/cluster/connection.dm) | `Subscribe` gives standbys Full and standalone custodians Core. Remote workers receive Entities when required by custody, policy or a local request. Other workers receive Projection. | Every live block advances the position, including an empty projection delta. |

A client connection has one [subscription slot](primary-protocol.md#subscription-example)
through opening, following and stopping. `StateSnapshot` is a one-shot
read outside that slot. For a missing viewer change compare a new
snapshot at the same head and scope. Trace [session rechecks](../../rust/crates/runtime/src/engine_thread.rs),
[visibility](../../rust/crates/projection/README.md#publication) and
[delivery](../../rust/crates/runtime/src/subscriptions.rs).

For a stalled member compare its durable cursor with the selected history.
The [engine](../../rust/crates/runtime/src/node_subscription.rs) queues
replay through a published head and switches to live delivery in one
turn. The handoff can be later than the head in `Welcome`. Core and
Entities replay may skip reported-only blocks. Each batch ends with a
frame at `through`. The worker persists that position and matches the
snapshot or `CaughtUp` to the final replay cursor. Live delivery includes every block,
with an empty core event list for reported-only blocks.

A worker requesting `Entities` via `SubscriptionRequest.entities` receives a
snapshot of the full versions needed for [local reconstruction](../../rust/crates/projection/README.md#local-worker-projection).
Thereafter, one `EntityUpdate` carries both the core frame and the exact
versions entering or leaving scope. An empty change set still advances
the cursor. Other workers retain the existing defaults. Peers must agree
on the [cluster protocol version](../../rust/crates/datamodel/src/lib.rs).

A [distributor](../../rust/crates/worker/src/distribution.rs) uses the union
of worker scopes or its full standby replica. A delegated worker keeps
its leader subscription for reports and opens `Cluster.Distribute` on a
separate authenticated connection at the same control head. The listener
uses the standard length-prefixed frames, exchange 1 and ALPN
`opendeploy-projection/1`. An idle stream sends `Alive` without advancing
the view. Reconnect on control change or loss of either connection.

The [handover](../future-work/primary-replication-and-acceptance-rule.md#replication-and-publication)
binds replay cursors to the accepted branch. The protocol uses
`Rebase` for superseded history and [AcquirePrimaryMaterial](../../datamodel/protocols/cluster/primary.dm)
for standby provisioning.

[Delivery credit](../../rust/crates/runtime/README.md#node-subscriptions)
limits queued work. A slow replay pauses or returns to the log.
A slow live subscriber reconnects. Buffer release, durable receipt and
network application are separate events. Check [worker recovery](../../rust/crates/worker/README.md#application-and-recovery)
and [drain waits](route-flips-and-instance-draining.md) separately.

Run `cargo test -p runtime -p projection -p client -p worker` in `rust/`.
The [replay tests](../../rust/crates/runtime/src/node_subscription/tests.rs)
cover concurrent publication, idle handoff, range checks and overflow.

## Node enrolment

The [enrolment protocol](../../datamodel/protocols/client/enrollment.dm)
runs on the public listener. The [worker](../../rust/crates/worker/src/enrollment.rs)
checks the invited authority. See [signed node invitations](signed-core.md#node-invitations)
for registration, possession proofs and approval. Trace issuance and renewal through the
[primary](../../rust/crates/runtime/src/enrollment.rs) and the
[member listener](primary-networking.md#worker-listener).
