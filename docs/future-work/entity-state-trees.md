# Entity state trees

A proposal to give a user what a node has: a hashed tree of state, pruned to
what the user may see. The tree holds the entities of the data model as they
are, one tree for each stream. It replaces the per-connection filter of the
browser stream, and its root is the state root of the stream.

## Status

Nothing in this note is built. It records a discussion held on 2026-11-28.

| Topic | Section | Standing |
|---|---|---|
| A tree for users that repeats the mechanism of the node projection tree | [Direction](#direction) | Proposed. The user asked for it to be written up |
| An independent tree for each stream | [One tree for each stream](#one-tree-for-each-stream) | Agreed |
| No further live-state tree | [The live-state root](#the-live-state-root) | Stated by the user |
| The shape is designed from scratch and is not tied to what the browser stream sends today | [Shape](#shape) | Direction from the user |
| The first shape is a direct translation of the entities, grouped by space | [Shape](#shape) | Direction from the user. The translation here is proposed |
| The trees carry none of the derived counts and flags of `EntityMeta` | [Entity meta](#entity-meta) | Suspected by the user. Supported here |
| The author and the write of an entity are special data that belong to the entity and are under its hash | [The write facts of an entity](#the-write-facts-of-an-entity) | Preferred by the user, who holds a special field and a wrapper to be interchangeable. The data model files use a wrapper type for each entity, as the user asked |
| The author's signature is over the entity without the write facts | [What the leader's signature covers](#what-the-leaders-signature-covers) | Agreed |
| A deployment version is retained while it is current or a retained instance pins it | [Retained versions and history](#retained-versions-and-history) | Agreed. It is the rule in force today |
| Retained versions and the full history as two branches | [Retained versions and history](#retained-versions-and-history) | Raised by the user, who is open to it being redundant. Recommended here |
| History is not sent with the tree. It is held behind a handle and read on request, and its store may be compressed and columnar | [History behind a handle](#history-behind-a-handle) | Direction from the user. The details are proposed |
| The scope of a user is what its grants allow. A narrower scope by interest comes later | [Scope](#scope) | Proposed; not confirmed |
| Where the direct translation is not enough | [Pressure on the direct translation](#pressure-on-the-direct-translation) | Open. Each point lists candidates and no choice |

The shape is defined in `datamodel/materialised_state_trees_proposed/`. The
mechanism it reuses is recorded in
[node-projection-tree.md](node-projection-tree.md). The streams are recorded
in [event-log-storage.md](event-log-storage.md#streams).

The sizes and costs in this note are estimates. Nothing was measured.

## Direction

The browser stream does by hand what the node projection tree does by
structure (`webuihandler/visibility.go`).

| The browser stream today | With a tree |
|---|---|
| `entityVisible` decides each mutation. Each connection keeps a map from deployment to space and from instance to deployment | The path of a leaf holds its space. The delta of a user is the dirty set of the commit within its scope |
| `needsReset` finds a commit that changes what the viewer may see, and the stream sends a fresh snapshot | The scope of the user changed, and a snapshot follows |
| A delete is forwarded only if the connection sent the entity. Each connection keeps the set it sent | A removed path within the scope |
| Sessions and a user's own grants reach only their owner | A branch for each user |
| The `node_access` sidecar is derived for each viewer | Open. See [Visibility through a relation](#visibility-through-a-relation) |
| `browserEntity` clears the fields a browser may not read | Open. See [Entities with parts of different visibility](#entities-with-parts-of-different-visibility) |

The tree, the scope, the dirty set, the frame and the stored form in
`lib/projection` work on paths and bytes. The fold from entities to paths is
the new part.

## One tree for each stream

A tenant has three state trees, one for each stream that holds entities.

| Tree | Stream | Holds |
|---|---|---|
| `CoreStateTree` | Core | Deployments and their versions, instances, nodes, spaces, values, policies, users, grants, settings, keyslots |
| `ReportedStateTree` | Node-reported | The newest status of each instance and node, and the chunk records |
| `SessionStateTree` | Sessions | Agent sessions and user sessions |

- Each tree has its own root. The roots are not combined into one tree.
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
  one stream is then sent its head and two hashes. This is proposed and not
  confirmed.
- A frame carries the block number of the tenant (see
  [Numbers](event-log-storage.md#numbers)). It carries the root of each tree
  it holds a part of.
- The node projection tree stays a fourth tree. It is derived from the core
  stream alone. One tree for nodes and users was explored and set aside (see
  [One tree for nodes and users](node-projection-tree.md#one-tree-for-nodes-and-users)).
- The control stream has no tree.

### The live-state root

[Two roots](node-projection-tree.md#two-roots) names a live-state root that is
needed once a stream is pruned, and defers it with pruning. The roots of the
three state trees are that root, one for each stream. A stream that is pruned
records the root of its own tree at the checkpoint. No further tree is
planned.

A state tree holds every logged entity of its stream, so it is complete by
construction. What a user may not read is outside the user's scope. It is not
outside the tree.

The same section records that a tree whose leaves are base entities did not
fit a node, which needs a transformation of them. That finding stands. A user
reads the entities themselves.

`asset_store` is outside the write log and stays outside the trees.

## Shape

The shape is designed from scratch. It does not start from what the browser
stream sends today. The first shape is a direct translation of the entities
of the core module.

| Rule | Statement |
|---|---|
| A leaf is an entity | A leaf is one entity, or one version of a versioned entity, as the core module defines it. It is held in a wrapper with the facts of its write (see [The write facts of an entity](#the-write-facts-of-an-entity)). Nothing is added to the entity |
| An entity is under its owner | The space or the user it names. An entity that names neither is under `cluster` |
| A path is a function of the leaf | The fold reads the entity alone to place it. A status is the exception: it is under the space of its instance |
| Nothing is derived | A state tree holds no value that the fold computes from other entities |

```
CoreStateTree
  cluster
    system_config
    nodes[node]
    network_policies[policy]
    space_domain_policies[policy]
    node_access_policies[policy]
    grant_templates[template]
    global_rules[rule]
    nix_store_resets[reset]
    keyslots[keyslot]
  spaces[space]
    space
    deployments[deployment][version]         the retained versions
    instances[instance]
    secrets[secret][version]
    configs[config][version]
    value_directories[directory]
    assets[asset][version]
    asset_directories[directory]
    deployment_history[deployment][version]  every version
  users[user]
    user
    grants[grant]

ReportedStateTree
  spaces[space]
    instance_statuses[instance]
  node_statuses[node]
  log_chunks[chunk]
  deployment_metrics_chunks[chunk]
  node_metrics_chunks[chunk]

SessionStateTree
  users[user]
    agent_sessions[session]
    user_sessions[session]
  unowned[session]
```

The hash and path conventions are those of the node projection tree: a hash
that covers content alone, keyed arrays in key order, and paths as lists of
integers.

### A version is under the space it names

A deployment can move to another space. Each version names one space, and it
is placed under that space.

- A move adds a version under the new space. The versions under the old space
  stay where they are.
- A version that an instance still pins after a move is retained under the
  old space, beside that instance, whose space does not change.
- A user reads the versions that were written in a space it may see.

This differs from the stream today, where the newest version decides for all
of them: a deployment moved into a viewer's space ships its whole history and
one moved out ships none. The same holds for the versions of a secret, a
config and an asset. This change of rule is not confirmed.

## Entity meta

The stream today sends `EntityMeta` beside each entity. It mixes two kinds of
fact.

| Field | Kind | Use today | In the trees |
|---|---|---|---|
| `updated_time`, `updated_seq`, `updated_actor` | The write that produced the entity | Shown in lists and pages. `updated_seq` is the token a write names as `expected_seq` | See [The write facts of an entity](#the-write-facts-of-an-entity) |
| `created_time` | The first write | Shown | For a versioned entity, the write facts of version 1. For the others it is read from history, or kept as a second write fact. Not decided |
| `version` | A count | Counts the writes of a deployment | The key of the version leaf |
| `spec_version` | A count | Counts the spec changes of a deployment. The preparer status names it | A count over every version, which a holder of the retained versions cannot compute. Candidates: the hash of the spec, or a field of the entity |
| `value_version` | A count | Counts the value changes of a secret, config or asset apart from renames | As `spec_version`. An asset already holds its `sha256` |
| `deleted` | A flag | Marks a retained version of a deleted deployment | Open. See [A deleted deployment with pinned versions](#a-deleted-deployment-with-pinned-versions) |

The counts and the flag are not carried.

### The write facts of an entity

Earlier notes touch this and none settles it.

| Note | What it records |
|---|---|
| [api.md](../engineering/api.md) | A payload holds authored facts only. `author` and `created_time` were payload fields and were removed. Meta is stamped from the rows and is never in the log. The newest version of a renamed value carries the rename's write and not its own |
| [write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md#thin-base-state) | The committed state maps an entity key to the hash of its payload and its sequence. `EntityMeta` stays out as derived |
| [user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md#what-is-signed) | The author signs the payload. `seq`, `time` and `actor` sit apart so that what the server fills stays outside the author's signature. The primary's acceptance signature covers what it assigns |
| [event-log-storage.md](event-log-storage.md) | A write holds its `time` and `actor` once for its mutations, and its tenant block holds the numbers. A mutation holds the payload and the author's signature |

The user's preference is that the author and the write are special data of
the entity itself. They are stored once in the block, in the header of the
event, and they are under the hash of the entity. Two forms were raised.

| Form | Shape | Standing |
|---|---|---|
| A special field | `Entity { _metadata { author, block }, ...fields }` | Raised by the user |
| A wrapper | `EntityWrapper { _metadata, entity }` | Raised by the user. Recommended here |

The recommendation is the wrapper as the shape of the bytes and of the hash,
with the special field as the way the data model language reads it.

- Two parties state different things. The author states the fields and the
  write the entity replaces. The leader states the number and the time. The
  author cannot sign what the leader assigns, so the author's signature
  covers the entity without the leader's facts in either form.
- A signature cannot be inside what it signs. The author's signature is a
  write fact too, and it travels with the entity to a node that checks it.
- The logged payload is never encoded again (see
  [What is signed](user-signed-mutations-and-two-key-secrets.md#what-is-signed)).
  The wrapper holds those bytes whole. A field placed inside them changes
  them.
- A leaf of a state tree is already the wrapper: a key, a hash, the entity
  and the write facts. No type is added for each entity.
- An entity embedded in another leaf, such as the deployment in an assignment
  of the node projection tree, is embedded with or without its write facts by
  choice.
- In the data model language every `root` type has the write facts as an
  implicit member, so a law or a query reads `entity._written.author`. It is
  not declared on each type.

In the data model files the write facts are the type `WriteMetadata`, with
the leader's part as `acceptance` and the author's part as `authorship`. Each
entity of the core tree and the session tree has a wrapper type, such as
`DeploymentWrapper { metadata, entity }`, and a leaf holds the wrapper.

The leaves of the reported tree have no wrapper. A status is reported by a
node and holds that node's clock in `updated_at`, and no user reads a chunk
record. This exception was chosen while writing the files and is not
confirmed.

Proposed content, which is the header of the event that wrote the leaf:

| Fact | Source | Note |
|---|---|---|
| `block_seq` | The tenant block | The block that wrote the entity (see [Numbers](event-log-storage.md#numbers)). It places the entity in the order of the tenant's state |
| `write_seq` | The stream block | The number of the write in the entity's stream. It names the write, and it is the write token |
| `time` | The write | Kept in the leaf, because a pruned stream no longer holds the write |
| `author` | The write event | An event has one author. A reaction of the primary, such as the scheduler, is an event of its own, authored by the primary (see [Streams and writes](event-log-storage.md#streams-and-writes)) |
| `replaces` | The mutation | The `write_seq` of the write this one replaced. Absent on a create. The author states it and signs it with the entity (see [Idempotency](event-log-storage.md#idempotency)). Proposed 2026-11-29 |
| The author's signature | The mutation | When signed mutations exist. It covers the entity and `replaces` |

### What the leader's signature covers

The leader signs once for a block, over the chain head of each stream and the
roots. It does not sign an entity. The discussion of 2026-11-28 agreed that
the author's signature is over the entity without the write facts. The rest
of this section is proposed.

| Holder | How it checks the write facts of an entity |
|---|---|
| A holder of the log | The chain of a stream covers the numbers, the time, the actor and the mutations of every write. Nothing more is needed |
| A holder of a pruned tree | It has no event. The facts are checked only if the hash of the leaf covers them |

So the hash of a leaf covers the wrapped form:

```
leaf hash = H(write facts, H(payload bytes))
```

- The leader's signature covers the root, and through the path it covers the
  write facts of every leaf.
- The author's signature is checked against the payload bytes, which the
  inner hash keeps whole.
- The entity id and the version are not write facts. The path of the leaf
  holds them, and the path is under the root.
- A holder can be given the write facts and the inner hash without the
  payload.

### The pair and the node projection tree

The write facts are a pair beside the payload. They are never inside the
payload's hash. Raised by the user on 2026-11-28; the split below is proposed.

| Part | Stated by | Hash | Read by |
|---|---|---|---|
| Payload | The author | `H(payload bytes)` | Nodes and users |
| Authorship: the author and the author's signature | The author | With the payload wherever a reader checks it | Nodes and users, once mutations are signed |
| Acceptance: `block_seq`, `write_seq` and `time` | The leader | In the leaf of a state tree only | Users |

- The node projection tree embeds payloads and no acceptance facts. It keeps
  no sequence number, and a write that changes the acceptance facts of an
  entity and not its payload sends a node nothing.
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
| `author` | With signed mutations, the author's signature against the author's key. Without them, and for a mutation of the system, that the leader stated it |

- The facts are a fixed function of the log, so every holder of the log
  reaches the same root. A tree then holds a sequence number, which the node
  projection tree does not.
- A version leaf holds the write that produced that version. The exception
  for a renamed value goes.
- A delete leaves no leaf. Its write facts are in the log alone.

## Retained versions and history

The rule in force stays: a deployment version is retained while it is the
current one or a retained instance pins it. It is a derived rule of the fold
(see
[Retention](write-log-state-hash-and-protocol-version.md#retention)).

The proposal holds versions in two branches of a space.

| Branch | Holds | Changes |
|---|---|---|
| `deployments` | The versions the rule keeps | A version is added when written and removed when nothing pins it |
| `deployment_history` | Every version that named the space | A version is added. Nothing is changed or removed |

A retained version is in both. Its body is held once (see
[History behind a handle](#history-behind-a-handle)).

### Whether the split is redundant

The retained set can be derived from one branch of all versions: the newest
version and the versions the retained instances pin. The split adds no fact.
It is kept for what a branch boundary gives.

- A scope takes branches. With one branch of versions, a scope that takes the
  retained ones lists them one by one, and changes with every rollout.
- `deployment_history` is never changed, so it can be held cold and stored in
  a form that only appends.
- A holder can drop the body of `deployment_history` and keep its hash. The
  root still verifies. A start from a snapshot needs the retained versions and
  not the history.

Values differ. Every version of a live secret, config or asset is retained,
and a delete removes the versions with the identity. They have one branch and
no history.

Instances have no history in the tree. A finalised instance that retention
removes is in the log alone.

## History behind a handle

The agreed direction for leaf bodies is a handle into a pool, hot in memory
and cold on disk, with no change to the logical model (see
[Bodies behind handles](node-projection-tree.md#bodies-behind-handles)). This
section applies it to a branch.

- A pruned tree already holds what it does not take as a hash. A user takes
  `deployments` of a space and not `deployment_history`, which reaches it as
  one hash.
- A read of history is a request for the path of one deployment at the root
  the client holds. The answer is that branch with the hashes that connect it
  to the hash the client has.
- A read is one answer and not a subscription. Versions are only added, and a
  new version in `deployments` tells the client that the history grew.
- The leader holds a history branch as a hash and a handle. It holds no trie
  node for a version. The retained versions stay in memory, since the node
  projection tree reads them.

### The store

| Point | Statement | Standing |
|---|---|---|
| Columns | The versions of one deployment differ little, so a columnar store with compression fits them | Direction from the user |
| A column of leaf hashes | The hash of a branch and the proof of one version are computed from the hashes alone, with no body read. The hash of the branch keeps the definition of the tree | Proposed |
| One copy | A version is a logged payload. The store is the compacted file of the core stream with an index by entity, or it replaces the `deployment_versions` table. It is not a third copy | Proposed |
| Status history | The history of a status is the log of the node-reported stream, which is pruned as a prefix. It is not under a root. It is the larger and more uniform data, and the same store serves it | Proposed |

## Scope

### By permission

The scope of a user is the list of paths its grants allow. It is derived from
grants, templates, global rules and the node access policies. A commit that
changes it sends the user a snapshot, as the stream does today.

The layout follows the selectors of a rule: space, then entity type, then
entity. A grant on a space and a type takes one branch. A grant on one entity
takes the branch of that entity.

A scope is derived, so it is not in a state tree. See
[Where a scope is held](#where-a-scope-is-held).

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
that a user may not read therefore holds nothing that can be guessed from its
hash.

Tenants share no tree.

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
| `SystemConfig` | `master_password_hash` |
| `Secret` | `sealed` |

| Candidate | Statement |
|---|---|
| Split the entity in the core module | A credential entity keyed by the user, a token entity keyed by the session, the master password as an entity of its own. The tree stays a translation, and each entity has one visibility |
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
| A link `UserSession` | The user who issued it, beside the user it is for |
| `NodeStatus` | As `Node` |

In the direct translation the scope of such a user lists these entities one
by one. The scope grows with their number and changes when they change.

| Candidate | Statement |
|---|---|
| A list in the scope | Nothing is added to a tree. A user of one space on a large cluster has a scope with an entry for each node |
| Derived groups | A branch of the nodes that may run each space, as the peer groups of the node projection tree. It is derived, so it is not in a state tree |
| A change of the rule | For example a policy is placed under the space of its source. The data model changes and the tree stays a translation |

### A deleted deployment with pinned versions

A deployment that is deleted keeps the versions that retained instances pin.
The stream marks them with `meta.deleted`. With no meta, a reader cannot tell
them from the versions of a live deployment.

| Candidate | Statement |
|---|---|
| A delete is a version | The last version of a deployment states that it is deleted. The fact is in the entity |
| A marker in the tree | A leaf beside the versions. The tree is no longer a translation |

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

## Differences from the node projection tree

| | Node projection tree | State trees |
|---|---|---|
| Leaves | A transformation of state: routes, DNS, rules by side | The entities as they are |
| Scope | Decided by the leader alone, and held in the tree | Permission, and later interest. Not in a state tree |
| Receivers | Nodes, which stay connected | Browsers, agents and scripts, which come and go |
| Root | One | One for each stream |
| A subtree held as a hash by the leader | None | `deployment_history` |

## Wire and frontend

- A connection opens with a snapshot of its scope and then receives a frame
  for each commit that changes something in it, as a node does.
- The proposed first step leaves the frontend stores as they are. A follower
  in the browser applies each frame and yields the creates, updates and
  deletes the stores fold today. A worker's `Follower` does the same for the
  shapes a node used before the tree.
- A write endpoint answers with a `CoreWriteUpdate` receipt today. What a
  write answers with is open.
- `/v1/global/events`, the one-shot form for agents and scripts, is a
  snapshot frame.

## Cost

- The leader holds a second set of trees. Their size is of the order of the
  node projection tree, since both grow with instances. The bodies are shared
  through the pool once it exists.
- A status report from a node hashes one path of the reported tree.
- Version history is not in memory.

## Open questions

- Is a version under the space it names, or under the space of the newest
  version as the stream decides today?
- Are the time and the author of a write shown in lists, and from where?
- What replaces `spec_version` and `value_version`: a hash, or a field?
- An agent session acts for its user with fewer rights (`Delegated`). Is its
  scope computed apart from the user's?
- Are the values the leader signs kept as a list, or named as one hash that
  identifies the state of a tenant at a block?
- Does a browser check hashes, or only agents and scripts?
- Does a snapshot after a scope change send the whole scope, as for a node,
  or only the paths gained?
- Is the status history given a root at a checkpoint when the node-reported
  stream is pruned?
- Does `deployment_history` have a counterpart for secrets, configs and
  assets that were deleted? Today a delete removes their versions from the
  state.
- The order of this work against the readers of a worker's stored tree and
  the scheduler work in the mutation.
