# Committed projections

The engine thread holds one viewer forest per attached tenant. The
[minimum materialised state](../../../datamodel/materialised/min_materialised_state.dm)
specifies the information needed to recompute the roots. A forest can be
discarded at any time. It has no persistence format and contributes no
bytes to a root.

The renderer uses [typed views](../../../datamodel/README.md#rust-entity-records)
for lookups such as the space of a pinned deployment or the size and
digest of an asset. A secret leaf copies only its unredacted record.
The ciphertext and value remain outside the forest.

A secret, plain value or asset exposes its latest and pinned content at
`[…, id, 2, version]`. Its current directory entry, when present, lives
at `[…, id, 3]` and carries its own write metadata. Renaming a file
replaces this entry without changing the content branch or its pins.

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
4. Drop the delta. The runtime retains a scope per user or service
   account and delegation class, with registrations for the individual
   sessions. It checks expiry
   and revocation before distributing the next update.

[Viewer paths](../../../datamodel/projections/viewer_core.dm) use field
tags and entity IDs. The renderer excludes private key bytes, instance session
records and chunk bodies. Secret content and raw bearer tokens are never
part of a viewer leaf. Authorised viewers receive session token hashes
for complete revocation proposals. Only the owner and administrators
acting in person receive the user's WebAuthn handle. The same leaves supply one-shot reads,
streamed updates and scoped write receipts. The [node inventory](../../../datamodel/entities/core/node.dm)
lists IDs only and requires cluster view in addition to node visibility.

Ingress is a separate resource at `[2, space, 9, ingress_id]`. Its target
deployment determines the space and the deployment view permission needed
to see it. A change of target also rechecks access to the hostname's ACME
attempts. A certificate reference pins its secret version independently
of workload assignments. Secret content stays outside the viewer.

## Scoped authorisation evidence

The [authorisation cursor](src/authorisation.rs) receives a published
engine and the caller's permissions at that position. Keep one cursor
per caller and scope. The first result is a complete map of fact hashes.
Later results contain only changed hashes and removals. Recheck access
on every publication. On withdrawal discard the caller's view. Discard
the cursor on reconnect or branch replacement.

A reader checks each update against an authenticated block reference
before replacing the installed set. It needs the records themselves to
evaluate permissions. This is an in-process facility exercised by the
[runtime tests](../runtime/tests/runtime/authorisation.rs). Worker
subscription modes are unchanged.

## Node distribution

The first cluster receiver builds a separate `NodeForest` from shared
committed deployment, instance, membership, network and ACME facts.
Node selection is independent of viewer permissions. It uses membership
and path prefixes. An instance assignment carries the version pinned by
the instance, and a pending instance has no node assignment. A member with
a profile receives that profile and its current version under its own
branch. The reverse profile index refreshes the affected member leaves
when an administrator edits a profile. The runtime
expects the caller to have authenticated the node.

Unrelated writes still advance the projection sequence. The node's own
inventory is part of its projection. A remote custodian derives its duties
from [redacted history](../worker/README.md#core-history-and-custody). ACME and cluster prefix changes update independent leaves.

[Network topology](src/node/topology/network.rs) derives edges from
serving, standby and draining instances. Resolve each source version's
outbound declarations against active destination placements. Require a
matching inbound policy for a cross-space path. The policy can change
independently of the source version. Shared hosts do not merge the
permissions of their individual instances.

Recompute affected paths when a placement, pinned input or policy
changes. A worker receives the peer, placement and allowed traffic
information for its own edges. A remote deployment's private
configuration stays outside that view. An evicted node drops out of
delivery.

The current target's placement node receives the latest matching
`NodeIngress` at `[2, node, 7, ingress_id]`, even for a stopped deployment.
An instance pinned to an old deployment version cannot retain an old
ingress. The listener selectors resolve against the node's reported host
addresses. Changes to the addresses, placement or ingress refresh the
node's listeners, peer scope and matching ACME attempts together.

The forest compares only the paths owned by each refreshed source. It
shares unchanged leaves and keeps previous scopes only for nodes whose
prefixes changed. A member receives the changed leaves under its scope
plus any unchanged leaves it gained or lost. Delivery still checks the
changed paths against each connected node. Startup builds all branches
from the committed facts with the same rules.
The in-process frames use typed leaves. A `NodeFrame` has a place for
the control sequence, which the runtime fills for a Projection worker.
Cluster transport encoding and
external reconciliation services are separate.

## Local worker projection

In Entities mode the [selector](src/entities.rs) tracks an exact set of
(type, ID, version) keys per member. An index of instance assignments
limits selection to that worker. A newly relevant version is sent in full
once. Losing its last instance assignment withdraws the version even if
it remains live elsewhere.
Pending and finalised instances have no assignment. Terminating ones
continue to pin their version. The node and its assigned profile are
included at their current versions.

For a distributor the selector takes the union of these sets. It includes
every earlier node version when a member enters scope. One replay checks
the combined scope and tracks profile history separately for each member.
Each downstream subscriber keeps a cursor for changes to its own leaves.

Core replay sends Ingress records in full. A worker can select
its own publications without requesting the full deployment of an
unassigned target.

The [worker builder](src/node/topology/local.rs) replays common facts
in block order. Historical frames can skip reported-only blocks. After
the snapshot, each update must advance exactly one block.
It uses the full versions at the handoff head, checks
that the expected versions are present, and derives its own assignments,
peers, routes, DNS, ingress, ACME and policy leaves. It shares policy,
publisher and scope rules with the primary. An unrelated block advances
the cursor without changing the local leaves. If topology changes, it
rebuilds from current and pinned inputs and diffs the result locally.
This first implementation favours comparison against the primary over
incremental indexing on the worker. Large-cluster cost remains unmeasured.

Deployment pins, peer addresses and volume targets travel in `unredacted`.
The builder compares them with the assigned version's unredacted partition
and checks every private index against its declared list. Only
the full deployment discloses the environment bindings and mount paths.

The [worker subscription](../worker/src/subscription.rs) checks
[core state transitions](../engine/README.md#redacted-core-state) before
passing frames to the builder. A structural mismatch ends the subscription.
The builder checks each supplied full version against the body commitment
derived from `unredacted` and `commitments`. The [authenticated verifier](../../../docs/engineering/signed-core.md)
can check author signatures and visible permissions before rendering.
Freshness remains external. The
[replay comparison](src/tests/entity_replay.rs) checks each member's
result against a fresh primary snapshot through placement, policy,
rollout and eviction changes.

## Checks

Run `cargo test -p projection -p runtime` from the Rust workspace.
The projection fixture reopens MatDB at each step and checks that applying
the delta produces the same forest as a fresh build. It also compares
each delivered node frame against a diff of complete member snapshots. The runtime exercises
scope changes, redaction, write receipts and stream ownership through
the application exchanges.
