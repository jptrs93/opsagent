# Rust implementation map

The [design introduction](../user-docs/src/routes/design/introduction/+page.svelte)
describes the system. Use this supplement to find the contracts and code
behind each part of that design. Open the [primary runtime diagram](engineering/rust-primary.html)
in a browser to trace a read, write, sign-in or upload across threads.

| Design article | Contract | Implementation |
| --- | --- | --- |
| [Cluster state](../user-docs/src/routes/design/cluster-state/+page.svelte) | [Block](../datamodel/block/block.dm), [minimum materialised state](../datamodel/materialised/min_materialised_state.dm), [projections](../datamodel/projections/) | [Engine](../rust/crates/engine/README.md), [runtime](../rust/crates/runtime/README.md), [projection](../rust/crates/projection/README.md) |
| [Control and leadership](../user-docs/src/routes/design/cluster-state/+page.svelte) | [Control sequence](../datamodel/entities/core/control_write.dm), [control entities](../datamodel/control/), [control material](../datamodel/protocols/cluster/primary.dm) | [Control replay](../rust/crates/control/README.md), [decisions](../rust/crates/engine/src/control.rs) and [their effects](../rust/crates/engine/src/control/effects.rs), [standby replication](../rust/crates/runtime/src/replication.rs), [handover tests](../rust/crates/runtime/tests/runtime/handover.rs) and [host responsibilities](future-work/primary-replication-and-acceptance-rule.md#rust-implementation). Self-hosted startup defaults to one leader. A production path that promotes a standby is **planned**. |
| [Subscriptions](engineering/api.md#subscriptions) | [Client views](../datamodel/protocols/client/state.dm), [member history](../datamodel/protocols/cluster/connection.dm) | [Viewer delivery](../rust/crates/runtime/src/subscriptions.rs), [replay and handoff](../rust/crates/runtime/src/node_subscription.rs), [worker cursor](../rust/crates/worker/README.md#core-history-and-custody) |
| [Access control](../user-docs/src/routes/design/access-control/+page.svelte) | [Access laws](../datamodel/entities/core/authz.dm), [session and signing records](../datamodel/README.md#sessions-and-signing-authority), [sign-in](../datamodel/protocols/client/authentication.dm) | [Authentication guarantees](engineering/auth.md), [signed core replay](engineering/signed-core.md), [application services](../rust/crates/application/README.md) |
| [Deployments](../user-docs/src/routes/design/deployments/+page.svelte) | [Instance lifecycle](../datamodel/entities/core/instance.dm), [machine contract](../datamodel/reconciliator_contract/contract.dm) | [Scheduler](../rust/crates/engine/src/operators/scheduler.rs), [worker](../rust/crates/worker/README.md), [machine reconciler](engineering/engine.md) |
| [Networking](../user-docs/src/routes/design/networking/+page.svelte) | [Node paths](../datamodel/projections/node_projection_tree.dm), [worker exchanges](../datamodel/protocols/cluster/connection.dm) | [Topology and route application](engineering/networking.md) |
| [Values and assets](../user-docs/src/routes/design/values-and-assets/+page.svelte) | [Secrets](../datamodel/entities/core/secret.dm), [custody entitlements](../datamodel/control/policy.dm), [asset content](../datamodel/entities/core/asset_content.dm) | [Key custody](engineering/secrets.md), [key reconciler](../rust/crates/engine/src/custody/reconcile.rs), [asset transfer](engineering/primary-asset-content.md) |
| [Logging](../user-docs/src/routes/design/logging/+page.svelte) | [Queries](../datamodel/protocols/client/observability.dm), [archive](../datamodel/protocols/cluster/archives.dm) | [Worker storage and queries](../rust/crates/worker-logs/README.md), [metric sampling](engineering/metrics.md) |

## Tracing a change

- For a rejected edit, start at the [operation graph](../datamodel/protocols/client/),
  follow the [runtime dispatcher](../rust/crates/runtime/src/dispatch.rs)
  and check [submission](../rust/crates/engine/src/submission.rs) against
  the law that owns the decision.
- For a committed edit missing from a browser, compare a new snapshot
  with the [subscription](../rust/crates/runtime/src/subscriptions.rs) at
  the same head and scope. Check the [browser build](../frontend-rust/README.md)
  against the same generated model.
- For a committed edit missing on a machine, check [the member subscription](engineering/api.md#subscriptions),
  then trace the [projection](../rust/crates/projection/src/node.rs),
  [worker translation](../rust/crates/worker/src/desired.rs) and
  [child process messages](../rust/crates/worker/src/pipe.rs).
  Track receipt, persistence and network application separately.
