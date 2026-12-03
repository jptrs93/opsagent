# Write log state hash, snapshots, and protocol version

This note records a discussion about three connected questions on the write
log:

- How a party that receives a snapshot at sequence N and the events after N
  verifies the snapshot without replaying the log from the start.
- What "the state at N" is, given that some entity types keep versions and
  some rows are removed by retention.
- How the rules that interpret the log change over time.

This note extends the write contract in
[../engineering/api.md](../engineering/api.md) and the trust design in
[user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md).

## Status

Nothing in this note is implemented. No decision has been made to build it.
The note records a discussion held on 2026-11-26. Most of it is discussion and
not an accepted plan.

| Topic | Section | Standing |
|---|---|---|
| A state hash carried by the log | [State hash](#state-hash) | Discussed |
| Who vouches for the state hash | [Who vouches](#who-vouches) | Discussed; no choice made |
| A thin, fixed definition of the committed state | [Committed state](#committed-state) | Discussed |
| Two shapes of entity: latest-only and versioned | [Live state and versions](#live-state-and-versions) | Describes the current model |
| Retention as derived rules, not explicit removal mutations | [Derived rules or explicit removals](#derived-rules-or-explicit-removals) | Preferred in the discussion |
| A protocol version recorded in the log of each cluster | [Protocol version](#protocol-version) | Preferred in the discussion |
| A live-state root and a projection root as two values, added on 2026-11-27 | [Two roots](node-projection-tree.md#two-roots) | Agreed |
| Proofs for a holder of partial state, added on 2026-11-27 | [Proofs for partial state](#proofs-for-partial-state) | The projection tree was chosen |
| One ordered state tree keyed by source, with scopes as prefixes, added on 2026-11-27 | [State tree keyed by source](#state-tree-keyed-by-source) | Replaced by the projection tree |
| A state tree of entities for each stream, as the form of the live-state root and as what a user receives, added on 2026-11-28 | [entity-state-trees.md](entity-state-trees.md) | Proposed |
| Which goal needs which commitment: a tree is needed only by a holder of partial state that verifies its part, added on 2026-12-02 | [When a state hash is needed](#when-a-state-hash-is-needed) | Stated by the user. A survey of other systems supports it |
| A proof for a holder of partial state is no longer the base case, added on 2026-12-02 | [Proofs for partial state](#proofs-for-partial-state) | Stated by the user |

The costs in this note are estimates. Nothing was measured. The statements
about other systems are from memory and were not checked.

The stream that carries a snapshot and the events after it, and the control
stream that states who may write, are recorded in
[primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md).
The shape of a write, the streams of a tenant, and the files on disk are
recorded in [event-log-storage.md](event-log-storage.md).
The tree that a worker's view is proved against is recorded in
[node-projection-tree.md](node-projection-tree.md).

## Problem

The entity tables are materialised views of the write log (`api.md`, The write
log). A party that holds the whole log can rebuild them. Three parties are
better served by a snapshot and the events after it:

- A new node that must hold the authority chain in full. The chain grows for
  the life of the cluster.
- A verifier outside the primary, such as a witness or a CLI.
- A rebuild or an import of an exported log.

A snapshot from the primary is the primary's word. The question is what lets
the receiver check it without the events before N.

## State hash

### Commitment in the log

The log commits to its own state. Each event, or each checkpoint, carries a
hash of the state after that event is applied. The hash is covered by the hash
chain of the log and by the signature on the log head (see
[Acceptance signature](user-signed-mutations-and-two-key-secrets.md#acceptance-signature)).

The receiver verifies in three steps.

1. It hashes the snapshot.
2. It compares the result with the state hash at N.
3. It applies the events after N and checks the chain.

### When a state hash is needed

The state hash of this note is the live-state root: a hash of the state of the
data model, derived from the log by the rules of the fold.

- A holder of the full history replays it and checks the signed chain heads.
  It needs no state hash.
- A state hash is needed when a stream is pruned, and when a holder starts
  from a snapshot.
- Pruning of the node-reported stream is deferred. The state
  hash is deferred with it.
- A worker's view is proved against a second value, the projection root (see
  [Two roots](node-projection-tree.md#two-roots)).

Stated by the user on 2026-12-02, with one refinement from the discussion:
each goal needs a different commitment.

| Goal | What it needs |
|---|---|
| The full history is kept, and every verifier replays it | A hash chain over the blocks. The log fixes the state, so a commitment to the log is a commitment to the state |
| Two replicas find that their replays differ | A state hash of any shape. Without one they compare whole states |
| A stream is pruned, and a holder starts from a snapshot | A signed state hash to check the snapshot against. A flat hash of the serialised state or a set hash is enough, because the holder has the whole state |
| A holder of a part of the state checks its part | A tree. No other goal needs one |

- The refinement: pruning needs a state hash and not a tree.
- A state tree alone is not enough to verify how a state came about. A
  verifier consumes the raw writes (see
  [What a verifier consumes](user-signed-mutations-and-two-key-secrets.md#what-a-verifier-consumes)).
- A tree helps two other goals and neither needs it. It updates along the
  changed paths alone, which a set hash does at constant cost. It lets a
  snapshot be checked a piece at a time.
- Apart from every one of these goals, a tree with no hashes records which
  change matters to which consumer and gives each consumer its delta (see
  [A tree, hashes and signatures](user-signed-mutations-and-two-key-secrets.md#a-tree-hashes-and-signatures)).

A survey on 2026-12-02 supports the table (see [Other systems](#other-systems)).

### Forms

| Form | Update cost per changed entity | Partial snapshots |
|---|---|---|
| A Merkle tree over the entities, sorted by key | A number of hashes logarithmic in the entity count | Yes, with inclusion proofs and range proofs |
| An incremental set hash, which adds and removes element hashes | Constant | No. Only a full snapshot can be checked |

A worker node receives a scoped view of the state. That view is proved against
the projection root and not against the state hash, so partial snapshots of
the live state are no longer a reason to choose the Merkle form.

### Who vouches

The check proves that the snapshot is the state the log committed to at N. It
does not prove that the committed hash is the correct result of events 0 to N.
That depends on who signed the hash.

| Voucher | Description | Cost |
|---|---|---|
| Parties that already follow the log | A party with verified state at N-1 checks the hash at N with one incremental update. Existing nodes or a witness co-sign checkpoints | A co-signing step and a party that is online |
| The enrolling user | The approver's client holds verified state and already wraps keys for the new node. It also signs the pair of N and the state hash as the node's starting point | None beyond enrolment. The node trusts the approver already |
| A recursive proof | A proof that the state hash follows from genesis by valid transitions | The handler logic is expressed in a proof system. Too high for this use |

Tailscale's tailnet lock uses checkpoint records in its key authority chain
for a similar purpose.

### Proofs for partial state

A worker holds only its own entities. It cannot follow a tenant's chain, and a
hash chain gives no short proof that one old event is under a signed head.
Four ways to prove acceptance to such a holder were discussed first. A fifth,
the projection tree, was chosen later on 2026-11-27 and is recorded in
[node-projection-tree.md](node-projection-tree.md). A worker trusts the leader
it is connected to, checked against the control stream, until it is built.

| Option | Description | Limit |
|---|---|---|
| A digest of the entities a block changed | The leader's signature for a tenant block covers a list of hashes, one for each changed entity. A worker receives its entity and the other hashes | It proves that a version was accepted once, not that it is current. The proof is kept while the version is live |
| An acceptance certificate for each entity | The leader signs each entity version that leaves in a projection, after the block is written. The certificate travels beside the entity | The same, and a certificate of a deleted version stays valid |
| A hash of each node's projection | The leader renders the projections a write affects and puts a list of node and content hash in the tenant block. The sequence of that event is the derived sequence of the projection | The render is in the write path, and a change that reaches every node renders every projection |
| A state tree keyed by source | See [State tree keyed by source](#state-tree-keyed-by-source) | It needs a general ordered Merkle map, and the base entities do not divide along the scopes |
| A projection tree | One tree of the items a worker uses, keyed by what each is about. A worker receives it pruned. See [node-projection-tree.md](node-projection-tree.md) | It proves what the leader told workers, and not that the transformation is correct |

A node that rejects a version older than one it has accepted covers a rollback
on that node. It does not cover a fresh node, a deletion without a kept
tombstone, or an omitted entity.

Stated by the user on 2026-12-02: a proof for a holder of partial state is no
longer the base case. A verifier node holds the full state and serves the
holders of a part. The projection tree stays as the structure that gives each
node its delta. The direction and its reasons are in
[Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification).

A hash of each node's projection was the simplest of the first four and suits
a cluster of up to a few thousand nodes. Its list is explicit in the block
that the leader signs and the standby stores, the state keeps one row for each
node, and history keeps only the digest. It was set aside for the projection
tree, which keeps the render of each node out of the write path.

### State tree keyed by source

This section is kept as a record. The projection tree replaced it on
2026-11-27. Scopes as key prefixes, one commitment for each source, and
distributor nodes carry over. Base entities as the leaves do not: a
`Deployment` holds the workload spec beside the name and ingress that a peer
needs, and an instance was needed under two keys. The reasons are in
[Two roots](node-projection-tree.md#two-roots).

The state hash is one ordered Merkle tree whose keys follow the hierarchy of
the sources of state. A scope is a key prefix. The commitment is made once for
each source and not once for each consumer, so a write updates one path
whatever the number of nodes.

| Prefix | Contains | Taken by |
|---|---|---|
| A space | Every deployment and endpoint of the space | A node that reaches the whole space |
| A space and a deployment | The endpoints of one deployment | A node allowed to reach that deployment |
| Assignments and a node | The instances placed on one node | That node |
| Policies and a destination | Every rule that targets a space or a deployment | The nodes that host the destination |
| Devices and a space | The devices of a space | The routing nodes of that space |

- A projection is a set of prefixes and a deterministic rule that composes
  them. The render runs at a distributor or at the worker.
- A policy that lets one deployment reach a deployment in another space does
  not change the structure. The node gains one prefix and receives that range
  with its path to the root.
- A range proof shows that nothing in a prefix was left out. A destination
  node receives every rule that targets it, which closes the case of a
  withheld deny rule in
  [Deny rules and omission](user-signed-mutations-and-two-key-secrets.md#deny-rules-and-omission).
- The leaves are base entities. Nothing derived is committed, except that a
  policy has two index entries, by destination and by source. That rule
  belongs to the protocol version.
- Devices, which join the network and run no workload, and routing nodes fit
  without a change of structure. Adding a device changes one leaf, and only
  the routing nodes entitled to its prefix receive it.
- Primaries commit state, and distributor nodes derive and push projections.
  This is the route to a cluster of the order of 100,000 nodes.

A table of digests in two levels was discussed first and fails when a space
holds thousands of deployments, because proving one leaf ships every sibling
hash. A scheme that switches between a hash for each space and a hash for each
node, depending on which policies exist, was also discussed. The prefix tree
gives the same mix without a switch.

| Quantity | Estimate |
|---|---|
| One hash | 0.1 to 0.2 microseconds |
| An update of one entity among a million | About 20 hashes |
| A rebuild of a tenant of 100,000 entities | About 30 milliseconds |
| Memory for the tree of that tenant | About 6 MB |
| A proof for one entity | About 640 bytes |

The tree can be held in memory and rebuilt at start, so it needs no storage
format.

### Other systems

A survey on 2026-12-02 read how other systems commit to state. Its report is
`reports/Blockchain state tree internals.md` at the root of the repository,
outside `docs/`, with its sources. The statements below are from that report.

| System | Commitment over state | Proof for a holder of a part |
|---|---|---|
| Hyperliquid | A full rehash of one struct held in memory, at intervals, agreed by a vote of the validators | None |
| Solana | A lattice set hash | None |
| Sui | A multiset hash of the live objects at the end of an epoch | The effects of a transaction only |
| Stellar | A hash over a list of bucket levels | None |
| Aptos, NEAR, XRP Ledger, Ethereum, Cosmos chains | A Merkle tree or trie | A sibling path |
| Internet Computer, TON | A hash tree that is sent pruned | A pruned tree |
| Key transparency systems | A prefix tree whose root is logged | Inclusion and absence for one key |

- The systems whose verifiers all hold the full state keep no tree.
- The Hyperliquid row is from a static reading of the node binary on
  2026-12-02 and from third parties, and not from its authors. The hash tree
  in the binary follows the types of the state and not its keys: a struct is
  a node with a child for each field, and a map is its keys, its values and
  its length. It is computed in full at intervals and gives no proof for one
  key. The accounts of third parties differ from the reading on the hash
  function, the counts and the names.
- A detected difference is not located by a flat hash. The systems with no
  tree add a coarse structure for that purpose, such as a hash for each
  top-level field.
- A set hash checks a snapshot once it is whole. A tree can check it a piece
  at a time.
- No tree stops a server that shows different roots to different clients.
  Each deployed system adds a second signer or a second channel.

The report lists candidates to borrow. None was discussed or chosen.

### Limits of entity signatures

An author's signature on an entity proves that the entity is genuine. It does
not prove that the entity is the latest version, or that no entity was
omitted. The state hash covers those two cases.

## Committed state

### Fixed definition

Every verifier must reach the same bytes. The committed state is therefore a
fixed, deterministic function of the log with a canonical encoding. A change
to that function changes the hash. The function is a compatibility surface in
the same way as the log payloads.

### Thin base state

The committed state holds the base state only.

- It is a map from an entity key to the hash of the latest logged payload
  bytes and its sequence.
- The leaves are hashes of stored bytes. The bytes are never re-encoded, so a
  payload schema can change without changing the definition. Since
  2026-11-30 the author's signature is over a canonical encoding and no
  longer over the stored bytes (see
  [What the author signs](event-log-storage.md#what-the-author-signs)), which
  makes the encoding part of the protocol. Whether a leaf hash then follows
  the canonical encoding is not decided.
- Derived facts stay out: the metadata of an entity (`EntityMeta` when this
  was written, `WriteMetadata` since 2026-12-02), the node projection, and
  the network map. Committing them would fix their render logic into the
  hash.
- The node projection has a root of its own, signed beside the chain heads
  and outside the committed state (see
  [Two roots](node-projection-tree.md#two-roots)).

### Derived data

| Treatment | Description | Proves |
|---|---|---|
| Derive at the consumer | The consumer receives the base entities it needs with proofs and runs the transformation | The result, for the inputs it was given |
| Commit the output separately | For example the per-node map hash that `node_netmap` stores | What the primary said. It detects two different answers, not a wrong one |
| A witness recomputes it | A second party renders the output from the log and co-signs it | The transformation |

The first treatment is "sign facts at their source" in
[Network map](user-signed-mutations-and-two-key-secrets.md#network-map).

The projection root is the second treatment. A standby that runs the same
transformation and compares the root adds the third.

Since 2026-12-02 there is no projection root in the seal. The node that
distributes a projection builds it from core state, and a verifier node is
the party that checks core (see
[The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern)).

## Live state and versions

### The log and version history

The log is the full history of every entity. That is a storage property, and
it serves audit and history views (`ListDeploymentHistory` reads the log).

Whether an old version is part of the live state is a property of the data
model. It is not read from the event type. An update event does not by itself
state that the previous version left the state.

### Two shapes

The test is whether other live state refers to a specific version.

| Shape | Key | Used when | Entity types |
|---|---|---|---|
| Latest-only | The entity id | Nothing pins an old version | Spaces, users, policies, grants |
| Versioned | The entity id and the version. A version is immutable. A current pointer names the newest | Something pins a version | Secret values, plain values, assets, deployment versions |

For the versioned shape an update holds two facts: a new immutable version
exists, and the current pointer moved. Semantics that differ per entity type
are acceptable while each type has one of the two shapes.

### Retention

Some rows leave the live state without a delete event. The rules are in
`api.md` (`retainDeployment`, run inside `b.Apply`).

| Rule | Statement | Character |
|---|---|---|
| Instance retention | A finalised instance leaves when its deployment has no current row, when a non-final instance exists at its ordinal, or when a newer final instance exists at its ordinal | A policy. It may change, for example to keep more history |
| Version liveness | A deployment version is live while it is the current one or a retained instance pins it | Structural. It is reachability from the live rows |
| Value delete | A delete of a value removes the identity, its versions, and its key | A cascade |

Retention is a function of table state alone, so the live state equals the
retained fold of the whole log.

## Derived rules or explicit removals

The state hash needs "what is in the state" to be exact. Three options were
discussed.

| Option | Description | Standing |
|---|---|---|
| Explicit removals | The primary appends a removal mutation for every row that retention removes. A deployment version has no key of its own, so this needs a new mutation kind that names a version | Set aside |
| Split | Instance retention is explicit, as ordinary delete mutations. Version liveness is derived by reachability | Set aside |
| Derived rules with a protocol version | Both rules stay derived in the fold. The rules in force are named by a [protocol version](#protocol-version) recorded in the log | Preferred in the discussion |

### Derived rules

- A static rule that is a function of logged state is provable. Every
  verifier that folds the log reaches the same state.
- The rule is part of the definition of the state. A change to it is a
  protocol version change.
- Every verifier implements the exact rule. A verifier in another language
  needs its own implementation.
- One event can remove other keys. A verifier that checks a single transition
  needs the rule and every key the rule reads.

### Explicit removals

- The fold has no rule for any entity type: it puts by key and deletes by
  key.
- The primary derives the removals. Most are triggered by an instance reaching
  a final state, which is a system write with no caller. A caller does not see
  every instance of a deployment and does not hold the state under the write
  lock.
- A verifier checks a safety property and not the exact rule: nothing removed
  is current or still pinned. A removal of a referenced row shows as a
  dangling reference. A missed removal only keeps extra state.
- The cost is one log row per removed row, and the derived rule is still
  needed to rebuild a log written before the change.

The counters converted from a v0.0.615 log are a precedent for logged facts:
they could not be derived from the payloads again and were stored in columns
of `write_event_mutations` (`api.md`). Since 2026-12-02 the version of a
mutation is in its header and in the `version` column of the mutation table
of its stream, and the conversion to format 5 carries a stored counter into
it.

## Protocol version

### Definition

The protocol version is an entity in the write log. It names the rules that
interpret the events after it. One number covers the whole fold:

- Retention.
- Derived counters, such as the `value_version` of a secret.
- Delete cascades.
- The definition and encoding of the state hash.

An additive payload change needs no new version. A replay of a log applies, at
each event, the rules of the version in force at that point.

### Rules

| Rule | Statement |
|---|---|
| Activation is positional | A change event at sequence M puts the new rules in force from M+1 |
| The version is state | The version in force is part of the committed state, so the state hash covers it |
| An unknown version stops the reader | A binary that meets a version it does not implement applies no further events |
| An upgrade has two steps | Binaries that implement the new version are installed while the old version is in force. The change event is committed afterwards. The primary refuses the change while a node reports a release that lacks the version |
| The version only increases | A binary older than the version of a log refuses to start on it |
| Rules read logged state only | No wall clock, no local configuration, and no table outside the log, such as `asset_store` or `node_netmap`. A rule that depends on time reads the `time` of the event |
| A user signs the change | The identity that upgrades the cluster signs the change event. A primary that could change the version alone could change how signed events are interpreted |
| One cumulative integer | A cluster that skips releases moves from version 2 to version 4 without recording version 3 |

A binary carries every rule version it may have to replay. A signed checkpoint
after a change lets a later release drop the versions before it, once nothing
replays from before the checkpoint.

### Activation per cluster

A public chain has one history, so its clients hold the activation points in
their own configuration. Each cluster has its own log and upgrades at its own
sequence. No sequence applies to every cluster, so the activation point is
part of the cluster's log.

- The meaning of each version is global. Release binaries define it.
- The point where a version takes effect is per cluster.
- The log describes itself. A binary replays an exported log without outside
  configuration, which fits one file per tenant.

### Release version

The protocol version is separate from the release version.

- Releases are frequent and rule changes are rare.
- Nodes run an older release than the primary during an upgrade. A node one
  release behind would stop although no rule changed.
- A release that changed no rule could not be rolled back, because the
  protocol version only increases.
- Another implementation, such as a CLI or a witness, has its own version
  numbers and must agree on the rules.
- A verifier would still need to know which releases share rules. That mapping
  is a protocol version under another name.

The link runs one way. A release declares the highest protocol version it
implements, and a node reports that number. The release that wrote a change
event can be recorded on the event as information. It has no effect on the
fold.

### Existing clusters

A rebuild reproduces the tables of an existing cluster under the current code
for the whole log. All history before the first recorded version is therefore
version 1. The release that introduces the mechanism writes that record at its
first start.

### Prior art

- **Cosmos upgrade module.** An upgrade plan with a name and a height is
  committed on the chain through governance. A node whose binary lacks the
  upgrade halts at that height.
- **Tezos.** The active protocol is named in the chain and is changed by a
  vote on the chain.
- **Ethereum.** A rule change takes effect at a block number that clients
  hold in their configuration for each chain.
- **TigerBeetle.** One executable bundles several versions, and the primary
  coordinates the switch through consensus once enough replicas hold the new
  version. Every replica changes at the same operation.

## Open questions

- Is the state hash a Merkle tree or a set hash? A node's scoped view is
  proved against the projection root, so the choice depends only on whether a
  partial snapshot of the live state is ever verified. Since 2026-12-02 a
  node's scoped view is not proved at all in the base case, and the same
  condition decides.
- How does a node check the paths it is owed against the rules? It checks
  what it received against the scope leaf of its own branch (see
  [Scope](node-projection-tree.md#scope)).
- Is the state hash written on every event or at checkpoints?
- Who signs a checkpoint: existing nodes, a witness, or the enrolling user
  only?
- Are observed statuses part of the committed state? They are logged entities
  and change at machine rate. They stay in the tenant's order of writes as
  their own stream, with a chain and a retention rule of their own (see
  [Streams](event-log-storage.md#streams)).
- What is the key of a versioned entity in the committed state, and are the
  derived counters committed as values or left to the fold?
- Does a browser or a CLI verify a state hash? If so, the rules exist in a
  second language.
- Who writes a protocol version change before user signatures exist?
- Is the instance retention rule simplified before it becomes part of a
  protocol version?
