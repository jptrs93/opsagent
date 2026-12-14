# Committed projections

The engine thread holds one viewer forest per attached tenant. The
[minimum materialised state](../../../datamodel/materialised/min_materialised_state.dm)
specifies the information needed to recompute the roots. A forest can be
discarded at any time. It has no persistence format and contributes no
bytes to a root.

## Publication

1. After catch-up, `Forest::build` reads committed records through the
   engine's version, membership and pin indexes. It uses the same branch
   renderer as incremental publication.
2. After log durability and MatDB application, pass `Committed::changes`
   to `Forest::apply` once. It replaces touched branches, including those
   affected indirectly. For instance, finalising an instance removes its
   latest status and can release a deployment version and its value pins.
   Counts replace only the affected source contributions.
3. The returned `Delta` retains the old branches until delivery. Scopes
   that stayed the same inspect just those changes. When a scope changes,
   compare visibility across unchanged branches as well. Losing access
   produces removals even when the corresponding record still exists.
4. Drop the delta. The runtime retains a scope per principal and delegation
   class, with registrations for the individual sessions. It checks expiry
   and revocation before distributing the next update.

[Viewer paths](../../../datamodel/projections/viewer_core.dm) use field
tags and entity IDs. The renderer excludes key material, instance session
records and chunk bodies. It clears secret content, password and token
hashes, WebAuthn material and invitation and recovery link keys before
a viewer leaf enters the forest. The same leaves supply one-shot reads,
streamed updates and scoped write receipts.

## Node distribution

The first cluster receiver builds a separate `NodeForest` from shared
committed deployment, instance, membership, network and ACME facts.
Node selection is independent of viewer permissions. It uses membership
and path prefixes. An assignment carries the version pinned by the
instance, and a pending instance has no node assignment. A member with
a profile receives that profile and its current version under its own
branch. The reverse profile index refreshes the affected member leaves
when an administrator edits a profile. The runtime
expects the caller to have authenticated the node.

Reports and unrelated writes advance the block sequence without changing
node paths. ACME and cluster prefix changes update independent leaves.

The [topology indexes](src/node/topology.rs) link instances to deployments,
deployments to their hosts and publishers, and policies to the deployments
they reference. Both directions of each network edge carry the policy ID
so that removing one of two matching policies preserves connectivity.

A commit refreshes affected deployments and policies first, then the
nodes whose own leaves or visibility depend on them. Rebuilding one
deployment includes its active instances and serving ordinals. Losing the
last host in a space can also change what every global host sees. An
evicted node drops out of delivery. Ingress follows the engine's dedicated
placement model.

The forest compares only the paths owned by each refreshed source. It
shares unchanged leaves and keeps previous scopes only for nodes whose
prefixes changed. A member receives the changed leaves under its scope
plus any unchanged leaves it gained or lost. Delivery still checks the
changed paths against each connected node. Startup builds all branches
from the committed facts with the same rules.
The in-process frames use typed leaves. Cluster transport encoding and
external reconciliation services are separate.

## Checks

Run `cargo test -p projection -p runtime` from the Rust workspace.
The projection fixture reopens MatDB at each step and checks that applying
the delta produces the same forest as a fresh build. It also compares
each delivered node frame against a diff of complete member snapshots. The runtime exercises
scope changes, redaction, write receipts and stream ownership through
the application exchanges.
