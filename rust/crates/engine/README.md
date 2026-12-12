# Tenant state engine

One writer owns an `Engine` and its MatDB state file. An `OpenBlock`
borrows that engine until commit or discard. The caller decides when
to cut a block and when to sync the materialisation. No server, runtime
or background writer is required.

## Write a block

After creation or log catch-up, call `engine.start_primary(node_id, time)`
once before the first live `begin`. Supply the local primary's node ID and
Unix time in milliseconds. On restart call `block.schedule_all()?` in the
first open block to reconcile current deployments and surviving instances.
A sweep that makes no changes leaves the block empty. Drop an empty block
or use it for subsequent operations.

The engine re-exports `datamodel::operations::{Entity, EntityType, Mutation}`.
Convert a generated record with `.into()` to mix types in one operation.
The wire and log codecs still use `datamodel::block::Mutation` with a
header and encoded payload.

To regenerate the unions from the repository root, run
`e2e inspect datamodel | python3 rust/crates/datamodel/generate_operations.py`.


```rust
use datamodel::block::{Block, EventHeader};
use datamodel::entities::core::{Label, Space, SpaceNumber};
use engine::{BlockLog, Mutation, Engine, OpenBlock, Operation, Result, submission};

fn add_space(
    engine: &mut Engine,
    log: &mut impl BlockLog,
    epoch: u64,
    time: i64,
    author: EventHeader,
    name: Label,
    authorize: impl FnOnce(&OpenBlock<'_>, &Operation) -> Result<()>,
) -> Result<(u64, Block)> {
    let mut block = engine.begin(epoch, time)?;
    let request = Operation {
        header: EventHeader {
            operation_group_id: submission::ENTITY_WRITES,
            ..author
        },
        changes: vec![Mutation::Create(Space {
            id: SpaceNumber(0),
            name,
        }.into())],
        signature: None,
    };
    let applied = block.submit(request, authorize)?;
    let accepted = block.commit(log)?;
    Ok((applied[0].entity_id, accepted))
}
```

- `submit` takes an authored operation and a required admission function.
  The group checks the request shape first. The admission function then
  authenticates the original request and checks permissions against the
  state before the operation. The engine checks version order, ownership
  of reports and the implemented entity laws.
  The caller must supply real authorization before accepting untrusted requests.
- `submit_secret` also takes a sealer. The sealer receives the assigned
  secret ID and plaintext. Only the sealed value reaches a mutation.
  Placement updates reuse the stored ciphertext.
- `operate` is for trusted internal producers such as genesis. Its closure
  can query the current block, then return a batch of changes or no work.
- For authored entity creates, supply ID zero. The engine assigns IDs
  from the tentative series counters. Deployment and instance IDs start
  at 2 because the node proxy uses 1. Status creates use the subject ID.
  Trusted producers supply explicit IDs for creates and clones, including
  space 0 at genesis. They can peek at `block.next_id(series)`.
- `Update { entity, version }` and `Delete { entity_type, id, version }`
  specify the version they produce. A rename writes a new version under
  the same ID. At commit the index reads the previous committed version
  and uses the final version in the batch to update name ownership.
- Rejected requests leave the open block unchanged. `Error::Scheduler`
  aborts the whole block and carries the underlying failure. Drop the
  block and resume from the committed head after resolving the cause.
  All results are tentative until `commit` succeeds.

## Entity validation

Ordinary entity writes and trusted operations share two passes in
[validation.rs](src/validation.rs). `validate_change` checks individual
values and transitions. `validate_proposal` checks uniqueness and
relationships against the complete staged operation. Both dispatch on
the generated entity union. The [deployment module](src/validation/deployment.rs)
lists the checks for a deployment and the checks on its dependants.

## Scheduling

The [scheduler](src/operators/scheduler.rs) runs synchronously after each
accepted operation. The next operation sees its decisions. The returned
mutation headers describe the caller's own writes. The primary records
its instance mutations in a separate core event in the same block.
Replay applies those events directly.

