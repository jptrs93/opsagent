# Entity state trees

A proposal to give a user what a node has: a hashed tree of state, pruned to
what the user may see. The tree holds the entities of the data model as they
are, one tree for each stream. It replaces the per-connection filter of the
browser stream, and its root is the state root of the stream.

## Status

Nothing in this note is built. It records a discussion held on 2026-11-28,
with the form of the definition and the deployment branch from 2026-11-29
and the grant model from 2026-11-30.

| Topic | Section | Standing |
|---|---|---|
| A tree for users that repeats the mechanism of the node projection tree | [Direction](#direction) | Proposed. The user asked for it to be written up |
| An independent tree for each stream | [One tree for each stream](#one-tree-for-each-stream) | Agreed |
| No further live-state tree | [The live-state root](#the-live-state-root) | Stated by the user |
| The shape is designed from scratch and is not tied to what the browser stream sends today | [Shape](#shape) | Direction from the user |
| The first shape is a direct translation of the entities, grouped by space | [Shape](#shape) | Direction from the user. The translation here is proposed |
| The trees carry none of the derived counts and flags of `EntityMeta` | [Entity meta](#entity-meta) | Suspected by the user. Supported here |
| A definition states the structure: the nesting and where a leaf is. How a path is resolved, what is hashed and what is sent are not part of it | [How a tree is written](#how-a-tree-is-written) | The `leaf` keyword was asked for by the user. On 2026-11-30 the user removed a `tree` keyword, asked for lists and no maps, and asked that `[key]` gain no meaning in a tree |
| Every entity belongs to one space for life. A space move deletes the object and clones it into the new space from version 1 | [An entity belongs to one space for life](#an-entity-belongs-to-one-space-for-life) | Agreed 2026-11-30. The clone does not record its origin in state. The plan is in [space-move-as-clone.md](space-move-as-clone.md) |
| The author and the write of an entity are special data that belong to the entity and are under its hash | [The write facts of an entity](#the-write-facts-of-an-entity) | Preferred by the user. On 2026-11-30 the user chose a wrapper type for every entity, written in the data model files |
| The author's signature is over the version, the author's time and the canonical encoding of the entity. The leader's facts are outside it | [What the author signs](event-log-storage.md#what-the-author-signs) | Agreed. The leader's facts on 2026-11-28, the version, the author's time and the canonical encoding on 2026-11-30 |
| The author states the time of a write. It is in `authorship`, and `acceptance.time - authorship.time` is the lag of the write | [The write facts of an entity](#the-write-facts-of-an-entity) | Agreed 2026-11-30 |
| `EntityMeta` is retired, and the implementation follows the data model | [Entity meta](#entity-meta) | Stated by the user 2026-11-30. Not built |
| `spec_version` is removed | [The spec version](#the-spec-version) | Decided by the user 2026-11-30. Built on the same day |
| The assignment leaf of the node projection tree carries the write metadata of the entities it embeds, as sibling fields | [The pair and the node projection tree](#the-pair-and-the-node-projection-tree) | Raised by the user 2026-11-30. A field for each embedded entity is proposed. Not built |
| A deployment version is retained while it is current or a retained instance pins it | [Retained versions and history](#retained-versions-and-history) | Agreed. It is the rule in force today |
| A deployment is an element with its id, a `live_versions` leaf of version numbers, and a leaf for each version | [Retained versions and history](#retained-versions-and-history) | Shape given by the user on 2026-11-30. It replaces the two leaves `live` and `history` of 2026-11-29 |
| The version of an entity is in its write metadata, counts its writes, and takes the place of `replaces` | [The write facts of an entity](#the-write-facts-of-an-entity) | Agreed 2026-11-30. A delete as the next version is proposed |
| A user does not take the versions of a deployment that are not live. The store of old versions may be compressed and columnar | [Old versions](#old-versions) | Direction from the user for the store. The rest is proposed and follows the shape of 2026-11-30 |
| A grant is an entity under `cluster` that selects its users. There are no global rules and no branch for each user in the core tree. A user's scope takes the grants that select it | [Grants select users](#grants-select-users) | Agreed 2026-11-30. The grant entity is built; the tree is not |
| Groups are deferred. Users are not placed under groups | [Grants select users](#grants-select-users) | Agreed 2026-11-30 |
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
| Sessions reach only their owner | A branch for each user in the session tree |
| A grant reaches the users it selects and a viewer with View on Access | The scope of a user holds the path of each grant that selects it |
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
| A leaf is an entity | A leaf is one entity, or one version of a versioned entity, as the core module defines it, in a wrapper with the facts of its write (see [The write facts of an entity](#the-write-facts-of-an-entity)). Nothing is added to the entity |
| An entity is under its owner | The space it names. An entity that names none is under `cluster`. A grant selects users and is under `cluster` (see [Grants select users](#grants-select-users)). A user is an element of `users`. An instance is under its deployment, and its status likewise in the reported tree: the user stated on 2026-11-30 that a grant works at the level of a deployment and that an instance is never granted apart from it |
| A path is a function of the leaf | The fold reads the entity alone to place it, from fields that do not change (see [An entity belongs to one space for life](#an-entity-belongs-to-one-space-for-life)). A status is placed as its instance is |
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
    grants[grant]
    nix_store_resets[reset]
    keyslots[keyslot]
  spaces[space]
    space
    deployments[deployment]
      id
      live_versions                          the numbers of the retained versions
      versions[version]
      instances[instance]
    secrets[secret][version]
    plain_values[plain_value][version]
    vault_directories[directory]
    assets[asset][version]
    asset_directories[directory]
  users[user]

ReportedStateTree
  spaces[space]
    deployments[deployment]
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

The node projection tree has built conventions for hashes and paths: a hash
that covers content alone, lists in the order of the id of their elements,
and paths as lists of integers. Whether the state trees take them as they are
is not settled (see [How a tree is written](#how-a-tree-is-written)).

### How a tree is written

The files first listed every level as a type: a `...Branch` or a `...Leaf`
with a `hash` field, the key of an element beside it, and a wrapper type for
each entity. That was a picture of the generic structure drawn by hand. The
code in `lib/projection` has one node type for every level, and a path already
skips the wrapper levels. The key of a leaf was also stated twice, beside the
entity and inside it, with no law that tied the two.

A definition now states the structure and nothing more.

| Stated | How |
|---|---|
| The nesting | A record type is a level. A list is a level of elements |
| Where a leaf is | `leaf T` on the field. The value is held whole from there down |
| The write facts | Each entity is in a wrapper type, `{ metadata, entity }` |

```text
type DeploymentWrapper {
    metadata@1: WriteMetadata
    deployment@2: core.Deployment
}

type CoreStateTree mat {
    cluster@1: type Cluster {
        system_config@1: leaf SystemConfigWrapper
        nodes@2: []leaf NodeWrapper
        ...
    }
    spaces@2: []type SpaceState {
        space@1: leaf SpaceWrapper
        deployments@2: []type DeploymentState {
            id@1: leaf core.Deployment.id
            live_versions@2: leaf []u32
            versions@3: []leaf DeploymentWrapper
            instances@4: []leaf InstanceWrapper
        }
        secrets@3: []type SecretState {
            id@1: leaf core.Secret.id
            versions@2: []leaf SecretWrapper
        }
        ...
    }
    users@3: []leaf UserWrapper
}
```

The user's directions of 2026-11-30:

- There is no keyword for a tree. The top type is a `mat`. A `tree` modifier
  was built and removed the same day. What such keywords are for, beyond
  `root` deciding what the view mode shows, is not settled.
- The trees use lists and no maps. A map is mostly a way to look an element
  up, and the list is the thing to reason about. The language allows a map in
  a tree. These files do not use one.
- The files hold no laws.
- `[key]` has no meaning of its own in a tree. Its meaning is the identifier
  of an entity instance, the one a mutation names as its `entity_id`. No
  field of a tree level is marked as a key.
- The definition is the structure. How the dirty paths of a write are
  resolved is open, and so is what is hashed and what is sent.
- Every entity is in a wrapper type.

What the language checks is one rule: a leaf holds no leaf. An earlier form
of 2026-11-30 checked more: that every field beside a leaf is a leaf or a
level, and that the element of a list states one `[key]` field. Those checks
were removed.

How an element of a list is identified is stated in the header of the file
and not in the language:

| Element | Identified by |
|---|---|
| A wrapped entity | The id of the entity |
| A version of a deployment, secret, plain value or asset | `metadata.authorship.version` |
| `DeploymentState`, `SecretState`, `PlainValueState`, `AssetState` | Its `id` leaf |
| `SpaceState` | The id of the entity in its `space` leaf |

Chosen while writing and not confirmed:

- `SpaceState` has no id field of its own, since the leaf
  beside it holds the id. `ReportedSpace` and `UserSessions` have one, since
  they hold no such leaf.
- `SecretState`, `PlainValueState` and `AssetState` follow the shape of
  `DeploymentState` without `live_versions`, since every version of a live
  value is retained.
- The node projection tree is written the same way, with the id of an element
  as a plain first field or a leaf. Its paths are built and are stated in the
  header of its file.

### An entity belongs to one space for life

Agreed on 2026-11-30: every entity belongs to one space for its whole
lifetime. The plan to build it, with the volume of a deployment and the
conversion of existing history, is in
[space-move-as-clone.md](space-move-as-clone.md).

| Point | Statement |
|---|---|
| A move stays an operation | A user moves an object to another space as easily as today |
| What a move does | It deletes the object and creates a clone with the same value in the new space, with a new id |
| The clone | It starts from version 1 |
| References | Every reference to the old object is changed to the clone |
| Atomic | The delete, the create and the reference changes are validated and written as one transaction |
| The cost | A move restarts containers in some cases |
| The origin | The state of the clone does not name the old object. The mutation in the log that creates it does |

The reason is that permissions and history are unclear when an object changes
space. With a fixed space:

- The path of an entity is a function of fields that never change.
- The versions of an object are all under one space. A deployment is not an
  exception.
- The old object stays under the old space as a deleted object, with its
  versions. Its history is not carried to the clone.

Before this, each version of a value was placed under the space that version
named, and a deployment was under the space of its current version. Those
rules are replaced.

The core module still allows the space of a deployment, a value and an asset
to change. It is not changed yet.

### Grants select users

Agreed on 2026-11-30. The grant entity and its API are built (see
[auth.md](../engineering/auth.md)). The tree is not.

| Point | Statement |
|---|---|
| A grant is an entity of its own | It applies a rule or a template to a user selector: `exact_users`, or `all_users_excluding`. It has the shape of a policy: an optional `name`, `disabled`, and `builtin` |
| No global rules | A rule for everyone is a grant for all users |
| Where it sits | One list, `cluster.grants`. `users` is a list of user leaves with nothing under a user |
| What a user sees | The grants that select it. Its scope holds the path of each. A viewer with View on Access takes the whole list |
| Groups | Deferred. A group would be an entity in a `groups` list beside `grants`, holding the ids of its members, and a selector would gain a field that names groups |

A grant is not copied under each user it selects. A grant for all users would
be one copy for each user, and one edit would dirty every copy.

Users are not placed under groups with a copy in each group, as the node
projection tree places peers under spaces. The user raised it on 2026-11-30
and it was not taken, for these reasons:

- The visibility of users is not by group. Every user may view every user by
  default, so a scope takes `users` as one path.
- A state tree holds each entity once and nothing derived. Copies would need
  a rule that keeps them equal.
- A user entity changes at each login, which would dirty one path for each
  group of the user.
- Users number in the hundreds or thousands.

If visibility of users became strictly by team and teams became large, the
grouping would be a derived tree beside the state tree, as the node
projection tree is beside the core state.

Two effects of the selector on what a user sees:

- A former global rule needed View on Access to be seen. As a grant for all
  users it selects every user, and every user sees it.
- A grant that lists several users shows each of them the ids of the others.

## Entity meta

The stream today sends `EntityMeta` beside each entity. It mixes two kinds of
fact.

| Field | Kind | Use today | In the trees |
|---|---|---|---|
| `updated_time`, `updated_seq`, `updated_actor` | The write that produced the entity | Shown in lists and pages. `updated_seq` is the token a write names as `expected_seq` | See [The write facts of an entity](#the-write-facts-of-an-entity) |
| `created_time` | The first write | Shown | For a versioned entity, the write facts of version 1. For the others it is read from history, or kept as a second write fact. Not decided |
| `version` | A count | Counts the writes of a deployment | `metadata.authorship.version` of every entity (see [The write facts of an entity](#the-write-facts-of-an-entity)) |
| `spec_version` | A count | Counted the spec changes of a deployment. The preparer status named it | Removed (see [The spec version](#the-spec-version)) |
| `value_version` | A count | Counts the value changes of a secret, plain value or asset apart from renames | A count over every version, which a holder of the retained versions cannot compute. Candidates: the hash of the value, or a field of the entity. An asset already holds its `sha256` |
| `deleted` | A flag | Marks a retained version of a deleted deployment | Open. See [A deleted deployment with pinned versions](#a-deleted-deployment-with-pinned-versions) |

The counts and the flag are not carried.

Stated by the user on 2026-11-30: `EntityMeta` is retired, and the
implementation is aligned with the data model. The write metadata of an
entity takes its place.

### The spec version

`spec_version` advanced when the spec of a deployment changed, and `version`
advances on every write. The user suspected on 2026-11-30 that it was
redundant now that a space move is a clone. The code was read on that day.

- The scheduler replaces an instance whenever the version it pins differs
  from the current one. Every version is a new instance and a new container,
  whatever changed. `spec_version` avoided no restart.
- `version` moved without `spec_version` on a stop, a start and a forced
  restart. Each of the three intends a change of container. Placement nodes
  are fixed and a space no longer changes, so no other case exists.
- An instance pins one version for its life, so the spec version of an
  instance never changed. A status belongs to one instance.

| Use | Without it |
|---|---|
| A label on the preparer and runner status | None. The status belongs to an instance, and the instance names its version |
| "Is prepare done for this config" in the worker | The status of the instance is present |
| Reuse of an issued certificate across a stop, a start and a restart | Nothing. A certificate is issued for each version. This was the one saving, and it is given up |
| The wording of history and the run report | A comparison of the spec of a version with the one before |
| The request for prepare output | The version |

Decided by the user on 2026-11-30: `spec_version` is removed, in the release
that makes a space fixed. It was built on the same day. Chosen while
building and not confirmed by the user: a certificate is issued for each
version, so a restart issues a new one. A key over what the
certificate is issued from was built first and set aside: a mount that was
removed and restored was handed the old certificate or a new one, depending
on whether the node had dropped the old one yet.
[deployments.md](../product/deployments.md) describes the one version. An adoption of a running container by a new
version, when the inputs of the container are the same, was raised by the
user as the way to save a restart and judged not worth its complexity. No
case would use it today.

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

- Two parties state different things. The author states the fields, the
  version and its own time. The leader states the numbers and its own time.
  The author cannot sign what the leader assigns, so the author's signature
  covers the entity without the leader's facts in either form.
- A signature cannot be inside what it signs. The author's signature is a
  write fact too, and it travels with the entity to a node that checks it.
- The wrapper holds the entity as it is, with the write facts beside it and
  not among its fields. Until 2026-11-30 the rule was that the logged payload
  is never encoded again and the wrapper holds those bytes whole. The
  author's signature is now checked against the canonical encoding of the
  entity under the prune rules of the protocol, so the bytes need not be kept
  whole (see
  [What the author signs](event-log-storage.md#what-the-author-signs)).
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
Every entity of the core tree and the session tree has a wrapper type, such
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
| `author` | The write event | An event has one author. A reaction of the primary, such as the scheduler, is an event of its own, authored by the primary (see [Streams and writes](event-log-storage.md#streams-and-writes)) |
| `version` | The mutation | Counts the writes of the entity. Version 1 is the create. The author states it and signs it with the entity. The leader accepts version n only when the current version is n - 1. Agreed 2026-11-30 |
| The author's signature | The mutation | When signed mutations exist. It covers `version`, `authorship.time` and the canonical encoding of the entity, with the id left out at version 1 |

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

### What the leader's signature covers

The leader signs once for a block, over the chain head of each stream and the
roots. It does not sign an entity. The discussion of 2026-11-28 agreed that
the author's signature is over the entity without the leader's facts. Since
2026-11-30 it also covers the version and the author's time, which the
author states. The rest of this section is proposed.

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
- The author's signature is checked against the signed input, which a holder
  builds from the entity: the canonical encoding under the prune rules, with
  the version and the author's time.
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
| Authorship: the author, the version, the author's time and the author's signature | The author | With the payload wherever a reader checks it | Nodes and users, once mutations are signed |
| Acceptance: `block_seq`, `write_seq` and `time` | The leader | In the leaf of a state tree only | Users |

- The node projection tree was built with payloads and no write facts. Raised
  by the user on 2026-11-30: a node needs the write metadata of an entity to
  check the author's signature, so the assignment leaf carries it as a
  sibling field of the entity (see
  [Write metadata in the assignment](#write-metadata-in-the-assignment)).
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

### Write metadata in the assignment

Raised by the user on 2026-11-30. Not built. The leaf embeds two entities
from two writes, so a field for each is proposed here.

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
| `instance_metadata` | An instance is written by the primary, author 0. There is no user signature to check, and the leader's signature over the projection root covers it. It is carried for one form of every embedded entity and for the lag of a write | Proposed |
| Change of the leaf | The metadata of a write changes only when the entity does, and the metadata of a pinned version never changes. The leaf changes no more often than before | |
| The version | The path of the leaf ends at the instance id, so the version of the config is in the leaf, as `authorship.version` | |
| The config in the leaf | A typed value. The node builds the signed input from it with the canonical encoding and the prune rules | Agreed 2026-11-30, as part of [What the author signs](event-log-storage.md#what-the-author-signs) |
| `acceptance` in the leaf | The leaf then holds the block and write numbers of the two writes. The tree holds no stamp of its own, and these numbers do not change while the leaf stands. Authorship alone would be enough for the check | Open |
| The built leaf | It holds a `DeploymentRecord`: the deployment and `EntityMeta`. `WriteMetadata` takes the place of `EntityMeta` there | Follows from the retirement of `EntityMeta` |

The wrappers of the state tree, `config: DeploymentWrapper`, are the other
form. The content is the same. The user asked for sibling fields.

## Retained versions and history

The rule in force stays: a deployment version is retained while it is the
current one or a retained instance pins it. It is a derived rule of the fold
(see
[Retention](write-log-state-hash-and-protocol-version.md#retention)).

A deployment is an element of `deployments` in its space.

| Part | Holds | Changes |
|---|---|---|
| `id` | The id of the deployment | Never |
| `live_versions` | The numbers of the versions the rule keeps | A number is added when a version is written and removed when nothing pins it |
| `versions` | A leaf for each version: the deployment in its wrapper | A leaf is added. Nothing is changed or removed |

The user gave this shape on 2026-11-30. It replaces the two leaves `live` and
`history` of 2026-11-29, which each held whole versions.

- A new version is one new leaf and a change to the small `live_versions`
  leaf. It can be sent as a delta.
- A version is held once. It was in both leaves before.
- The versions of one deployment are in one place.
- The element stays when the deployment is deleted, with its versions.
  `live_versions` then names the versions that instances still pin.
- Secrets, plain values and assets have the same shape without `live_versions`.
  Every version of a live value is retained, and a delete removes the
  versions with the identity.

`live_versions` adds no fact. It can be derived from the newest version and
the versions the retained instances pin. It is there so that a reader of one
deployment knows which versions to take.

Instances have no history in the tree. A finalised instance that retention
removes is in the log alone.

## Old versions

The agreed direction for leaf bodies is a handle into a pool, hot in memory
and cold on disk, with no change to the logical model (see
[Bodies behind handles](node-projection-tree.md#bodies-behind-handles)). A
version of a deployment that is not live is the main case for it.

The form of 2026-11-29 made history one leaf behind a handle, which needed a
special case in the definition. With a leaf for each version there is none.
What follows is proposed and not confirmed.

- A user takes the versions that `live_versions` names. The other versions
  are in the tree and are not sent.
- A read of an old version is a request for one deployment. It is one answer
  and not a subscription.
- The leader holds the body of a version that is not live cold. The live
  versions stay in memory, since the node projection tree reads them.
- This makes what a user takes depend on the content of a leaf,
  `live_versions`. How that is expressed belongs with the open question of
  how paths and scopes are resolved.

### The store

| Point | Statement | Standing |
|---|---|---|
| Columns | The versions of one deployment differ little, so a columnar store with compression fits them | Direction from the user |
| A column of version hashes | A hash over the versions of a deployment and the proof of one version are computed from the hashes alone, with no body read | Proposed |
| One copy | A version is a logged payload. The store is the compacted file of the core stream with an index by entity, or it replaces the `deployment_versions` table. It is not a third copy | Proposed |
| Status history | The history of a status is the log of the node-reported stream, which is pruned as a prefix. It is not under a root. It is the larger and more uniform data, and the same store serves it | Proposed |

## Scope

### By permission

The scope of a user is the list of paths its grants allow. It is derived from
the grants that select the user, templates and the node access policies. A commit that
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

The element of a deployment stays after the delete, with its versions.
`live_versions` then names no current version. A reader of `live_versions`
alone still cannot tell that, so the point stays open.

| Candidate | Statement |
|---|---|
| A delete is a version | The last version of a deployment states that it is deleted. This fits the proposal that a delete is the next version (see [The write facts of an entity](#the-write-facts-of-an-entity)) |
| A marker in the tree | A leaf beside `live_versions`. The tree is no longer a translation |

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
| A part held cold by the leader | None | The versions of a deployment that are not live |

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

- How is the path of a write resolved in a state tree, and does the
  definition ever state how an element of a list is identified?
- Is a delete the next version of an entity, with no content?
- Are the time and the author of a write shown in lists, and from where?
- What replaces `value_version`: a hash, or a field? `spec_version` is
  removed.
- Does the assignment leaf carry `acceptance`, or `authorship` alone?
- An agent session acts for its user with fewer rights (`Delegated`). Is its
  scope computed apart from the user's?
- Are the values the leader signs kept as a list, or named as one hash that
  identifies the state of a tenant at a block?
- Does a browser check hashes, or only agents and scripts?
- Does a snapshot after a scope change send the whole scope, as for a node,
  or only the paths gained?
- Is the status history given a root at a checkpoint when the node-reported
  stream is pruned?
- Do the old versions of a deployment have a counterpart for secrets, plain values
  and assets that were deleted? Today a delete removes their versions from the
  state.
- The order of this work against the readers of a worker's stored tree and
  the scheduler work in the mutation.
