# Entity state trees

The [Go API](../engineering/api.md#state-trees) describes the existing Go
service. Rust uses the word tree for a logical set of presentation paths.

## Retained facts and disposable forests

The [minimum materialised state](../../datamodel/materialised/min_materialised_state.dm)
specifies the information required to recompute the core and reported
roots at a block. There is no prescribed shape. The hash scheme specifies
how the pieces combine. A holder may discard every distribution path
and compute exactly the same roots. A browser or node with a partial view
cannot reconstruct the retained information.

The [Rust projection crate](../../rust/crates/projection) builds the following
paths from the committed state after recovery.

| Path schema | Contents |
|---|---|
| [ViewerCore](../../datamodel/projections/viewer_core.dm) | Current entities, active instances, pinned versions, list descriptors and administrative counts. Credentials and secret material are excluded. |
| [ViewerReported](../../datamodel/projections/viewer_reported.dm) | Latest node statuses and latest statuses of active instances, grouped by the deployment they belong to. No chunk inventory. |
| [NodeProjectionTree](../../datamodel/projections/node_projection_tree.dm) | Node assignments, pinned configuration, live volumes and network and certificate information. |

The committer publishes affected entity IDs only after a durable block
has been applied. The forest replaces affected branches once per block.
An instance can change deployment pins and remove an unchanged reported
status. The runtime compares old and new access when distributing changes.
The control stream has no entity forest. Asset bodies remain outside the log.

### The state root

The [state hash](refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
covers retained versions and their write metadata. Each series digest
also binds its next entity ID and counts of pruned entities and versions.
Those facts survive the last retained element. Each stream combines the
digests in type order. Changes to presentation paths, viewer counts,
descriptors, indexes or chunk layout leave the root unchanged.

The target block seal covers both stream heads. The Go service currently
maintains the stream chains. Signed state roots and
[verified checkpoints](write-log-state-hash-and-protocol-version.md#who-vouches)
remain future work.

## The write facts of an entity

A core leaf wraps an entity with [WriteMetadata](../engineering/api.md#write-metadata).
The Go reducer builds the metadata from the block, event, mutation and
previous row. Each retained version carries the write that produced it.

| Part | Meaning |
|---|---|
| `acceptance` | The primary's block number, stream write number and block time. |
| `authorship` | Author kind, author ID, session, entity version and author time. The Go service currently uses the block time for the author's clock. |
| `created_time` | The time of the first write. The Go representation keeps this field. The target [metadata model](../../datamodel/materialised/write_metadata.dm) omits it. |

Versions count writes to an entity from 1. `write_seq` orders events in
one stream. See [the version rules](../engineering/api.md#the-version)
for explicit versions, status reports and converted logs. The version
that deletes a deployment retains metadata with an absent value.

The target signature covers the write event. Block consumers verify it.
The state hash binds the metadata and value of a retained version.
The leader signs once per block. Author signatures stay in the log.
The [read and write session split](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions)
would place only write sessions in core.

### Write metadata in the assignment

The Go assignment embeds an instance and a `DeploymentRecord`. The record
carries the deployment version's metadata and deleted flag. The instance
has no separate metadata field there. If consumers need the two writes
independently, proposed sibling fields are `instance_metadata` and
`config_metadata`. Decide whether each should include leader acceptance
as well as authorship, and whether the consumer needs write lag or
just the pinned version. Another open question is whether the model
language should expose metadata implicitly to laws and queries.

## What a frame leaves out

Scope selects what a viewer may read. The server selects what appears
in the initial view. A frame carries the visible structure, the view
data and counts for lists held in part. The Go implementation places
`versions_descriptor` and `instances_descriptor` beside their lists.
Go serves history through entity-specific queries. The Rust viewer leaves out older versions unless they are pinned. History queries remain separate work.

A final instance leaves the view and remains in history. A non-final
instance can keep a deployment version in the view. The browser reads
the last instances of a stopped deployment through the history endpoint.
See [view and reconciliation state](refining-the-engine.md#the-view-state-and-the-reconciliation-state).

### Identity and paths

Entity identity is independent of tree position. The current lists use
stable IDs. The server derives paths from permissions for each connection.
Moving an entity to another space creates a new identity through a clone
and a delete. The model can allow multiple paths to one entity.

### The store

Keep the logical tree independent of where bodies are stored. A
[handle to a body](node-projection-tree.md#bodies-behind-handles) can
let several views share it. A [query index](refining-the-engine.md#series-query-indexes)
can read recent writes and historical chunks with different layouts.
Compressed columns for version and status history remain candidates.
Evaluate separate version hashes, avoiding duplicate payload storage,
and whether reported leaves should expose additional write metadata.

## Scope

The [Rust runtime](../../rust/crates/runtime/src/subscriptions.rs)
groups viewer registrations by principal and delegation class. Each
session retains its own expiry and revocation checks. The viewer scope
contains the permission rules, reachable nodes, ACME hostnames and
network policies. A scope change can require checking unchanged paths.
Identical scopes within a group share each delivered update. A block
with no visible changes produces no update.

The Go service implements [scope by permission](../engineering/api.md#scope).
It holds the result per connection. A deployment write can require
recomputing each connection's scope because hostnames and network peers
depend on deployments. Measure this cost as connections and spaces grow.

### By interest

A proposed second filter lets a client subscribe to the paths it needs
within its permission. A gained path would receive its own snapshot.
Each delta would include changes in both the permission and the interest
of the connection. Search, counts and filters spanning other paths
would move to server queries. Reading history on demand is a candidate
for the first use of this mechanism.

### What a user learns outside its scope

Current browser frames carry no sibling hashes. A future proof exposing
neighbouring hashes could reveal the existence and shape of other branches,
when they changed and guesses about low-entropy values. Revisit the
disclosure and whether to salt leaves before sending such proofs.
Tenants have separate trees.

### Hashes for a holder of a part

The base design assigns verification to a holder of the full state.
A scoped consumer receives its own projection and changes. Whether
browsers should verify partial state remains open. See
[partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification).

## Open design questions

### Entities with parts of different visibility

Users, sessions and secrets combine fields with different visibility.
If a recipient must verify a redacted value, decide whether to separate
credentials, token hashes and sealed values in the model or expose
separate parts in the tree. Whether an authorised reader should receive
sealed ciphertext also depends on the secret distribution design.

### Visibility through a relation

Node visibility can follow a space's node access policy. Network
policy visibility can follow a peer in another space. Node status
follows the node. Evaluate enumerating each path, deriving groups for
these relations or changing where the policy lives. Rust computes a
delegated agent's scope separately using the delegation rules.

### Where a scope is held

The leader currently computes viewer scope. A scope in a derived tree
could let a recipient check what it is owed. Decide how to represent
scope if verification is required, and whether a change sends the whole
scope again or just newly visible paths.

### Lists and descriptors

- Decide whether the list and its descriptor should be one structure,
  and whether a descriptor should support reading an element and appending
  one. Specify how reads and writes identify list elements by path.
- Define bounded reads for deployment history, individual elements and
  node status history. Decide whether deployment lists need a smaller
  representation, including which author and time fields to show.
- Decide whether a space needs a permission-aware deployment count,
  including deleted deployments. See [the admin stream](state-page-and-admin-stream.md#new-descriptors).
- Define retention by age or count for statuses and versions. Decide
  whether plain values and assets should survive deletion in history.
  Deleting a secret from current tables leaves sealed bytes in the log.
  [Hard deletion](user-signed-mutations-and-two-key-secrets.md#hard-deletion-after-a-removal)
  remains a separate goal.
- Decide whether to specify the reconciliation set formally in the
  model. The node publisher currently derives its projection from the
  tables.