For a recreate upgrade the old instance holds its reservation until the
node confirms it stopped. For rollover the new instance can run in standby
while the old one serves. Promotion starts a drain. A drain can finish
only in a later block.

The embedding primary drives the following calls on the writer thread.

- After projecting each committed block, call
  `engine.routes_published(&changed_nodes, &removed_nodes)` before the next
  block. Pass empty slices when no routes changed. If it returns true,
  call `block.sweep_draining()?` in the next block.
- Call `block.record_applied(node_id, seq)?` when a connected node reports
  its applied routing sequence and `block.forget_node(node_id)?` when it
  disconnects. Both reconsider drains. Session progress is independent of
  block durability.
- Call `block.sweep_draining()?` on a timer as well. The timeout is 30
  seconds from the drain decision or from primary startup for inherited
  drains. A drain without published routing information waits for timeout.

## Index staging

Each specialist index keeps its committed entries and a reusable buffer
of key changes. An accepted length separates earlier operations from the
current proposal. A rejected operation truncates only the proposal.
Releases precede claims so two entities can exchange names in one write.

Use `block.view().deployment_owner(space, &name)`, `block.view().space(&label)`
or `block.view().vault_entry(&key)` to see accepted changes in the open
block. Outside a block, the corresponding committed indexes are
`engine.indexes().laws.deployments.names`, `engine.indexes().laws.names`
and `engine.indexes().laws.files`.

Dropping an uncommitted block clears staging. On commit, MatDB's
`TenantIndexes::apply` clears it before deriving changes from the published
batch. The same callback handles replay. The tree index only needs
committed state.

## Durability and recovery

The caller implements `BlockLog` to sign the proposal and durably append
the block, including any required replication. A successful append precedes
one MatDB commit for both streams. Only then does the engine return the
accepted block. An append with an uncertain outcome, a failed materialisation
or a failed sync stops further writes. Reopen and check the accepted log.

Use `sync` periodically and `close` on graceful shutdown. Dropping an engine
does no final sync. Use `open` to read the last durable MatDB root, then
`catch_up` with the matching head block and its successors. For an empty
file start with block 1. `rebuild` creates and syncs a new file from genesis.
Recovery advances one complete block at a time.

The log owner must authenticate blocks. `verify_next` checks the sequence,
epoch, mutations, stream hashes and state roots without applying a block.
`replay` and `replay_encoded` perform the same checks and materialise the
result without invoking authorization, sealing secrets or appending again.
The group hash uses the provisional additive SHA-256 calculation from the
replay benchmark. The production hash and signature protocol remain open.

## Read state

Read a generated record with `engine.latest::<Deployment>(id)`,
`engine.version::<Deployment>(id, version)` or `engine.history::<Deployment>(id)`.
Each `Version<Deployment>` has write metadata and an optional value. A
retained delete has metadata alone. `indexes().laws` exposes committed
claims, references and enabled policy IDs. `indexes().trees` holds latest
version numbers, tombstones and instance membership by deployment.
Use `block.view()` for staged name ownership, references and policy checks.

`core_tree` and `reported_tree` build the model's full trees and counts on
demand. The core tree requires the singleton system configuration.
`deployment_view` fetches the current deployment, distinct historical
versions pinned by non-final instances, those instances and their latest
statuses. A deleted deployment disappears from this view with its last
non-final instance. Full trees contain private tenant data. Viewer scoping
and node projections belong to later work.

## Scope

All 35 entity series have typed storage and replay. The authored groups
implemented here are entity writes, instance statuses, secret values,
secret placements, node reports and node statuses. Other authored groups
are rejected. The Go permission evaluator, remaining specialist operations,
full model validation, eviction cleanup beyond instance finalisation,
retention and subscriber delivery still need ports. The engine currently retains
every written version. MatDB compaction is independent of retention.
