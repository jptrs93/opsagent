# Write log state hash, snapshots, and protocol version

The [Go write log](../engineering/api.md#the-write-log) has separate
hash chains for core and reported events. The [block model](../../datamodel/block/block.dm)
also defines a state root for each stream and a leader signature over
the block seal. Production state roots, signatures and protocol version
activation remain to be implemented.

## State hash

### When a state hash is needed

| Goal | What the receiver checks |
|---|---|
| Replay from genesis | Follow the block chain, verify the writes and apply the rules in effect at each position. |
| Compare two independent replays | Compare state roots at the same block. |
| Start from a snapshot or drop earlier blocks | Recompute the roots of the snapshot and check them against an authenticated checkpoint. |
| Verify a subset of a group independently | A separate partial proof would be needed. The base design delegates verification to a holder of the full state. |

### Forms

The [state hash design](refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
uses an incremental set hash per entity type. It binds an entity version
to the original bytes of its write metadata and value. Each stream hashes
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
to its scope. The block consumer checks author signatures on events.
Entity leaves carry write metadata.

If [partial verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification)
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

The [Go state trees](entity-state-trees.md#what-a-frame-leaves-out)
distinguish the retained state from the subset sent to a viewer.
Deployment history comes from materialised tables. Marking a version
as outside the view leaves it in history. The data model determines
whether an update replaces the previous value or keeps earlier versions.
The Rust replay uses an entity ID and version within an entity series.

### Prune rules

In the Go service, final instances, deployment versions and their status
histories stay in the tables. Deleting a secret, plain value or asset
removes its versions. A status for an instance absent at the end of the
event leaves no row. The [Rust retention workload](refining-the-engine.md#tenant-data-and-retention)
models soft deletes and later pruning by age.

A rule that removes state must be reproducible during replay and after a
snapshot restore. Decide how to retain pinned versions, which histories
to limit by age or count, and how rollback interacts with those limits.

## Derived rules or explicit removals

The preferred design derives removals from logged state under a named
protocol version. Every verifier must implement the rule, including
which other keys it reads. A single write may remove several keys.
Explicit removal events would require a way to name individual versions
and one logged change per removal. Earlier logs would still need their
original rules. The production retention rules remain open.

## Protocol version

The proposed protocol version selects the rules for applying writes,
including retention, delete cascades, derived counters and state hashing.
It is distinct from a software release and from the block's data model
version, which selects the encoding. A compatible payload extension
alone need not change the rules.

### Activation per cluster

- Define each version globally. Record its activation in each cluster's
  log so an exported log can be replayed without external configuration.
  A change at position M would apply from M+1. Specify the boundary
  across the two streams of a block.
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
- Which retention rules must be fixed before the first protocol version?
