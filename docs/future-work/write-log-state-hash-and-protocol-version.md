# Write log state hash, snapshots, and protocol version

The [block model](../../datamodel/block/block.dm)
defines a state root for each partition and a leader signature over
the block seal. The [Rust engine](../../rust/crates/engine/README.md)
already checks provisional state roots. The production digest, signature
protocol and version activation remain open.

Before settling the state root, review the [verification claims for
scoped subscribers](spaces-and-scoped-subscriptions.md#4-verification-and-the-state-root).
The first edition retains all materialised versions and history.

## State hash

### When a state hash is needed

| Goal | What the receiver checks |
|---|---|
| Replay from genesis | Follow the block chain, verify the writes and apply the rules in effect at each position. |
| Compare two independent replays | Compare state roots at the same block. |
| Start from a snapshot or drop earlier blocks | Recompute the roots of the snapshot and check them against an authenticated checkpoint. |
| Verify a subset of a group independently | A separate partial proof would be needed. The base design delegates verification to a holder of the full state. |

### Forms

The [state hash design](../engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
uses an incremental set hash per entity type. It binds an entity version
to the original bytes of its write metadata and value. Each partition hashes
series digests in type order, including any series that retains only
counter information. A holder can check one series given the digests
of the others. The group hash is independent of
presentation paths and physical storage.

### Who vouches

A signed root identifies the state a signer accepted at a block. Checking
the transition from the preceding state requires the writes and the
rules for applying them. The leader signs the seal in the target design.
The additional trust required to start without replaying from genesis
remains open.

- Existing followers or a witness could check each transition and
  co-sign checkpoints. This requires an available second party.
- An enrolling user's client that already holds verified state could sign
  the block number and roots when approving a new node.
- A recursive proof would require expressing the transition rules in a
  proof system. Its cost puts it outside the current plan.

### Proofs for partial state

The [node projection](node-projection-tree.md#the-projection-tree-as-a-local-concern)
is derived locally from core. The seal has no projection root. A verifier
follows the full stream it checks. A worker receives the changes relevant
to its scope. Author signatures on events are planned.
Entity leaves carry write metadata.

If [partial verification](entity-state-trees.md#proofs-for-a-scoped-reader)
is needed, specify how a worker checks completeness, freshness and the
transformation from base entities to its assigned scope. Evidence that
a single version was accepted once cannot establish any of those alone.

## Committed state

The same log and protocol rules must yield the same retained entities
and counters at a given block. The state includes retained versions,
instances and reported statuses. It excludes derived views, search
indexes, node projections, network maps and local tables such as
`asset_store`. The provisional Rust series digest binds the next ID and
both pruned counts even when no retained rows remain.

A consumer can recompute a derived view if it has the inputs. Other
options for checking remote results include a separate commitment to
the output or a witness that independently recomputes it. A commitment
alone describes what the producer supplied.

## State and versions

The [viewer projection](../../datamodel/wire/block_frame.dm) can omit
history that a recovering primary must retain. A commitment covers the
[minimum materialised state](../ubiquitous-language.md#minimum-materialised-state).

### Prune rules

The [model](../../datamodel/materialised/retention.dm) makes the prune
explicit and derives the removals. A dedicated block contains one signed
`System.Prune` event that affects both partitions. Replay uses the preceding state,
the block time and the applicable protocol rules. An earlier block keeps
its original semantics. Rollback can select only a retained version.

The [implementation work](areas-of-work.md#pruning-and-retention)
includes authenticating the original replacement time of a pinned version
when its immediate successor has already been pruned.

## Protocol version

The proposed protocol version selects the rules for applying writes,
including retention, delete cascades, derived counters and state hashing.
It is distinct from a software release and from the block's data model
version, which selects the encoding. A compatible payload extension
alone need not change the rules.

### Activation per cluster

- Define each version globally. Record its activation in each cluster's
  log so an exported log can be replayed without external configuration.
  A change at global position M would apply from M+1.
- Include the active version in the committed state. Versions increase
  and can skip intermediate releases. A reader encountering an unknown
  version stops before applying writes under it.
- Evaluate rules solely from logged inputs. A time-based rule uses the
  recorded time. Local clocks, configuration and derived tables cannot
  affect the result.
- Install compatible readers first. Nodes would report the highest
  version they support. The primary would refuse activation until all
  required nodes support it. The upgrading user would sign the change.
- Retain implementations of all versions still needed for replay.
  A trusted checkpoint can bound how far back replay must reach.

### Existing clusters

The proposed migration treats history before the first version record
as protocol version 1. The introducing release would write the initial
record on startup. Check that existing clusters rebuild identically
before adopting this rule.

## Open questions

- Which blocks carry state roots, and which parties must endorse them?
- How are the position and protocol version encoded in the commitment?
  Should the production scheme keep the provisional counter encoding? How is the snapshot's model version table
  authenticated?
- Which checks run in a browser, CLI, worker or dedicated verifier?
  Which clients need their own implementation of the transition rules?
- Who authorises the first version change before user signatures exist?
  How does activation work for disconnected nodes and skipped releases?
- How will a redacted verifier authenticate dependencies across streams?
