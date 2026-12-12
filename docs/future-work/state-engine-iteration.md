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
   the previous version. For example, `Node.primary_not_drained` forbids
   draining or evicting a node whose proposed roles include Primary.
2. `validate_proposal` checks uniqueness and relationships after all
   releases and claims have been staged. It selects shared checks by
   the series in the delta. A node access policy change rechecks existing
   placements once for the whole operation. A file deletion also checks
   versions pinned by running instances.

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

The [scheduler](../../rust/crates/engine/src/operators/scheduler.rs) runs
on the writer thread. Entity writes collect affected deployments and
capacity changes during their first validation pass. Status submissions
reuse the instance lookups made for ownership checks. Both call the same
reconciliation logic after the complete operation succeeds.

The scheduler visits deployments in ID order until their instances settle.
It then revisits pending deployments on nodes that gained capacity.
[Placement indexes](../../rust/crates/engine/src/deployments.rs) include
accepted changes in the open block. Reservations use the exact deployment
version each placed instance pins. A pending instance can change the
resource it waits for without changing its target.

The primary records the resulting instance mutations in one core event
before admitting the next operation. An internal failure aborts the block.
Replay reads those decisions from the log. Route publication, node
acknowledgements, startup and timers have separate
[entry points](../../rust/crates/engine/README.md#scheduling).

## Possible optimisations

Measure predecessor reads before adding a reverse map to an index.
For the vault, key that map by both entity type and ID because a secret
and a plain value can share a numeric ID. Caching frequently read entities
is a separate decision.
