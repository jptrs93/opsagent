# Rust state engine iteration

## 1. Look up entities when checking laws

[Specialist indexes](../../rust/crates/engine/src/laws.rs) resolve owners,
dependants and pinned versions. A law that needs fields reads the generated
record by ID. For example, a mount check loads the target deployment to
check its node and volume. The [view](../../rust/crates/engine/src/delta.rs)
checks the proposed operation, then the open block, then MatDB. A deletion
masks the previous value.

A plain value's space is fixed. Changing its name or directory writes a
new version under the same ID. The vault index maps a sibling key
`(space, directory, name)` to its owner. At commit the
[index](../../rust/crates/engine/src/lib.rs) reads the previous committed
version by key and takes the final version from the MatDB batch. If the
batch also prunes the predecessor, MatDB supplies its body in the prune
list. The index releases old claims before taking new ones so owners can swap
names. Intermediate versions remain available in history. The block
format needs no index fields.

## 2. Each operation group owns validation

[Submission](../../rust/crates/engine/src/submission.rs) accepts the
[generated entity and mutation unions](../../rust/crates/datamodel/src/operations.rs).
The handler checks the mutation combination before authorization.
Instance reports have their own order and ownership checks.

Ordinary entity writes and trusted internal operations prepare tentative
IDs and versions in a private [delta](../../rust/crates/engine/src/delta.rs).
[Validation](../../rust/crates/engine/src/validation.rs) has two phases.

1. `validate_change` checks each proposed value and its transition from
   the previous version.
2. `validate_proposal` checks uniqueness and relationships after all
   releases and claims have been staged. It selects shared checks by
   the series in the delta. A node access policy change rechecks existing
   placements once for the whole operation. A file deletion also checks
   versions pinned by running instances. A write of a node or of
   `ControlWrite` is checked against the control state. The
   [node laws](../../datamodel/entities/core/node.dm) `node_identity`,
   `control_member_active` and `membership` read the principals, the
   leader and the standbys of that state.

A `System.ApplyControl` write stages the control state it results in
with the pending block before the write is validated. The rest of the
block reads the staged state. Publication installs it with the head, and
a discarded block drops it. [Control replay](../../rust/crates/control/README.md)
verifies the decision, and the engine derives its
[effects](../../rust/crates/engine/src/control/effects.rs) for the same
write.

Both phases match the generated entity union exhaustively. The
[deployment checks](../../rust/crates/engine/src/validation/deployment.rs)
group transition rules, batch claims and relationship checks together.
For example, a deployment can disable its volume if the same operation
removes the last mount from another deployment, in either mutation order.
The open block accepts IDs, versions and staged keys only on success.

## 3. Each index owns its provisional keys

[Specialist indexes](../../rust/crates/engine/src/laws.rs) stage changes in
[reusable vectors](../../rust/crates/engine/src/staging.rs). Each vector
records the length accepted so far in this block. A lookup checks newer
changes first. A release hides a committed owner.

1. Stage the previous keys for release, then the final claims for all
   subjects in the operation. Validate against the complete proposal.
2. On success, `accept_operation` advances the accepted lengths. On
   rejection, `discard_operation` truncates the vectors to those lengths.
   Earlier operations remain visible.
3. When the writer abandons a block or fails before publication,
   `discard_block` clears all provisional keys.
4. On commit, MatDB calls `TenantIndexes::apply` once for the batch.
   It first clears staging, then reuses the vectors for keys derived
   from the committed records. The specialist indexes install those
   changes and retain their buffer capacity. Sync does no staging work.

[Replay](../../rust/crates/engine/src/replay.rs) checks the recorded IDs,
versions, streams and roots without repeating live admission. It uses
the same MatDB index callback as live commits. Reopening MatDB rebuilds
claims from the highest retained version of each ID, skipping tombstones.

## 4. Reconcile after each accepted operation

Each operation handler decides which operators to call. The shared
[`apply` method](../../rust/crates/engine/src/writer.rs) validates and
records the complete proposal before the handler runs its hooks. A rejected
proposal leaves no operator work behind.

Entity writes collect deployment IDs and evicted nodes. Eviction cleanup
adds affected deployments to the same set before one
[scheduler](../../rust/crates/engine/src/operators/scheduler.rs) pass on
the writer thread. Node reports identify capacity and address changes.
Instance reports reuse the lookups made for ownership checks. A secret
rotation schedules only the deployments updated in that operation.

The scheduler visits deployments in ID order until their instances settle.
It then revisits pending deployments on nodes that gained capacity.
[Placement indexes](../../rust/crates/engine/src/deployments.rs) include
accepted changes in the open block. Reservations use the exact deployment
version each placed instance pins. A pending instance can change the
resource it waits for without changing its target.

The primary records the resulting instance mutations in one core event
before admitting the next operation. An internal failure aborts the block.
Replay reads those decisions from the log.

The [invite handlers](../../rust/crates/engine/src/submission/invites.rs)
accept one create from the link holder. The user, session or node operator
records the use in a primary event before the next operation. A user
approval and its chosen grants share one administrator-authored event.
[Recovery](../../rust/crates/engine/src/operators/users.rs) replaces
credentials before the session operator closes sessions and agent invites.
Replay applies the recorded events once.

## 5. The engine owns the pending block and operator deadlines

[Writer calls](../../rust/crates/engine/src/operations.rs) use a short-lived
`WriteContext` over the accepted changes. The first accepted write fixes
the block time. Empty assessments have no effect on block numbering or time.
The [committer](../../rust/crates/engine/src/commit.rs) seals the
operations processed in a tenant turn and queues them with the
[shared appender](block-log-appender.md). The next turn for this tenant
waits for the log sync and MatDB application. The application chooses
when to sync MatDB separately.

The application supplies the clock and one timer. Read `next_wakeup()`
after every writer interaction and replace the timer even when a new
deadline is earlier. Call `wake(now)` when due. The engine checks drain
timeouts and certificate deadlines against the current clock. The
[embedding contract](../../rust/crates/engine/README.md#driving-the-writer)
covers projection, node sessions, key availability and external ACME work.

The [node operator](../../rust/crates/engine/src/operators/nodes.rs)
records connection changes, clears stale observations and cleans up
evicted nodes. The [certificate manager](../../rust/crates/engine/src/operators/certificates.rs)
tracks current and pinned route claims and schedules issuance, retry and
renewal by hostname. Startup rebuilds this state after log catch-up.

## 6. The engine owns authorization

The [runtime](../../rust/crates/runtime/README.md#exchanges-and-engine-requests) binds
a connection to an authenticated session. The [engine](../../rust/crates/engine/README.md#authorization)
resolves its owner and checks the request against the grants in effect
before that operation, including earlier accepted changes in the block.
In both trust modes users, agents, nodes and workloads submitting
core proposals need [signatures](signed-core.md) as well as
authenticated connections. Nodes also sign reports.
The engine checks the proof against the staged state. In `VerifiedWrites`,
independent replay uses [core signing records](../../datamodel/README.md#sessions-and-signing-authority)
without the reported read session. `TrustedLeader` also accepts historical
unsigned writes during replay. Control decisions and writes of the root
are authenticated in both modes.

## Possible optimisations

Measure predecessor reads before adding a reverse map to an index.
For the vault, key that map by both entity type and ID because a secret
and a plain value can share a numeric ID. Caching frequently read entities
is a separate decision.
