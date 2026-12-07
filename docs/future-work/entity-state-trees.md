# Entity state trees

The core and reported state trees are built: the primary holds them beside
the tables, a viewer's scope is computed from its grants, and the browser
stream sends `BlockFrame`s of the paths in that scope. What is built is
described in [api.md](../engineering/api.md) (the event stream and the state
trees) and [frontend.md](../engineering/frontend.md). The shape is defined in
`datamodel/state_trees/`. This note keeps what is not built, from discussions
held between 2026-11-28 and 2026-12-03.

## Status

| Topic | Section | Standing |
|---|---|---|
| An independent tree for each stream, each with its own root | [One tree for each stream](#one-tree-for-each-stream) | Agreed. Built without hashes or roots in the seal |
| Each stream has one state root and no further tree. The root is the result of a hash scheme over the data of the stream, and the scheme is independent of the structure of the state trees | [The state root](#the-state-root) | Stated by the user. Named the state root on 2026-12-03. The independence was stated on 2026-12-06 as the preference. No scheme is chosen |
| The author and the write of an entity are special data that belong to the entity and are under its hash. A wrapper type for every entity | [The write facts of an entity](#the-write-facts-of-an-entity) | Preferred by the user. `WriteMetadata` is built without signatures |
| The assignment leaf of the node projection tree carries the write metadata of the entities it embeds, as sibling fields | [Write metadata in the assignment](#write-metadata-in-the-assignment) | Raised by the user 2026-11-30. A field for each embedded entity is proposed. Not built. The user left the leaf shapes as they are; the `DeploymentRecord` of the leaf carries the `WriteMetadata` of the deployment version |
| A tree holds everything that is not pruned. A frame carries the view state and a descriptor for the rest | [What a frame leaves out](#what-a-frame-leaves-out) | Agreed 2026-12-03. Built with a count as the descriptor. The section lists what is not built |
| The identity of an entity is independent of its path, and a scope selects entities | [Identity and paths](#identity-and-paths) | Stated by the user 2026-12-03. The built scope is a list of paths derived from the rules |
| The store of old versions and statuses may be compressed and columnar | [The store](#the-store) | Direction from the user. Not built |
| A narrower scope by interest | [By interest](#by-interest) | Proposed. Scope by permission is built |
| A holder of a part of a tree is sent no hashes in the base case | [Hashes for a holder of a part](#hashes-for-a-holder-of-a-part) | Stated by the user 2026-12-02 for verification in general. Not confirmed for the trees of a user. No hash is sent to a browser today |
| Where the direct translation is not enough | [Pressure on the direct translation](#pressure-on-the-direct-translation) | Open. Each point lists candidates and no choice |
| The `sessions` branch holds write sessions alone. A read session is outside core | [Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions) | Agreed by the user 2026-12-03 as the final form. Not built |

Also not built: a signature of any kind; a time and a version stated by the
author of a write (the primary sets both); a read of one path for a client
that does not hold a stream; a scope held in a tree (a scope is in the memory
of its connection).

Limits of what is built that bear on this work: every deployment write makes
every connection compute its scope again, because the hostnames of a
deployment and the peers of a network policy are read from deployments. The
cost grows with connections times spaces and was not measured.

The sizes and costs in this note are estimates. Nothing was measured.

## One tree for each stream

A tenant has two state trees, one for each stream that holds entities. Until
2026-12-02 the sessions were a third stream with a tree of their own.

| Tree | Stream | Holds |
|---|---|---|
| `CoreStateTree` | Core | Deployments and their versions, instances, nodes, spaces, values, policies, users, grants, settings, keyslots, agent sessions and user sessions |
| `ReportedStateTree` | Node-reported | Every status of each instance and node, and the chunk records |

- Each stream has its own state root. The roots are not combined into one
  tree. Since 2026-12-06 a root is not the hash of a tree along its paths
  (see [The state root](#the-state-root)), and the points below that have a
  holder check a part of a tree against a root predate that.
- The leader signs once for a tenant block. One signature was confirmed on
  2026-11-29. It covers the head of each stream. A head holds the hash of the
  stream's log and the state root of the stream, and the head of core also
  holds the node state root, the root of the node projection tree (see
  [Model](event-log-storage.md#model)). The
  state roots in the signature were agreed on 2026-11-29. No tree is signed
  apart from the others.
- A holder of one tree checks its part against its root, and checks the
  signature with the other values of the list. With a flat list of seven
  values a worker is sent six hashes, about 190 bytes, with each signature.
- The signed value can be a hash over two levels, for example
  `H(header, H(core head), H(reported head), H(sessions head))`. A holder of
  one stream is then sent its head and two hashes. Agreed on 2026-12-02, for
  a verifier that holds the core stream alone.
- A frame carries the block number of the tenant (see
  [Numbers](event-log-storage.md#numbers)). It carries the root of each tree
  it holds a part of.
- Since 2026-12-02 the node state root leaves the head of core, and the node
  projection tree has no hashes (see
  [The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern)).
  The counts of values in the two points above predate this.
- The node projection tree stays a tree of its own. It is derived from the
  core stream alone. One tree for nodes and users was explored on 2026-11-29
  and set aside.
- The control stream has no tree.

### The state root

[Two roots](node-projection-tree.md#two-roots) names a state root that is
needed once the blocks of a stream are no longer kept, and defers it. Each
stream has one: two since 2026-12-02, when the sessions became a branch of
the core tree. A stream whose blocks are dropped records its state root at
the checkpoint. No further tree is planned. Until 2026-12-03 the notes
called it the live-state root.

Stated by the user on 2026-12-06 as the preference: the state root is
independent of the structure of the state trees.

- **The data.** The root of a stream is computed over every entity of the
  stream that is not pruned, each by its identity (type, id, version) with
  its write metadata and its body, and over the state that those entities do
  not give. The pruned counts are such state: the entities they count are
  gone.
- **The scheme.** A hash scheme turns that data into the root. The scheme and
  its structure, such as a set hash, an order of the entities or a tree over
  their identities, are chosen so that the root is produced with the least
  work, and in the end maintained as entities change and not computed again
  from the whole.
- **The scheme is part of the protocol.** It is deterministic, and every
  holder of the data computes the same root. A holder of a snapshot checks
  the snapshot by computing the root.
- **A state tree is not tied to the scheme.** The paths, the tags and the
  place of an entity in a tree are not hashed. The structure of a tree can
  change and the root stays as it was.
- **The data is enough to derive every state tree.** The core tree follows
  from the data under the core root. The reported tree places a status under
  the deployment of its instance, so it follows from the data under both
  roots. The node projection tree follows from core.
- What a tree holds that is derived is not under the root: a total, a
  reconciling count, a descriptor, and the mark of the view state.
- Until 2026-12-06 the notes named the state root as the root of the
  stream's state tree. `datamodel/block_log_proposed/block.dm` states the
  root as above.
- Not chosen: the scheme. The candidates are in
  [Forms](write-log-state-hash-and-protocol-version.md#forms). Raised by the
  assistant and not confirmed: the id counters are state the fold reads and
  belong under the root, and a scheme that is to be maintained later with
  the same result has to be a set hash or a tree over the identities from
  the start, because one running hash over the entities in order cannot be
  maintained.
- Discussed on 2026-12-06 and not decided: a seal that states the state root
  at some blocks and not at every block, and a snapshot as a file kept beside
  the log that a holder checks against the root.

A state tree holds every entity of its stream that is not pruned, so it is
complete by construction. What a user may not read is outside the user's
scope. It is not outside the tree.

A tree whose leaves are base entities did not fit a node, which needs a
transformation of them. A user reads the entities themselves.

`asset_store` is outside the write log and stays outside the trees.

## The write facts of an entity

The user's preference is that the author and the write are special data of
the entity itself. They are stored once in the block, in the header of the
event, and they are under the hash of the entity. Two forms were raised.

| Form | Shape | Standing |
|---|---|---|
| A special field | `Entity { _metadata { author, block }, ...fields }` | Raised by the user |
| A wrapper | `EntityWrapper { _metadata, entity }` | Raised by the user. Recommended here |

The recommendation is the wrapper as the shape of the bytes and of the hash,
with the special field as the way the data model language reads it.

- Two parties state different things. The author states the fields, the
  version and its own time. The leader states the numbers and its own time.
  The author cannot sign what the leader assigns, so the author's signature
  covers the entity without the leader's facts in either form.
- The author's signature is not a write fact of a leaf. Decided by the user
  on 2026-12-03: the author signs the write event, a consumer of blocks
  checks it, and a consumer of a state tree does not verify (see
  [What the author signs](event-log-storage.md#what-the-author-signs)). Until then the signature was a write fact that
  travelled with the entity to a node that checked it.
- The wrapper holds the entity as it is, with the write facts beside it and
  not among its fields.
- An entity in a leaf of a state tree is already the wrapper: the entity and
  the write facts. No type is added for each entity.
- An entity embedded in another leaf, such as the deployment in an assignment
  of the node projection tree, is embedded with or without its write facts by
  choice. The assignment carries them (see
  [The pair and the node projection tree](#the-pair-and-the-node-projection-tree)).
- In the data model language every `root` type has the write facts as an
  implicit member, so a law or a query reads `entity._written.author`. It is
  not declared on each type.

In the data model files the write facts are the type `WriteMetadata`, with
the leader's part as `acceptance` and the author's part as `authorship`.
Every entity of the core tree has a wrapper type, such
as `DeploymentWrapper { metadata, deployment }`, and a leaf holds the
wrapper. The files held such wrappers at first, dropped them on 2026-11-29 in
favour of a rule, and hold them again since 2026-11-30 at the user's choice.

The entities of the reported tree are held without write facts. A status is
reported by a node and holds that node's clock in `updated_at`, and no user
reads a chunk record. This exception was chosen while writing the files and is
not confirmed.

Proposed content, which is the header of the event that wrote the leaf:

| Fact | Source | Note |
|---|---|---|
| `block_seq` | The tenant block | The block that wrote the entity (see [Numbers](event-log-storage.md#numbers)). It places the entity in the order of the tenant's state |
| `write_seq` | The stream block | The number of the write in the entity's stream. It names the write, and it is the write token |
| `acceptance.time` | The write | The leader's clock. Kept in the leaf, because a pruned stream no longer holds the write |
| `authorship.time` | The write event | The author's clock at the write, inside the author's signature. Agreed 2026-11-30. `acceptance.time - authorship.time` is the lag of the write |
| `author` | The write event | An event has one author. A reaction of the primary, such as the scheduler, is an event of its own, authored by the primary (see [Streams and writes](event-log-storage.md#streams-and-writes)). A kind, an id and the session that signed were proposed in place of the one signed integer (see [The author of a write](user-signed-mutations-and-two-key-secrets.md#the-author-of-a-write)), and are built since 2026-12-02 |
| `version` | The mutation | Counts the writes of the entity. Version 1 is the create. The author states it and signs it with the entity. The leader accepts version n only when the current version is n - 1. Agreed 2026-11-30 |

`version` takes the place of `replaces`, the `write_seq` of the replaced
write, which was the proposal of 2026-11-29 (see
[Idempotency](event-log-storage.md#idempotency)). It does the same three jobs:
a write on a stale base is refused, a repeat is refused, and a signed write
cannot be applied twice or on another base.

- The token is a count for one entity and no longer a position in the stream.
  `write_seq` stays as the leader's order of the stream.
- Every entity has a version, not only a deployment, a secret, a plain value and
  an asset.
- Proposed and not confirmed: a delete is the next version with no content,
  so that a signed delete cannot be replayed.

Built on 2026-12-02, with the write log as blocks:

- `WriteMetadata` is `{acceptance{block_seq, write_seq, time},
  authorship{author_kind, author, session, version, time}, created_time}`.
  It is built from the header of the event that wrote the entity and from
  the row before it (`storedEvent.metadata` and `reduction.reduce` in
  `backend/storage/primarydb/pq`).
- The version is in the header of the mutation and under the hash of the
  stream. No request states it. The reducer counts it for every core entity:
  1, or the version before plus 1. Agreed by the user on 2026-12-02. A write
  to the reported stream states 0, which was chosen while building.
- The token of an API write stays the block number, `expected_block_seq`,
  and not the version. Agreed by the user on 2026-12-02.
- The header of a delete states the next version. Chosen while building. For
  a deployment the version that deletes is held as a leaf with no
  deployment. For every other entity the delete leaves no leaf.
- `authorship.time` equals `acceptance.time`. No author states a time yet.
- No signature is built.
- `created_time` is kept in the built `WriteMetadata`. Chosen while building.

### What the leader's signature covers

The leader signs once for a block, over the chain head of each stream and the
roots. It does not sign an entity. The discussion of 2026-11-28 agreed that
the author's signature is over the entity without the leader's facts. Since
2026-12-03 it is over the write event and is checked by a consumer of blocks
alone, so no holder of a tree checks it. The rest of this section is
proposed.

| Holder | How it checks the write facts of an entity |
|---|---|
| A holder of the log | The chain of a stream covers the numbers, the time, the author and the mutations of every write. Nothing more is needed |
| A holder of a pruned tree | It has no event. The facts are checked only if the hash of the leaf covers them |

So the hash of a leaf covers the wrapped form:

```
leaf hash = H(write facts, H(payload bytes))
```

- The leader's signature covers the root, and through the path it covers the
  write facts of every leaf.
- A holder of a tree does not check the author's signature. A leaf holds
  none (decided 2026-12-03).
- The entity id is not a write fact. The path of the leaf holds it, and the
  path is under the root. The version is in `authorship`. For a versioned
  entity it is also an element of the path.
- A holder can be given the write facts and the inner hash without the
  payload.

### The pair and the node projection tree

The write facts are a pair beside the payload. They are never inside the
payload's hash. Raised by the user on 2026-11-28; the split below is proposed.

| Part | Stated by | Hash | Read by |
|---|---|---|---|
| Payload | The author | `H(payload bytes)` | Nodes and users |
| Authorship: the author, the version and the author's time | The author | With the payload wherever a reader checks it | Nodes and users |
| Acceptance: `block_seq`, `write_seq` and `time` | The leader | In the leaf of a state tree only | Users |

- The node projection tree was built with payloads and no write facts. Raised
  by the user on 2026-11-30: a node needs the write metadata of an entity to
  check the author's signature, so the assignment leaf carries it as a
  sibling field of the entity (see
  [Write metadata in the assignment](#write-metadata-in-the-assignment)).
  Since 2026-12-03 a node does not check the author's signature from a leaf,
  so that reason goes.
- A state tree binds the pair in one leaf. A user that takes the leaf has
  both.
- `H(payload bytes)` is the same value in both trees. It is the handle of the
  body in the pool, so the body is held once, and it is what a user compares
  to see that a node runs the version it reads.
- A separate leaf for the facts beside the leaf of the payload was
  considered. It gives a user nothing more, since the facts are smaller than
  the hash that would stand in for them, and it doubles the nodes of the
  tree.
- The two forms, a special field or a wrapper, are interchangeable as a
  model. The hashes are not: the payload has a hash of its own in either
  form.

What each fact amounts to under the signature:

| Fact | What a user can check |
|---|---|
| `block_seq`, `write_seq` | That the leader stated them, and states the same to every holder. A holder that follows the frames checks that a leaf changed by the frame of a block carries the number of that block. A replica that folds the log reaches the same leaf |
| `time` | That the leader stated it. It is the leader's clock and cannot be checked further |
| `author` | That the leader stated it. The author's signature is on the write event, which a consumer of blocks checks |

- The facts are a fixed function of the log, so every holder of the log
  reaches the same root. A tree then holds a sequence number, which the node
  projection tree does not.
- A version leaf holds the write that produced that version. The exception
  for a renamed value goes.
- A delete leaves no leaf. Its write facts are in the log alone.

### Write metadata in the assignment

Raised by the user on 2026-11-30. The two sibling fields are not built.
Since 2026-12-03 a node does not check the author's signature from a leaf, so
the reason given for them below goes. The section is kept as the record. Since
2026-12-02 the `DeploymentRecord` of the built leaf carries the
`WriteMetadata` of the deployment version, and the instance has none. The
leaf embeds two entities from two writes, so a field for each is proposed
here.

```
assigned: []leaf type Assignment {
    instance_id: core.Instance.id
    instance: core.Instance
    instance_metadata: WriteMetadata
    config: core.Deployment
    config_metadata: WriteMetadata
}
```

| Point | Statement | Standing |
|---|---|---|
| `config_metadata` | The deployment version is what a user signs. Its `authorship` is the input of the check a node makes | Follows from the request |
| `instance_metadata` | An instance is written by the primary, as the node of the primary. There is no user signature to check, and the leader's signature over the projection root covers it. It is carried for one form of every embedded entity and for the lag of a write | Proposed |
| Change of the leaf | The metadata of a write changes only when the entity does, and the metadata of a pinned version never changes. The leaf changes no more often than before | |
| The version | The path of the leaf ends at the instance id, so the version of the config is in the leaf, as `authorship.version` | |
| The config in the leaf | A typed value. The node builds the signed input from it with the canonical encoding and the prune rules | Agreed 2026-11-30, as part of [What the author signs](event-log-storage.md#what-the-author-signs) |
| `acceptance` in the leaf | The leaf then holds the block and write numbers of the two writes. The tree holds no stamp of its own, and these numbers do not change while the leaf stands. Authorship alone would be enough for the check | Open |
| The built leaf | It holds a `NodeInstance`: the instance and a `DeploymentRecord`. Until 2026-12-02 the record held the deployment and `EntityMeta`. It holds the deployment, its `WriteMetadata` (field 3) and a `deleted` mark since then, with cluster protocol 19 | Followed from the retirement of `EntityMeta`. Built |

The wrappers of the state tree, `config: DeploymentWrapper`, are the other
form. The content is the same. The user asked for sibling fields.

## What a frame leaves out

Agreed on 2026-12-03, as the terms of the project
([State trees](../engineering/api.md#state-trees) holds the table):

- A state tree holds every entity of its stream that is not pruned. Pruned
  means gone from the tree by a rule of the protocol. A start from a snapshot
  does not see what was pruned, and a replay of the blocks gives the same
  tree and the same tables. Whether the blocks are kept is a separate
  matter.
- No rule prunes a version of a deployment, an instance, a status or a
  deleted deployment for now. A deleted secret is pruned at once.
- A scope is what a user may see of a tree.
- A frame carries the full structure of a scope. It carries the data of the
  view state, and a descriptor in place of the rest, which is requested
  apart. A field no user receives is cleared.
- The view state is what a page shows with no further request. It is decided
  by the server, it is the same for every browser, and it is not a subset of
  the reconciliation state.
- The reconciliation state is the part of the trees that the cluster is
  reconciled against. It need not be held as a set of paths. The user called
  it the live state and left the name open. "Reconciliation state" is the
  name recommended here, because every version of a secret would count as
  live under the other name.
- A descriptor can stand for a branch, so the implementation needs no object
  for each element behind it. The user sketched one with the length of the
  list, a read of one element and an append.
- No hot and cold split is enforced at first. Every element is read from the
  tables in the same way, and SQLite's cache decides what stays in memory.

Built on 2026-12-03 (storage format 6, in [api.md](../engineering/api.md)):
the tables hold the trees whole, the reducer marks the view state, the
in-memory trees hold the view state, and a frame carries a descriptor with
the count of each list it holds in part. The form of the descriptor and its
paths were chosen while building and are not confirmed by the user.

Not built:

| Point | Statement | Standing |
|---|---|---|
| The descriptor as the handle of the implementation | The built descriptor is a count in a leaf. The elements are read by a function for each entity (`pq.ListDeploymentVersions`, `pq.ListInstancesOfDeployment`, the status history readers). No object stands for a branch with a read and an append | Sketched by the user. Not built |
| The descriptor in place of the list | The built descriptor of the versions and of the instances is a sibling of the list (tags 2 and 5 of a deployment), so that the paths of v0.0.640 stay as they are. In the agreed picture the list itself is one structure: the elements of the view state and a statement of the rest | Open. The sibling form is a choice made while building |
| A request for one element by its path | A page reads history through `/v1/deployments/history`, which returns every version, instance and status of one deployment. No request names a path behind a descriptor, and no page reads a descriptor | Not built |
| The statuses a node had | They are in `node_status_history`, with a descriptor on the wire. No endpoint returns them | Not built |
| A descriptor for the deployments of a space | The list holds deleted deployments too, as one list keyed by id (agreed 2026-12-03, in place of a split into active and deleted). A frame carries those of the view state and no descriptor, because a count of the list would have to be the count the viewer may see. [state-page-and-admin-stream.md](state-page-and-admin-stream.md#new-descriptors) proposes one for a viewer that takes the whole list, with the deleted deployments and what they held | Open. Proposed 2026-12-04 |
| A prune rule with a condition | Every built rule prunes at a delete or never. A rule by age or by count, for statuses first, is not designed. It would be part of the protocol and would run in the fold | Not designed |
| The bytes of a deleted secret | The row is pruned at its delete. The sealed bytes stay in the blocks that wrote them. The user asked for a crypto shred of the ciphertext as the ideal | Not built. [Hard deletion after a removal](user-signed-mutations-and-two-key-secrets.md#hard-deletion-after-a-removal) holds candidates for a related goal |
| The deleted values | A delete of a secret, a plain value or an asset prunes every version of it. Whether a plain value or an asset is kept after its delete, as a deployment is, was not discussed | Open |
| The reconciliation state as a defined set | The node projection tree is derived from the tables by its own fold. Nothing states the reconciliation state as a rule of the data model | Not built. The user does not require it |

### Identity and paths

Stated by the user on 2026-12-03: the identity of an entity is independent of
its path, the same entity can be in more than one place of a tree, and a
scope is a selector of entities. A scope stated as positions would need a
large update to select the same entities after a list shifts.

- Every list of the built trees is keyed by the id of its element, so no
  path shifts.
- The built scope is a list of paths, derived from the rules at each
  computation and not stored ([Scope](../engineering/api.md#scope)).
- An entity is at one path today. A move to another space is a clone and a
  delete, so the entity at the new path has a new id.

### The store

The agreed direction for leaf bodies is a handle into a pool, hot in memory
and cold on disk, with no change to the logical model (see
[Bodies behind handles](node-projection-tree.md#bodies-behind-handles)).

| Point | Statement | Standing |
|---|---|---|
| Columns | The versions of one deployment differ little, so a columnar store with compression fits them | Direction from the user |
| A column of version hashes | A hash over the versions of a deployment and the proof of one version are computed from the hashes alone, with no body read | Proposed |
| One copy | A version is a logged payload and a row of `deployment_versions`, so the database holds it twice today. The store is the compacted file of the core stream with an index by entity, or it replaces the table. It is not a third copy | Proposed |
| Status history | Every status is state since 2026-12-03, so the history is under the state root of the reported tree. It is the larger and more uniform data, and the same store serves it | Proposed |

## Scope

The scope of a viewer by permission is built: what its grants allow. The
rest of this section is not built.

### By interest

A browser folds everything it may see. That does not hold at the size the
node projection tree is planned for. A connection can take less than its
permission: the paths the page shows.

| | Permission | Interest |
|---|---|---|
| Decided by | The server, from the grants | The client, for each connection |
| Changes | With a grant or a policy | With every navigation |
| A gained path | A snapshot of the scope | A snapshot of that path alone |

The delta of a connection is the dirty set within its permission and its
interest.

Interest changes the frontend. The stores hold everything visible today, and
search, counts and filters run over all of it in the browser. With interest a
page subscribes to what it shows, and a question over the whole cluster is a
query to the server.

The proposal is permission alone in the first step. History read on request
is the first use of interest.

### What a user learns outside its scope

A user receives the levels between a root and its paths. Everything else on
the way is a hash.

- It learns that other subtrees exist beside its own.
- It learns the shape of the trie above its own keys at each level, which
  bounds the number of other keys and does not name them.
- When it receives a frame it learns whether a subtree beside its own changed
  since its last frame.
- It learns no key, name or content outside its scope.

A user that takes a path receives the hash of each leaf beside it. A leaf
with few possible values could be confirmed from its hash by a guess of its
whole content, with the time and the sequence numbers of its write.

Agreed on 2026-12-01: this is accepted, and no salt or nonce is added to a
leaf.

- The worst case is a compromised account of the cluster that learns a small
  fact about the space of another team. That fact is not sensitive.
- No secret can be learned this way. A sealed secret holds a random nonce,
  and a password hash and a token hash cannot be guessed.
- A leaf holds no signature of its author (decided 2026-12-03), so a
  signature does not make the hash of a leaf unguessable. A salt is
  considered for every leaf before leaf hashes are sent.

Tenants share no tree.

### Hashes for a holder of a part

Stated by the user on 2026-12-02: a state tree has value with no hashes. It
records which change matters to which consumer, it supports pruning, and it
is a formal structure of the data. A consumer then receives its pruned
projection and is not aware of the rest of the tree or of the changes to it.

- In the base case of 2026-12-02 verification is performed by a holder of the
  full state. An identity with a view of the full tree can receive it, compute
  the hashes itself and check the signed root. An identity with a view of a
  part receives the changes to its part and nothing else.
- A user that is sent no hashes learns none of the points in
  [What a user learns outside its scope](#what-a-user-learns-outside-its-scope).
  The user named those points on 2026-12-02 as a cost of sending hashes to a
  holder of a part.
- The statements in this note that a user checks its part against a root
  describe the partial direction, which stays possible. See
  [Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification).
- Not decided: whether the frame for a user carries hashes.

## Pressure on the direct translation

The direct translation does not answer the points below. Each lists
candidates. None is chosen.

### Entities with parts of different visibility

A leaf is hashed whole, so it cannot be sent with a field cleared. Some
entities hold a part that the reader of the rest may not read.

| Entity | Part |
|---|---|
| `User` | `authentication`, `password_hash` |
| `AgentSession`, `UserSession` | The token hash |
| `Secret` | `sealed` |

| Candidate | Statement |
|---|---|
| Split the entity in the core module | A credential entity keyed by the user and a token entity keyed by the session. The tree stays a translation, and each entity has one visibility |
| Split in the tree only | The entity stays whole in the log and the tree holds it as two leaves. The tree is no longer a translation |

`Secret.sealed` may need neither. A reader of the secret would receive a
ciphertext it cannot open. The two-key direction gives a user the ciphertext
in any case.

### Visibility through a relation

Some entities are visible through another entity and not through their own
place in the tree.

| Entity | Visible to |
|---|---|
| `Node` | A user of a space the node may run, under the node access policies |
| `NetworkPolicy` | A user of a space that a peer of the policy resolves to |
| `NodeStatus` | As `Node` |

In the direct translation the scope of such a user lists these entities one
by one. The scope grows with their number and changes when they change.

| Candidate | Statement |
|---|---|
| A list in the scope | Nothing is added to a tree. A user of one space on a large cluster has a scope with an entry for each node |
| Derived groups | A branch of the nodes that may run each space, as the peer groups of the node projection tree. It is derived, so it is not in a state tree |
| A change of the rule | For example a policy is placed under the space of its source. The data model changes and the tree stays a translation |

### Where a scope is held

A node's scope is a leaf of the node projection tree, which is derived. A
state tree holds nothing derived.

| Candidate | Statement |
|---|---|
| Held by the leader | The leader computes the scope and sends it with a snapshot. Nothing commits to it. This is the first step |
| A leaf of a derived tree | A branch of users in the node projection tree, or a further derived tree. A user then holds a part of it |

A scope that nothing commits to cannot be checked by its user. The same check
is not built for a node.

### Lists

A list of deployments shows a few fields of the newest version of each. The
direct translation has no smaller leaf, so a list takes whole versions. This
matters once scope follows interest. No candidate is proposed before then.

## Open questions

- How is the path of a write resolved in a state tree, and does the
  definition ever state how an element of a list is identified?
- Are the time and the author of a write shown in lists, and from where?
- Does the assignment leaf carry `acceptance`, or `authorship` alone?
- An agent session acts for its user with fewer rights (`Delegated`). Is its
  scope computed apart from the user's?
- Are the values the leader signs kept as a list, or named as one hash that
  identifies the state of a tenant at a block?
- Does a browser check hashes, or only agents and scripts?
- Does a snapshot after a scope change send the whole scope, as for a node,
  or only the paths gained?
- Which rule prunes a status, and when? The histories grow with every
  report, and no rule prunes one today.
- Is a deleted plain value or asset kept in the tree as a deleted deployment
  is? Today a delete prunes every version of it.
- Is the descriptor of a list a sibling of the list, as built, or the list
  itself?
