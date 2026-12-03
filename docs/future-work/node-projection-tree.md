# Node projection tree

This note records a design for the state that a worker node receives from the
primary: one tree for a cluster, updated by each write, of which a node
receives a pruned copy. It also holds the plan for introducing the tree into
the current code, and a record of what was built from that plan.

The tree replaces the per-node render in `backend/app/primary/nodepublisher`.
The projection is described in
[../engineering/networking.md](../engineering/networking.md) and
[../engineering/engine.md](../engineering/engine.md). The write that edits the
tree, and the signature that covers its root, are in
[event-log-storage.md](event-log-storage.md). Replication is in
[primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md).

## Status

The note records a discussion held on 2026-11-27 and a second one on
2026-11-28. The tree was built twice in the working tree, once after each
discussion, without a signature. The second build replaced the sequence
numbers in the tree with a dirty set for each commit and made the tree the
whole payload. [Implementation](#implementation) records what is built and
which choices were made while writing the code.

| Topic | Section | Standing |
|---|---|---|
| Two roots: a live-state root and a projection root | [Two roots](#two-roots) | Agreed |
| The projection tree stays a tree of its own. One tree of entities for nodes and users was explored and set aside | [One tree for nodes and users](#one-tree-for-nodes-and-users) | Agreed 2026-11-29 |
| The stamp of a frame becomes the block number of the tenant, and a frame is sent for a block | [Numbers](event-log-storage.md#numbers) | Agreed 2026-11-29; not built |
| The live-state root is needed only for pruning, and pruning is deferred | [Two roots](#two-roots) | Agreed |
| One tree for a cluster, keyed by what a fact is about and never by the node that receives it | [Shape](#shape) | Agreed; details may be refined |
| A branch for what one node alone takes, with the node's own entry and its ingress publish set | [Shape](#shape) | Agreed |
| Keyed arrays, and a path as a list of integers | [Paths](#paths) | Agreed |
| A hash covers content alone. The tree holds no sequence number | [Hashes](#hashes) | Agreed 2026-11-28; built |
| A binary trie over the key bytes for the hashes | [Hashes](#hashes) | Proposed; built |
| The scope of a node lists every path it takes, and is a typed leaf in the node's own branch | [Scope](#scope) | Agreed 2026-11-28; built |
| Peer groups: one for each space, and one for each deployment whose ingress another node publishes | [Peer groups](#peer-groups) | Agreed 2026-11-28; built. The membership of the second kind was proposed in the discussion and not examined further |
| A dirty set of `(path, dirty or removed)` for each commit. The delta of a node is the dirty set within its scope | [Deltas](#deltas) | Agreed 2026-11-28; built |
| A session is a snapshot and then every delta with no gap. Any error ends the session | [Deltas](#deltas) | Agreed 2026-11-28; built |
| Every frame carries every level between the root and the scope | [Pruned tree](#pruned-tree) | Agreed 2026-11-28; built |
| `node_changed_seq` and `node_route_changed` are the two names. No `version`, `map_version` or `derived_from_seq` | [Two numbers](#two-numbers) | Agreed 2026-11-28; built |
| The projection of a node in two parts, the own part and the shared part | [Own and shared parts](#own-and-shared-parts) | Agreed 2026-11-28 |
| The barrier depends on routes and on nothing else | [Two numbers](#two-numbers) | Agreed 2026-11-28; built |
| A node takes its instances, its live deployments and its map from the tree | [Implementation](#implementation) | Agreed 2026-11-28; built |
| The tree is the only form on the wire. The sections for a node on an earlier release are removed, with a new cluster protocol version | [The one wire form](#the-one-wire-form) | Agreed 2026-11-28; built |
| A worker stores its pruned tree. Nothing reads it yet | [The stored tree of a worker](#the-stored-tree-of-a-worker) | Agreed 2026-11-28; built. The stored form was chosen while building |
| A node's kernel topology, policy and `NetState` read the tree, and the assembled map goes | [The stored tree of a worker](#the-stored-tree-of-a-worker) | Built 2026-12-01 |
| The ACME attempts of a node are in the `acme` branch of the tree. `NodeProjection.acme` is removed, with cluster protocol 18 | [The acme branch](#the-acme-branch) | Built 2026-12-01 |
| A frame states the block it holds the changes of, as `block_seq`. The deployment record of an assignment carries `WriteMetadata`, with cluster protocol 19 | [Block numbers and the deployment record](#block-numbers-and-the-deployment-record) | The block number was agreed on 2026-12-02; built. The field of the record, the protocol number and the conversion of a worker's database were chosen while building |
| A stopped instance that keeps its route and replaces the `live` leaf | [Open questions](#open-questions) | Deferred |
| Pruning a node from a peer group that another group covers | [Peer groups](#peer-groups) | Deferred; a separate thread |
| A peer keeps one leaf in each group. Content that repeats is sent once, below the tree | [Repeated peer entries](#repeated-peer-entries) | Agreed 2026-11-28; not built. The form of the table is proposed |
| Numbering the hashes a session has sent, to send each once | [Pruned tree](#pruned-tree) | An idea; not a decision |
| Distributor nodes | [Distributors](#distributors) | Later; discussed |
| A worker does not verify its pruned tree in the base case. Verification is performed by a node that holds the full state | [Verification](#verification) | Stated by the user 2026-12-02. The hashes and the frames that carry them are built and unchanged |
| The tree is a mechanism that distributes a partial view to a worker. It has no hashes, it is not in the seal, and a verifier builds it from core state and caches it as a local concern | [The projection tree as a local concern](#the-projection-tree-as-a-local-concern) | Stated by the user 2026-12-02 and written in the data model files. Not built: the code hashes the tree and sends the hashes |
| The status watermark leaves the frame. The primary sends it at the start of a worker's write connection | [The projection tree as a local concern](#the-projection-tree-as-a-local-concern) | Stated by the user 2026-12-02. Not built |
| A distributor holds the full tree, consumes the raw writes and verifies for its workers | [Distributors](#distributors) | Stated by the user 2026-12-02. It replaces a distributor that holds a less pruned tree. Not built, and not planned for the medium term |
| A body in the tree may be a handle to content held in a pool, in memory or on disk. The logical model and the hashes do not change | [Bodies behind handles](#bodies-behind-handles) | Agreed 2026-11-28; not built |
| A mutation applies the scheduler rules that can follow from it. A wake for each pending drain decision replaces the sweep | [Scheduler work in the mutation](#scheduler-work-in-the-mutation) | Direction agreed 2026-11-28; not built. The mechanism is proposed |
| The tree is held by the `state` package | [Implementation](#implementation) | Agreed; built |
| No check in the engine for an operation that reports a rejection after a touch; tests cover it | [Commit](#commit) | Agreed; built |
| One generic node type for every level in the code and on the wire, with existing messages as leaves. The typed shape stays the logical shape | [Tree](#tree) | Agreed for this iteration |
| The choices listed under [Chosen while building](#chosen-while-building) | [Implementation](#implementation) | Built; not confirmed |

The sizes and timings in this note are estimates. Nothing was measured. The
statements about the old render were read from the code on 2026-11-27. The
statements about Kubernetes are from the sources at the end, except where
marked.

## Problem

The primary renders a projection for each node today.

- A global pass rebuilds every peer, route, DNS service and rule on each
  commit that touches an input (`render.go`, `prepareRender`).
- Each node that may be affected gets its own selection, assembly and
  encoding, and the result is compared with the bytes it had before.
- A node whose map changed is sent the whole map.
- The primary holds the encoded map of every node in memory.

One change to an instance in a space costs the number of nodes in scope times
the size of a map. A worker cannot check what it receives, and a node other
than the primary cannot distribute it.

## Two roots

Two values are distinct.

| Root | Covers | Needed by |
|---|---|---|
| Live-state root | The state of the data model, derived from the log by the rules of the fold | A stream whose history is pruned, and a start from a snapshot |
| Projection root | A transformation of that state into the form a worker uses | A worker, and a node that distributes projections |

- Every node that holds the full history can replay it. A signature on the
  chain heads is enough for such a node, and it needs no state root.
- The live-state root is needed once a stream is pruned. Pruning of the
  node-reported stream is deferred, so the live-state root is
  deferred with it.
- The projection root is the leader's statement of what it tells workers. It
  is separate from the rules of the fold. Since 2026-12-02 the projection
  tree has no root in the seal (see
  [The projection tree as a local concern](#the-projection-tree-as-a-local-concern)).
- The earlier design had one tree whose leaves were base entities (see
  [State tree keyed by source](write-log-state-hash-and-protocol-version.md#state-tree-keyed-by-source)).
  It did not fit the model: a `Deployment` holds the workload spec beside the
  name and ingress that a peer needs, a `Node` holds the operator fields
  beside the address and key, and an instance was needed under two
  keys.

### One tree for nodes and users

The state trees proposed for users repeat bodies that the projection tree
holds: a deployment is under its space in one and under the node that runs it
in the other. One tree for both was explored on 2026-11-29 and set aside. The
projection tree is kept.

| Projection tree | From a tree of entities |
|---|---|
| An assigned instance and its config | The leaves a user reads, if an instance is reached by node as well as by space |
| Placements, serving nodes, DNS ordinals | Derived by the node from the instances of the spaces it reaches |
| The DNS name | `Deployment` split into a network part and the workload spec |
| A peer's address and key | `Node` split into an endpoint and the operator part |
| Rules by source and by destination | The `NetworkPolicy` entities |
| Peer groups, the scope | Membership. It stays derived |

- The repetition is in bodies. What is derived in the projection tree, and
  cannot come from entities, is membership: who takes what.
- The combined form is one tree of entities and a small derived tree of sets
  and scopes that holds paths and no bodies.
- It would hold one tree in the leader's memory and run one fold, and a node
  would derive its routes from entities it can check.
- It needs entities split by reader, the derivation rules on every worker
  under a protocol version, scopes that change by a path and not by a
  snapshot, and named sets shared by the scopes of a group.
- It replaces what was built on 2026-11-27 and 2026-11-28. No size was
  estimated for the sets and scopes at 100,000 nodes.

Bodies are shared between the trees through the pool (see
[Bodies behind handles](#bodies-behind-handles)), which removes the repetition
in memory without the combined form.

A proposal of 2026-11-28 gives the live-state root a form: a state tree of
entities for each stream, which a user receives pruned to what it may see (see
[entity-state-trees.md](entity-state-trees.md)).

A projection root proves that a view is complete, current, and the same for
every node. It does not prove that the transformation is correct. A replica
that runs the same transformation can check it.

## Shape

The items are the ones the old render (`prepareRender`) produced. No item
depends on the node that views it. A node's projection is a selection of them.

The full definition is
`datamodel/state_trees/node_projection_tree.dm`. Since
2026-11-30 it is written with the `leaf` keyword of the data model language:
it states the nesting and where a leaf is. The hash of each level is not
written (see
[How a tree is written](entity-state-trees.md#how-a-tree-is-written)). The id
of an element of a list is its first field, with no `[key]` mark. The code
holds the id beside the element as its key, and the bytes of a leaf do not
repeat it. The tags are those of the built paths. The listing below is the same shape
in short form.

```text
type NodeProjectionTree mat {
    cluster@2:        { ula_prefix }
    node_exclusive@3: []{ node_id
        assigned@4:   []{ instance_id, instance: core.Instance, config: core.Deployment }
        live@5:       []{ deployment_id, volume_id }
        scope@6:      { paths }
        self@7:       { peer_node, ingress_publish }
    }
    peers@4: {
        by_space@4:   []{ space_id, nodes: []{ node_id, peer_node } }
        by_ingress@5: []{ deployment_id, nodes: []{ node_id, peer_node } }
    }
    routes@5: []{ space_id, deployments: []{ deployment_id
        placements@4: []{ instance_id, hosting_node_id, ordinal }
        serving@5:    []{ ordinal, nodes: []{ node_id } }
    } }
    dns@6:   []{ space_id, services: []{ deployment_id, name, ordinals } }
    rules@7: {
        by_source@1:  []{ space_id, targets: []{ deployment_id, rules: []{ policy_id, source, destination, ports } } }
        by_dest@2:    the same
    }
}
```

| Branch | Item in a network map or a projection | Derived from |
|---|---|---|
| `cluster` | `ClusterNetMap.ula_prefix` | The cluster prefix |
| `node_exclusive.assigned` | `NodeInstance`, without `status_watermark` | An instance and the deployment version it pins |
| `node_exclusive.live` | `NodeDeployments.live` | The deployments placed on the node and not deleted, each with the id of the volume it holds |
| `node_exclusive.scope` | None. It says what the node takes | The rules in [Who takes a path](#who-takes-a-path) |
| `node_exclusive.self` | The node's own `ClusterNetMapNode`, with `ingress_publish` | The node and the ingress plan |
| `peers` | `ClusterNetMapNode`, without `ingress_publish` | A node |
| `routes` | One or two `ClusterNetMapRoute` for an instance | An instance and the networking mode of its deployment |
| `dns` | `ClusterNetMapService` | A deployment and the states of its instances |
| `rules` | `NetPolicyRule` | A network policy |
| `acme` | `AcmeIssuanceAttempt`, under the key of its hostname | An ACME attempt. Added on 2026-12-01 |

- Every array is ordered by its key.
- `node_exclusive` groups what one node alone takes, so that node needs one
  path into it.
- A node reads `ingress_publish` only from its own entry. It is therefore in
  `self` and not in a peer leaf.
- A peer appears once in each group it belongs to, with the same content. See
  [Peer groups](#peer-groups).
- A rule appears under its source and under its destination with the same
  content.
- An identifier that is a key is not repeated in the element.
- `assigned` carries the pinned deployment version in full, with its author's
  signature. A node can still check who authored what it runs.
- A DNS name or a route derived from a signed entity does not carry the
  author's signature.

One thing stays outside the tree.

- `status_watermark` changes with each status report. A snapshot carries the
  newest status time of each instance beside the tree.

ACME state was outside the tree until 2026-12-01, because the ACME manager
wrote it and no commit did. Each try is now an entity the primary writes in a
commit, and it is in the tree. See [The acme branch](#the-acme-branch).

## Paths

A path is a list of integers. It holds the field tag of each named branch and
the key of each array element.

```text
[3, 12, 4, 88]       node_exclusive, node 12, assigned, instance 88
[4, 4, 3, 12]        peers, by_space, space 3, node 12
[5, 3]               routes, space 3
[5, 3, 32, 4, 90]    routes, space 3, deployment 32, placements, instance 90
[7, 2, 3]            rules, by_dest, space 3
```

- A path uses the key and never the index in the array. An index shifts when
  an element is inserted.
- The key bytes are the path with each integer as a fixed-width big-endian
  value. Byte order is then numeric order, and a path prefix is a subtree.

## Hashes

- The hash of a leaf covers its encoded bytes.
- The hashes of the elements of an array are combined through a binary trie
  over their key bytes, and not by hashing the array from end to end. Proving
  one element among n then needs about log2(n) hashes: about 17 for 100,000.
- The levels of the trie come from the bits of the keys. They have no meaning
  in the data model.
- The root depends on the content alone. It does not depend on the order of
  the writes that produced it or on when they were made. A tree rebuilt at
  start, or on a standby, has the same root. A balanced tree whose shape
  depends on insertion order does not have this property.
- A step of one bit gives the fewest hashes in a proof. A step of four bits
  gives a quarter of the levels and up to fifteen sibling hashes at each.

The first build put a `changed_seq` on every level and in every hash. It was
removed on 2026-11-28. See [Set aside](#set-aside).

## Scope

The scope of a node is the list of every path it takes. It is sorted, and no
path in it is under another.

For node 12, which hosts in space 3, where space 5 has a rule into space 3 and
space 1 is the global space:

```text
[2]                               cluster
[3, 12]                           the node's own branch
[4, 4, 1]  [4, 4, 3]  [4, 4, 5]   peers of the spaces whose routes it takes
[5, 1]  [5, 3]  [5, 5]            routes: global, own space, the space that reaches in
[6, 1]  [6, 3]                    dns: global and own space
[7, 1, 1]  [7, 1, 3]  [7, 1, 5]   rules by_source for those spaces
[7, 2, 1]  [7, 2, 3]  [7, 2, 5]   rules by_dest for the same
```

- Nothing is implied. `cluster`, the node's own branch and its peers are in
  the list.
- The list is the `scope` leaf of the node's own branch, so it is covered by
  the root. A node reads its scope from the tree it received and checks that
  it received every path of the list in full.
- A path that a node takes and that has no entries is an empty branch.

### Who takes a path

`hosts(S)` is the nodes with a running placement in space S. `linked(S)` is
the spaces joined to S by a rule in either direction. A workload node hosts
something outside the system space.

| Path | Taken by |
|---|---|
| `node_exclusive`, node n | Node n |
| `cluster` | Every node |
| `routes`, space S | hosts(S), the hosts of linked(S), and the hosts of the global space. Every workload node, if S is the global space |
| `peers.by_space`, space S | Every node that takes `routes`, space S |
| `dns`, space S | hosts(S), and the hosts of spaces with a rule to S. Every workload node, if S is the global space |
| `rules`, space S, both indexes | hosts(S) and the hosts of linked(S). Every workload node, if S is the global space |
| `peers.by_ingress`, deployment d | The nodes that host d and the nodes that publish its ingress |

Three cases narrow or widen the rule. They come from the old `scope.go`.

- A node that publishes ingress for a deployment takes the routes and the DNS
  entry of that deployment only.
- The system space is taken by instance: a node's own system instances, and
  the netproxy instances on the nodes that publish a deployment it hosts.
- A node that hosts in the global space takes the routes of every space.

A node that hosts in a space linked to S receives every rule that mentions S,
including a rule between S and a third space. That is the current behaviour.

A network policy between two deployments still scopes by space. A policy
changes which spaces a node takes and never who is in a group.

### Peer groups

Agreed on 2026-11-28. A node needs the address and the key of every node that
hosts a route it takes. The first build left peers out of the scope and sent
every peer again whenever a route changed. A peer is now a member of groups,
and a scope names a group with one path.

| Group | Members | Taken by |
|---|---|---|
| `peers.by_space[S]` | The nodes that host at least one placement in S | Every node that takes `routes[S]` |
| `peers.by_ingress[d]` | The nodes that host deployment d and the nodes that publish its ingress. The group exists while d has a publisher | Its members |

- Every host of a route under `routes[S]` is a member of `by_space[S]`. A node
  that takes the routes of a space and its group has every peer those routes
  name.
- The second kind covers the two narrow cases: a publisher takes the routes of
  one deployment in a space it does not host in, and a host takes the netproxy
  placement of each publisher.
- The system space has no group. A node takes its own system placements, for
  which it is the host, and the netproxy placements that `by_ingress` covers.
- A node that hosts in several spaces has one leaf in each group. A change to
  its address or key writes each of them.
- Membership changes when a node gains its first placement in a space or loses
  its last. That is a put or a delete of one leaf, and the scopes of the
  takers do not change.

The groups follow the reachability graph. One group for each space and one for
each published deployment is the starting scheme. A later scheme could remove
a node from a group when another group that the same takers hold already
covers it, by a fixed order of priority. That is a separate thread.

A group for each network policy was discussed. It is needed only if a policy
narrows a scope below a space, which it does not today.

### Repeated peer entries

A node that hosts in several spaces has the same leaf in each group. A node
that takes two of those groups receives the leaf twice. A peer leaf is about
80 bytes, so the repeat costs about 80 bytes for each peer and each further
group the two nodes share. It occurs in a snapshot, and in the update for a
change of a node's address or key.

Agreed on 2026-11-28: the tree keeps its shape, and the repeat is removed
below it.

- The logical model does not change. A group holds the entry of each member in
  full. A group stays one path of a scope, so the spine has one marker for it.
- The rules for the scope, the dirty set and the delta of a node do not
  change.
- On the wire, content that repeats is sent once and referred to elsewhere.
- The check needs no addition. The hash of a leaf covers its bytes. The
  receiver hashes the bytes it put in place of a reference, and a wrong one
  does not combine to the root.
- In the primary's memory the copies may share one value. The saving is small.
- A change of a node's address or key still writes one leaf for each group the
  node is in. The write is rare.

Proposed form, not confirmed: a table of leaf contents inside a frame, with an
index in place of each repeat. Every repeat is within one frame: a snapshot
carries a peer once for each shared group, and a change of a key writes every
copy in one commit. The table therefore needs no state in the session. It is
the same mechanism as numbering the hashes a session has sent (see
[Pruned tree](#pruned-tree)), applied to leaf content, and the two can be
built together.

With repeats sent once, removing a node from a group that another group covers
saves a key and an index for each repeat.

Three forms that change the tree were considered and set aside on 2026-11-28.

| Option | Reason |
|---|---|
| One list of peer entries, `peers.nodes`, with the groups holding member ids. A node takes the entry of every member of its groups | A member added to a group is a path that is new to the takers and unchanged in the tree, so the delta of a node needs a rule that follows the reference, and the worker needs the same rule to know what to hold. Each peer is then held as a separate child of `peers.nodes`, and the spine lists every one in each update: about 8 KB for 1,000 peers, and more when the node holds part of a large list |
| One list of peer entries that every workload node takes whole, with no groups | Every node holds the address and key of every node, and a change of a key reaches every node |
| A list of peer ids in each node's own branch | A node that gains its first placement in a space of 1,000 hosts is one leaf today. It would be an edit of 1,000 node branches. The tree is keyed by what a fact is about and not by the node that receives it |

### Scope as state

The leader holds two structures in memory. Each is the inverse of the other.

```text
scope:  node  -> set of paths
takers: path  -> set of nodes
```

- A write that changes the content of a leaf looks up the ancestors of its key
  in `takers`. No rule is evaluated.
- A write that changes an input to the rules edits the scopes. The inputs are
  a node's first or last placement in a space, a rule added or removed between
  two spaces, and a change to the publish set.
- An edit is made by recomputing the scope of each node the change can affect
  and applying the difference to both structures. Removal is the reason: a
  node that loses its last placement in a space keeps a path that another of
  its spaces still justifies, and an incremental rule would need reference
  counts.
- The scopes are a function of the live state. They are rebuilt at start.

## Deltas

Agreed on 2026-11-28.

A commit edits the tree. While it does, the fold records each path it puts,
deletes, holds or releases. After the commit the record is resolved into the
dirty set of the commit: a list of `(path, dirty)` and `(path, removed)`.

- An entry describes the path at the end of the commit against the path
  before it. A path that was written and written back to the same bytes is not
  an entry. A delete and a put of the same bytes in one commit is not an
  entry.
- `dirty` on a leaf means the leaf has new bytes. `dirty` on a branch means
  the branch is new, and stands for everything under it.
- `removed` names the highest path that ceased to exist. A deployment that
  loses its last route gives one entry for the deployment and none for the
  leaves under it.
- An entry is never above a path that a node takes. A taken path is held, so
  it exists while a node takes it.

The delta of a node is the dirty set within its scope: the entries whose path
is under a path of the node's scope.

| Delta of a node | Sent |
|---|---|
| Empty | Nothing |
| Entries, and the node's `scope` leaf is not among them | An update with those entries |
| The node's `scope` leaf is dirty | A snapshot: the walk of the scope |

- A scope change is the one case where a node needs a path that the commit did
  not change. The path is new to the node and old in the tree. The walk of the
  scope covers it.
- A removal is not a scope change. A scope names `routes[3]`, and a deployment
  under it can go while the scope stays as it is.
- A session starts with a snapshot at the latest commit. It then receives
  every commit whose delta for the node is not empty, in order, with no gap.
- Any error ends the session: a full queue, a frame the node refuses, a lost
  connection. The node connects again and starts from a snapshot. Nothing is
  repaired inside a session.

The scope of a node takes the place that `changed_seq` had. It says which
commits concern the node. A node still receives the sequence of each frame
beside the tree, and stores it with what it derives.

### Two numbers

| Name | Meaning | Held by |
|---|---|---|
| `node_changed_seq` | The sequence of the last commit whose delta for the node was not empty | The node, as the sequence of the last frame it applied. The stamp of its stored map is the sequence of the frame the map was assembled from |
| `node_route_changed(delta)` | Whether the delta of a node in one commit has an entry under `routes`, or is a snapshot | A function. The engine keeps the sequence of the last commit for which it was true, for each node (the publisher did until 2026-12-02) |

- The first number says that there is something to send. It is not kept by the
  primary: a non-empty delta is sent in the commit that produced it.
- The second is what the barrier depends on. The barrier has one caller. The
  scheduler asks whether the flip written at a sequence is in force before it
  ends the draining placement. The flip moves the serving leaf of one ordinal,
  which is under `routes`.
- A decision at sequence S is in force once the publisher has handled the
  commit at S, and every reporting node whose routes changed at or after S has
  applied a map stamped at or after that change.
- A node reports the sequence of the frame whose network it applied. It reads
  and applies its network for every frame that changes a path the network
  reads, so a frame with a route change always leads to a report at that
  sequence.
- A promotion on one node changes no leaf under `routes`. It is in force at
  once, with no special case.
- The publisher's memory of the last route change is lost on a restart. It
  starts at the current sequence for every node. A node that connects after
  the restart applies a snapshot at or after that sequence.

### Own and shared parts

Agreed on 2026-11-28.

The projection of a node has two parts.

| Part | Paths | Read by |
|---|---|---|
| Own | `assigned` and `live` of the node's `node_exclusive` element | The operator, the runners, the volume sweeper |
| Shared | Everything else in the scope, with the node's `self` leaf | The network map |

- The line is not between network state and containers. An instance row drives
  network state that is local to the node: the namespace, the host route of
  the inbound address, the host ports. The map holds what the node shares with
  other nodes.
- The split cannot be removed. A promotion on one node must reach the node,
  because the runner of the new placement claims the inbound address when its
  row becomes `RUN_SERVING`. It must not count as a route change, because the
  barrier would then wait on a write that moved no route.
- A node holds its previous tree and can work out by itself which parts
  changed. It reads its network only for a frame that changes the shared part.
  Skipping work on an unchanged part is local to the node and needs no number
  in the protocol.
- The barrier is the one use that crosses nodes. It is narrower than the
  shared part: `dns`, `rules`, `peers` and `cluster` do not count.

### Writes to the own part alone

A write that changes the own part of a node and not its shared part:

| Write | Data model | Projection of the node |
|---|---|---|
| Promotion on one node | Two `Instance` updates in one commit. `state` of the old placement goes from `RUN_SERVING` to `RUN_DRAINING`, and of the new one from `RUN_STANDBY` to `RUN_SERVING` | The `instance.state` field of two `assigned` leaves. The placement leaves, the serving leaf and the `dns` leaf keep their bytes |
| A drained placement is finalised while its successor runs | One `Instance` update, `state` from `TERMINATE` to `FINALIZED` | One `assigned` leaf is removed. Its placement leaf was removed by the earlier write to `TERMINATE`, which changed the map |
| Any write to an instance of a deployment with host networking | An `Instance` create or an update of `state` | One `assigned` leaf is put or removed. The deployment has no leaf under `routes` or `dns` |
| A deployment with no instance is created, deleted or moved to another node | A `Deployment` create, delete or update of `scheduling.placement` | The `live` leaf of the placement node, or of both nodes for a move. No other leaf changes if the spec publishes no ingress address and no network policy names the deployment |

### Set aside

| Option | Reason |
|---|---|
| `changed_seq` on every level of the tree, with the version of a node as the highest among the paths it takes | Built first, removed on 2026-11-28. The dirty set says what a commit changed, a session has no gap, and a snapshot covers a new session, so nothing reads the number. It made the root depend on history: a tree rebuilt at start had other hashes, and a standby could not reproduce the root without a stored table. It rose on a delete and a put of the same bytes |
| `map_version`, a second version over the shared part, as the stamp of a map and the value the barrier compares | The stamp is the sequence of the frame. The barrier compares against the last route change |
| A count of changes for each node | It cannot be compared with the sequence of a write, which the barrier needs. It adds only the detection of a gap, which an ordered session and the hashes cover |
| The barrier by path: the takers of the `routes` element of the deployment, looked up when the barrier is checked | Needs the sequence of the last change of each path, which the tree no longer holds. The number for each node is two map entries and one comparison |
| A stateless rule for removals, such as a node trimming a branch it finds empty | A worker cannot tell an empty branch that is held from one that is gone. The primary names the path that went |

## Pruned tree

A node receives the tree with the branches it does not take reduced to their
hashes. The type is the same.

The example is what node 12 receives. Node 12 hosts in space 3, and space 5
has a rule into space 3. The cluster has other nodes and other spaces.

```text
{
  "signed": { "tenant_id": 7, "epoch": 4, "seq": 912, "node_state_root": "9f2c…" },
  "tree": {
    "cluster": { "ula_prefix": "fd3a:91c2:7b10::/48" },
    "node_exclusive": {
      "elements": [
        { "node_id": 12,
          "assigned": [ { "instance_id": 88, "instance": { … }, "config": { … } } ],
          "live": [ { "deployment_id": 31, "volume_id": 31 } ],
          "scope": [ [2], [3, 12], [4, 4, 1], [4, 4, 3], [4, 4, 5], [5, 1], … ],
          "self": { "underlay_address": "…", "wg_public_key": "…", "ingress_publish": [] } }
      ],
      "siblings": ["…", "…"]
    },
    "peers": {
      "by_space": {
        "elements": [
          { "space_id": 3, "nodes": [ { "node_id": 12, … }, { "node_id": 14, … } ] },
          { "space_id": 5, "nodes": [ { "node_id": 15, … } ] } ],
        "siblings": ["…"]
      },
      "by_ingress": "77b0…"
    },
    "routes": {
      "elements": [
        { "space_id": 3, "deployments": [
            { "deployment_id": 31, "placements": [ { "instance_id": 88, … }, { "instance_id": 89, … } ], "serving": [ … ] },
            { "deployment_id": 32, "placements": [ { "instance_id": 90, … } ], "serving": [ … ] } ] },
        { "space_id": 5, "deployments": [
            { "deployment_id": 51, "placements": [ { "instance_id": 95, … } ], "serving": [ … ] } ] }
      ],
      "siblings": ["…"]
    },
    "dns": {
      "elements": [
        { "space_id": 3, "services": [ { "deployment_id": 31, … }, { "deployment_id": 32, … } ] }
      ],
      "siblings": ["e500…"]
    },
    "rules": {
      "by_source": {
        "elements": [ { "space_id": 3, "targets": [ … ] }, { "space_id": 5, "targets": [ … ] } ],
        "siblings": ["…"]
      },
      "by_dest": {
        "elements": [ { "space_id": 3, "targets": [
            { "deployment_id": 32, "rules": [ { "policy_id": 41, … } ] } ] },
          { "space_id": 5, "targets": [ … ] } ],
        "siblings": ["f250…"]
      }
    }
  }
}
```

- Every array is an array of elements in key order. An element carries its
  key, as in [Shape](#shape). The hash of each element is left out of the
  example.
- An array that the node takes in full is written as a plain array.
- An array that the node takes in part is written with `elements` and
  `siblings`. The elements it does not take are not listed. `siblings` holds
  the trie hashes that stand in for them.
- A string in place of a named branch is the hash of a branch the node does
  not take.
- The full tree, the part a distributor holds, and the part a worker holds are
  one structure at different levels of pruning.
- A worker hashes what is expanded, uses the given hash elsewhere, and
  compares the result with the signed root. It then reads its instances and
  its live deployments, and assembles its network map, from the items.
- An absence needs no separate proof. A branch that is expanded and lacks an
  element shows that the element does not exist.

The spine of a node is every level between the root and the paths of its
scope, with the sibling hashes of each. Every message carries the whole spine,
agreed on 2026-11-28.

| Message | Carries |
|---|---|
| Snapshot | The spine, and everything under each path of the scope |
| Update | The spine, with a marker in place of each path of the scope, and the content of each entry of the node's delta |

- A commit outside a node's scope changes sibling hashes on the node's spine.
  The node is not sent that commit. The next frame it is sent carries the
  spine as it is then, so the node never needs the hashes it missed.
- The node applies the entries to the subtrees it holds, hashes them itself,
  and combines them with the spine. The result must be the root.
- The cost is the spine in every update: a few hashes for each level of each
  path, whatever changed. A later saving is local to a session. One idea, not
  a decision: number each hash, track which numbers a session has sent, and
  send a number in place of a hash the node already holds.
- Leaf content that repeats in a frame is to be sent once, by the same kind of
  substitution. See [Repeated peer entries](#repeated-peer-entries).

The signature covers the chain head of each stream of the tenant and the
projection root (see [Model](event-log-storage.md#model)). A worker receives
the other values of the signed record as given.

### Verification

Stated by the user on 2026-12-02: a worker that checks its pruned tree against
a signed root is no longer the base case. Verification is performed by a node
that holds the full state. The direction, its reasons and what stays open are
in
[Node verification](user-signed-mutations-and-two-key-secrets.md#node-verification)
and
[Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification).

What this means for the tree:

- The tree keeps its purpose with no hashes. It records which change matters
  to which node, it gives each node its delta, and it is the state a holder
  starts from. The user stated this on 2026-12-02.
- A holder of a part needs the changes to its part and nothing else. It needs
  no hash, no `skeleton` and no `siblings`. It then learns nothing of the
  rest of the tree or of the changes to it.
- A verifier checks the core stream and the state root of core. It builds
  the projection tree itself, so it checks no hash of the projection tree.
  See [The projection tree as a local concern](#the-projection-tree-as-a-local-concern).

The statements in this note that a worker checks a signed root, and the open
questions about that check, belong to the partial direction.

### The projection tree as a local concern

Stated by the user on 2026-12-02, after
[Verification](#verification): the projection tree is a mechanism for
distributing state to a worker that sees a partial view.

| Statement | Standing |
|---|---|
| The tree needs no hashes | Stated by the user |
| The root of the tree is not in the seal | Stated by the user as probable, and agreed in the discussion |
| The tree is rebuilt on demand and cached on disk, as a local concern of a verifier node | Stated by the user |
| The tree is built from core state alone | Checked against the code on 2026-12-02 |

The code has the shape for it. `lib/projection` is shared by the primary and
a node. `Fold.Seed` builds the whole tree from state, and `Fold.Apply`
updates it from the core mutations of a commit. A verifier seeds once and
applies each core block, or rebuilds on demand.

One item of a frame comes from outside core and is not in the tree:
`status_watermarks`, which the fold takes from the instance statuses. It
moves to the write connection of a worker (see
[Streams of a worker](user-signed-mutations-and-two-key-secrets.md#streams-of-a-worker)).

What follows:

- **The seal loses the node state root.** The head of core holds the hash of
  its log and its state root. No holder checks a projection against a signed
  value: a verifier whose core state root agrees holds the same core state.
- **The transformation is not part of the protocol.** Two distributors on
  different releases may send projections that differ. Anything the cluster
  coordinates on is stamped with the block number and not with a value
  derived from the tree. The block number as the stamp of a frame is agreed
  and not built (see [Numbers](event-log-storage.md#numbers)). The open
  question on a standby that checks the root during an upgrade goes.
- **The primary is the first distributor.** A cluster with no verifier works
  the same way: the primary builds the tree and serves it.
- **The `scope` leaf is internal to the node that distributes.** No worker
  checks it.
- **A frame carries no `root`, `hash`, `skeleton` or `siblings`.** A worker
  receives the content under its paths and the changes to it. The spine goes,
  and with it the limit that every update carries the whole spine.

Two uses of hashes remain possible. Neither concerns an attacker, and
neither tells a node anything about the rest of the tree, because each covers
only what the node holds. Neither is adopted.

| Use | Description |
|---|---|
| Resynchronisation at a reconnect | A worker sends the hash of each subtree it stores, and its source sends what differs. It matters when every node reconnects after a change of leader |
| A guard against a fault | A frame carries the hash of each subtree of the node that changed, and the worker compares after it applies the frame. The check of the root does this today |

What is built differs: the tree is hashed, a frame carries the spine and the
hashes, a worker checks the root, and the watermark is in a snapshot frame.

The data model files state the target since 2026-12-02.

| File | Change |
|---|---|
| `datamodel/wire/node_projection.dm` | A frame holds `block_seq`, `snapshot` and `entries`, each a path with its content or a removal. A node of the tree is a leaf or a branch. The fields `root`, `tree`, `hash`, `skeleton` and `siblings` and the kinds `Stub` and `Keep` are gone |
| `datamodel/wire/node_write_stream.dm` | New. `WriteStreamOpening` holds the status watermarks |
| `datamodel/state_trees/node_projection_tree.dm` | The `scope` leaf is gone, and the header states that the tree has no hashes |
| `datamodel/block_log_proposed/block.dm` | The head of core is a `StreamHead`, with no node state root |

The form of the frame was chosen while writing the file and is not confirmed:
a snapshot and an update are both a list of entries, and a snapshot lists each
path the node takes.

## Distributors

Stated by the user on 2026-12-02: a distributor holds the full tree. It can
consume the raw writes and verify the state in its entirety, and it then
verifies for every worker that receives updates through it alone. In the base
case a distributor is a machine of the tenant. A distributor is a verifier
node (see
[Verifier nodes](user-signed-mutations-and-two-key-secrets.md#verifier-nodes)).
Distributors are not planned for the medium term.

- The distributor builds the tree from the writes of the core stream. It
  prunes its own tree for each worker and sends the changes.
- A worker reads from its distributor and writes to the primary (see
  [Streams of a worker](user-signed-mutations-and-two-key-secrets.md#streams-of-a-worker)).
- A worker trusts its distributor. It checks no signature of the leader.
- The points below on finding recipients, on encoding a shared subtree once
  and on collecting applied sequences carry over.

The design below is from 2026-11-27 and is kept as a record. In it a
distributor holds a less pruned tree, cannot alter an update, and a worker
checks the signature of the leader. It belongs to the partial direction.

A distributor is a node that holds a less pruned tree and prunes it further
for each worker it serves.

- The leader sends a distributor the changed subtrees and the signature. It
  prunes for the distributor as for one consumer whose scope is the union of
  the scopes of its nodes.
- A distributor reads the scope of each of its nodes from the node's own
  branch.
- A distributor finds the recipients of an update by looking up which of its
  nodes take each changed path.
- A shared subtree is encoded once and reused for every node that takes it.
  The node's own branch and its path differ for each node.
- A distributor collects the sequences its nodes report as applied and tells
  the leader when all of them have applied a sequence.
- A worker checks the leader's signature. A distributor can delay or withhold
  an update and cannot alter one.

The leader keeps every write to the tree and signs once. A distributor takes
the pruning, the encoding, the connections and the acknowledgements.

## Scale

A write changes few shared leaves. The writes that scale with the number of
nodes are scope edits.

| Case | Nodes that receive an update | Writes to the tree |
|---|---|---|
| An instance changes in the global space, or in a space that many spaces are linked to | Most of the cluster | A few leaves |
| An instance changes in one large space | Every node that hosts in it | A few leaves |
| A rule is added or removed between two large spaces | The hosts of both, each as a snapshot | One scope leaf for each of those nodes |
| A node's key or address changes | Every node that takes a group it is in | One leaf for each group it is in |

| | Current code | The tree, leader only | With distributors |
|---|---|---|---|
| Work on the leader for a write | Nodes in scope times the size of a map | A few leaves, about 20 hashes each | The same |
| Sent for a write | The whole map to each changed node | The changed leaves and the spine, a few KB, to each changed node | The leader sends to distributors |
| Memory | The encoded map of every node | One tree | One tree |
| Estimate of the reach | Hundreds of nodes; strained in the low thousands | Thousands of nodes, depending on how spaces divide the cluster | The projection has no term in the number of nodes, apart from scope edits |

Kubernetes documents 5,000 nodes and 150,000 pods as its tested limits. GKE
supports 65,000 nodes and EKS 100,000, each after the storage behind etcd was
replaced. kube-proxy runs on every node and watches every EndpointSlice, so a
change to an endpoint goes to every node. Here a change goes to the nodes that
take its path. In a cluster that is one large space the two behave alike.

Parts outside the projection bind before 100,000 nodes.

- Statuses are in the tenant's one order of writes. The status reports of
  100,000 nodes pass through one serial write path.
- The scheduler's `reconcile` runs in every commit. See
  [Scheduler work in the mutation](#scheduler-work-in-the-mutation).
- A node in a wide scope programs that many routes and peers.
- Every node reconnects at once after a change of leader. Comparing hashes
  makes each resynchronisation cheap. The connections still arrive together.

### Memory at 100,000 nodes

An estimate from 2026-11-28, to an order of magnitude. The leader holds about
10 GB of live heap for the projection, and the process needs 15 to 20 GB with
the headroom of the Go collector. The size follows the number of instances and
not the number of nodes: about 2.5 to 3 KB for each instance.

The assumed cluster has 100,000 nodes, 30 instances on each, 300,000
deployments, and each node hosting in 3 spaces.

| Part | Size | Basis |
|---|---|---|
| The structure of the tree: nodes, trie nodes, hashes | 3.4 GB | Measured: 1,146 bytes for each instance |
| The content of the `assigned` leaves | 1.5 GB | Measured: one byte of heap for each byte of a leaf. A leaf of 500 bytes is assumed |
| The fold's caches beside the tree: decoded instances and deployment versions, the route indexes, the watermarks, `scope` and `takers` | 2 to 2.5 GB | Estimated from the types; not measured |

- The measurement built a tree with `lib/projection` in the shape of 10,000
  nodes and 300,000 instances and read the heap: 344 MB with `assigned` leaves
  of 16 bytes, and 646 MB with leaves of 1,024 bytes. The table multiplies by
  ten. The test was temporary and is not in the repository.
- The 49 deployments of the e2e cluster encode to 269 bytes on average and 501
  at most. An author's signature adds to that.
- A node of the tree costs about 250 bytes: its own hash, and two trie nodes
  with a hash each.

Three inputs move the figure.

- Instances for each node. Ten give about 3 GB, and a hundred about 30 GB.
- Nodes that host in the global space. The scope of such a node lists two
  paths for every space. 1,000 such nodes and 10,000 spaces are 20 million
  scope entries, about 2 to 3 GB, and a scope leaf of several hundred KB for
  each of those nodes. A node that took `routes` and `peers.by_space` whole,
  as one path each, would not have this cost. Not decided.
- Sessions with workers that read no tree. Each keeps a pruned tree on the
  primary.

Memory does not bind at this size. The parts listed under [Scale](#scale)
bind first.

### Bodies behind handles

Agreed on 2026-11-28, not built. A body in the tree does not have to be held
in the tree. A leaf can hold a handle that returns the hash or the content on
demand. The logical model, the hashes and the wire do not change.

- The hash of a leaf is already in its node. The root, the dirty set and the
  comparison of a path with what it was read hashes and never content.
- Content is read in one place: when a frame that carries the leaf is built.
- A pool keyed by the hash of the content holds each distinct body once. The
  hash in the node is then the handle. Equal content in several places is one
  entry, which also covers [repeated peer entries](#repeated-peer-entries) in
  memory.
- Content under a hash does not change. A read from the pool needs no lock
  and has no question of consistency.
- The pool keeps what is read often in memory and the rest on disk.

Two points for the build.

- An `assigned` leaf is an instance and its config, so it differs for each
  instance. To share the config, the leaf holds its own part and a handle to
  the config, and its bytes are put together on demand. Its hash is computed
  from the whole bytes when it is written and does not change.
- A frame is built under the store's lock today. A read that may go to disk
  has to happen outside it.

A deployment version is already a row of `deployment_versions`. The handle of
a config can be the deployment and its version, and the table is then the
disk tier with no new store. Proposed, not confirmed.

The saving, against the estimate above, is the content of the `assigned`
leaves and the fold's decoded copy of the same versions, about 0.6 GB. The
structure of the tree is not reduced. That needs a smaller node.

### Scheduler work in the mutation

Built on 2026-12-02 in another form than the one agreed below. The user
chose it that day: the scheduler is part of the store (`state/scheduler.go`),
the engine (`state.Engine`, named `Service` until that day) holds its state
and calls `reconcile` on one fixed line after an operation returns. Update
triggers are removed. `reconcile` has no error return, and the "did not
stabilize" guard is removed. What `reconcile` and `Sweep` cost is unchanged,
and the wake for each pending drain decision is not built. See
[The scheduler in a block](../engineering/api.md#the-scheduler-in-a-block).

The scheduler registered one update trigger until then. The following was
read from `app/primary/scheduler` on 2026-11-28.

- `reconcile` runs in every commit. It takes the deployments that the
  mutations of the commit name: a deployment, an instance, or the
  status of an instance. It does nothing further for a commit that names none.
- For a commit that names one, it lists the evicted nodes with a filter on
  `nodes.status`, which has no index. Every status report of an instance is
  such a commit.
- For each of those deployments it reads the latest deployment, every instance
  that is not final, and the pinned version and the latest status of each. It
  then runs every rule (`step`), and reads and runs again until nothing
  changes.
- `Sweep` is a commit of its own. It runs every 2 seconds and after every
  block that put an instance into draining (`instances.RunSweep`, since
  2026-12-02). An applied report of a node is an operation of its own that
  marks the same deployments. It lists the deployments with a draining
  instance with a filter on `scheduled_instances.state`, which has no index.
  With 100,000 nodes reporting, the wakes are continuous.
- At start, one commit runs the rules for every active deployment.

Agreed direction, 2026-11-28: a mutation calls the scheduler, and it applies
the rules that can follow from what it writes. Every mutation is written in
this code base, and each knows which rules can apply. No generic pass runs
after a commit.

| Mutation | Rules that can apply |
|---|---|
| A deployment is written | Retire an instance that is obsolete or whose deployment is stopped. Create an instance |
| The status of an instance is written | Promote the instance when it is ready. Promote a standby when the serving instance has ended. Finalise an instance that has stopped |
| A node is evicted | The rules for the instances on that node |
| None | End a draining instance once its decision is in force, or at its deadline |

- Rules follow one another. A status write can finalise an instance, and that
  allows the creation of its successor under the recreate strategy. The
  mutation applies the whole chain.
- This is the interim form. The end state agreed on 2026-11-29 is that a write
  marks what the scheduler must look at and one scheduler step runs over the
  marked set before the block is cut. In both forms the scheduler's write is
  an event of core of its own, authored by the primary (see
  [The scheduler](event-log-storage.md#the-scheduler)).
- A rule that a mutation leaves out is a deployment that does not progress,
  and no pass finds it. Proposed, not confirmed: `step` stays as a test
  oracle. After every commit in a test, running it over every deployment must
  change nothing. `CheckProjection` works in the same way for the tree.

The last row is the whole work of the sweep. Agreed direction: a wake for a
pending decision, or for a batch of them, replaces the general sweep.
Proposed mechanism, not confirmed:

- The mutation that writes `RUN_DRAINING` adds the instance, the sequence and
  the deadline to a set held in memory. The set is rebuilt at start from the
  draining rows.
- One timer runs to the earliest deadline. Every decision has a deadline of
  30 seconds, so the timer alone is enough for a decision to end.
- The dirty set of the commit names the nodes that take the changed route.
  The publisher counts those nodes down for the decision as each applies a
  map at or after its sequence, or disconnects. At zero it wakes that
  decision.
- Wakes that arrive together share one commit.
- A wake that is lost costs the wait until the deadline.

The count waits on less than the barrier does today. The barrier holds for
the last route change of a node, which may be a later change that the decision
does not depend on.

## Implementation

Built on 2026-11-27 and rebuilt on 2026-11-28 in the working tree. The tree is
not signed, so a worker's check of the root finds a defect and not a dishonest
primary.

### Where the code is

| Part | Location |
|---|---|
| The tree, the trie and the hashes | `backend/lib/projection/tree.go` |
| The fold from entities to leaves, the scopes, `takers`, the peer groups, the dirty set | `backend/lib/projection/fold.go` |
| Frames: the spine, snapshots, updates, and the check and merge on receipt | `backend/lib/projection/frame.go` |
| The `Follower` that turns frames into instances and live deployments and says when the network changed | `backend/lib/projection/assemble.go` |
| The network of a node read from the tree it holds: kernel topology, policy rules, publish set, DNS catalog | `backend/lib/projection/net.go` |
| The instance of the tree, the hook from `b.Apply`, the rebuild at start | `backend/storage/primarydb/state/projection.go` |
| The queue, the block of an operation and the stop on a failure in it | `backend/storage/primarydb/state/write.go`, `block.go` |
| The stop on a storage error | `backend/storage/primarydb/pq/open.go` |
| Frames for each node, the last route change of each node, the barrier | `backend/app/primary/nodepublisher` |
| The stored form of a held tree and its read back | `backend/lib/projection/stored.go` |
| The worker's use of the tree | `backend/app/secondary/cluster_session.go` |
| The table a worker stores its tree in | `backend/storage/secondarydb/sq/projection_tree.go`, `backend/storage/secondarydb/state/projection_tree.go` |

- `state.Engine` owns one `projection.Fold`. `Open` builds it from the
  tables: `seedProjection` reads the inputs and calls `Fold.Seed(blockSeq,
  inputs)` with the number of the last block.
- `Block.Apply` writes its mutations to the tables with
  `pq.BlockWriter.Apply`, which returns each as an `apigen.Applied`: the
  mutation as the log holds it, with the metadata its entity holds after it.
  It then calls `Engine.foldApplied`, which calls `Fold.Apply(blockSeq,
  applied)` with the number of the open block. The state trees take the
  mutations later, at the close of the events of an author
  (`Engine.treesApplied`). Until 2026-12-02 the engine registered both as a
  hook on the transaction's `*pq.Queries`, which `q.Apply` called. That an
  operation edits the tree through `b.Apply` is an implementation detail:
  the contract is that the operation leaves the tree updated (stated by the
  user on 2026-12-02).
- `Fold.Apply` reads the deployment version of a write from the metadata of
  its `apigen.Applied` (`Applied.DeploymentRecord`). A mutation carries no
  metadata.
- The store's write mutex guards the tree. A reader is inside a `Subscribe`
  callback or inside `Engine.View`. The lock order is the store's mutex and
  then the publisher's.
- The publisher holds no map, no tree and no rows. When a block is on disk
  the engine takes the dirty set from the fold (`Take`), which is already
  split by node, and hands it to every subscriber in the `state.Commit` of
  the block, as `Commit.Projection`. The publisher has one subscription
  (`state.Subscribe`) and builds one frame for each node whose delta is not
  empty. A frame is the changes of one block.
- One type, `projection.Follower`, turns frames into what a node uses. A
  worker's session has one. The primary has one for its own node's network
  (`SnapshotAndSubscribeNet`) and one for its volume sweeper (`WatchNode`).
- `dirty.go`, the map cache for each node and the `node_netmap` table are
  removed. `cache.go`, `render.go` and `scope.go` remain as the test oracle
  (`*_oracle_test.go`).

### Tree

- The typed shape in [Shape](#shape) is the logical shape, and the rest of
  this note reasons in it. The code and the wire use one generic node type for
  every level. This was agreed for this iteration on 2026-11-27.
- A branch is an array of nodes in key order. Each node carries its key. No
  level is a map.
- A named branch such as `peers` is a node whose key is the field tag.
- A leaf is the encoded bytes of an existing message.
- A branch exists when it holds a leaf or when a node's scope names it
  (`Hold`, `Release`). A scope path with no entries is an empty branch.

| Path | Leaf |
|---|---|
| `[2]` | The six bytes of the cluster prefix |
| `[3, node, 4, instance]` | `NodeInstance` without `status_watermark` |
| `[3, node, 5]` | `NodeDeployments`: a `LiveDeployment` for each live deployment of the node, in deployment id order |
| `[3, node, 6]` | `ProjectionScope`: the paths of the node's scope |
| `[3, node, 7]` | `ProjectionPeer` of the node itself, with `ingress_publish` |
| `[4, 4, space, node]` | `ProjectionPeer` without `ingress_publish` |
| `[4, 5, deployment, node]` | The same |
| `[5, space, deployment, 4, instance]` | `ProjectionRoute { hosting_node_id, ordinal }`: a placement and its `/120` |
| `[5, space, deployment, 5, ordinal, node]` | `ProjectionRoute { hosting_node_id, ordinal, serving }`: the node that serves the ordinal and its `/100` |
| `[6, space, deployment]` | `ProjectionDnsService` |
| `[7, 1 or 2, space, deployment, policy]` | `NetPolicyRule` |

A promotion is two writes in one block: the old placement to draining, then
the new placement to serving. A serving flag on each placement would change
two leaves under `routes`, and the barrier would wait on a promotion that
moved no route. The serving leaf is keyed by ordinal and node for that reason.
Between the two writes it stays on the draining node, so a promotion on one
node changes no leaf under `routes`.

Hashes are SHA-256.

| Item | Hash |
|---|---|
| Leaf | `H(0x00, bytes)` |
| Branch | `H(0x01, trie root)`; the trie root of no children is zeros |
| Trie leaf | `H(0x02, key, hash of the child)` |
| Trie fork | `H(0x03, bit, left, right)` |

The trie is a crit-bit trie over the 64-bit key. A fork exists only at a bit
where two keys differ.

### Dirty set

- `put`, `del`, `hold` and `release` in the fold record the path they touch,
  with what was there before the first touch: whether the path existed,
  whether it was a leaf, and the hash of the leaf.
- `Take` compares each recorded path with the tree as it is and writes the
  entries described in [Deltas](#deltas). It then gives each entry to the
  nodes that take a prefix of its path, through `takers`.
- A rebuild of the tree from the tables marks every node for a snapshot.

### Wire

`NodeProjection` is `{ block_seq, tree }`. `tree` is a `ProjectionFrame { block_seq, root, snapshot, tree, changes,
status_watermarks }`. Until cluster protocol 19 both numbers were named `seq`. A level is a `ProjectionNode { key, kind, hash, leaf,
children, skeleton, siblings }`. An entry of `changes` is a
`ProjectionChange { path, removed, node }`.

- A level above the scope lists the children that lead to the scope.
  `skeleton` is the trie of the level in pre-order: a bit index for a fork,
  `0xFE` for the next listed child, `0xFF` for the next hash in `siblings`. A
  hash in `siblings` stands for a subtree of the trie that holds no child on
  the way to the scope.
- In a snapshot each path of the scope is written in full. In an update it is
  written as `KEEP`.
- An entry of `changes` with `node` replaces what the receiver holds at the
  path. An entry with `removed` deletes it. A receiver never removes a branch
  because it became empty.
- A snapshot carries `status_watermarks`, the newest status time the primary
  holds for each instance of the node. The node sends the statuses it holds
  after that time.

A node applies a frame (`Receive`) and checks:

1. A change is under a path of the scope the node holds, and is not the scope
   leaf.
2. A removed path is held, and a `KEEP` names a path that is held in full.
3. Every listed child sits where the bits of its key place it in the skeleton.
4. The hashes combine to `root`.
5. The scope leaf lists separate paths in order, with the node's own branch
   among them, and each was received in full.
6. An update has a higher block number than the tree it is applied to. A
   snapshot is not compared with the tree it replaces.

A frame that fails applies nothing and ends the session. The node connects
again and starts from a snapshot.

A node then derives, through `Follower.Apply`:

| From | Result |
|---|---|
| A snapshot | Every assigned instance, the live deployments, and a map |
| A change under `assigned` | The instance row. An instance that is no longer assigned becomes a row in state `FINALIZED`, built from the leaf the node held |
| A change of `live` | The live deployments, each with its volume |
| Any other change | A map, assembled from the whole tree the node holds and stamped with the block number of the frame |

The map lists the node itself, from `self`, and every node that hosts a route
in the scope, from the groups the node takes.

### The one wire form

The first build of 2026-11-28 kept the old form for one release: the
`instances`, `net_map` and `deployments` sections of `NodeProjection`, a
`projection_tree` flag in the hello, and a follower in each session on the
primary that derived the sections for a worker that read no tree. All of it
was removed later the same day.

- `NodeProjection` held `seq`, `tree` and `acme` with tags 2, 3 and 5
  reserved. Since protocol 18 it holds `seq` and `tree`, and tag 4 is
  reserved too. Since protocol 19 `seq` is named `block_seq` (see
  [Block numbers and the deployment record](#block-numbers-and-the-deployment-record)).
- A projection with no tree ends the session. Until protocol 18 an update
  with no tree carried ACME state alone.
- `EnrollmentAccepted.node_id` gives an enrolling worker its node id. It reads
  the snapshot of the response through a `Follower`, as a session does.
- `apigen.ClusterProtocolVersion` became 16. A worker on 15 would read a
  snapshot with no `instances` section as a node with no instances and stop
  its workloads. It refuses the session at the version marker instead, before
  it applies anything, and keeps running what it has.
- The primary cannot upgrade a worker on protocol 15, because the instance of
  the self-deployment that upgrades it travels in the projection. Each worker
  is upgraded on the node with `opendeploy upgrade`, as for the earlier
  changes of the protocol version.
- `ClusterNetMap.derived_from_seq` is renamed `node_changed_seq` and keeps its
  tag. The map is no longer a wire message. It is what a node assembles and
  stores.

### The live leaf with volumes

Built on 2026-11-30 as phase 1 of
[space-move-as-clone.md](space-move-as-clone.md).

- The `live` leaf is a list of `LiveDeployment` pairs: a deployment id and
  the id of the volume the deployment holds. The volume is
  `Deployment.ResolvedVolumeID()`: the deployment's `volume_id`, or its own id
  when it has none. It is always present in the leaf.
- `refreshLive` in `fold.go` writes the pairs in deployment id order. The
  hash of the leaf is the hash of its bytes, as for every leaf.
- `NodeDeployments.live` has tag 2. Tag 1, the old `live_ids`, is reserved.
- The leaf changes when a deployment placed on the node is created or
  deleted. `volume_id` is fixed, so an update of a deployment does not change
  it.
- A block that deletes one deployment and creates another with the same
  volume changes the leaf once. The frame of that block holds the new pair
  and no frame holds the volume without a deployment.
- `apigen.ClusterProtocolVersion` became 17. A worker on 16 would read the new
  leaf as a list that is present and empty, and its sweep would remove the
  volume of every deployment with no instance on the node. It refuses the
  session at the version marker instead.
- A tree a worker stored under protocol 16 holds the old leaf. Nothing reads
  the stored tree, and the first session replaces it with a snapshot.

What a node does with the pairs is in
[engine.md](../engineering/engine.md#volume-removal).

### The acme branch

Built on 2026-12-01 as part of
[acme-issuance-attempts.md](acme-issuance-attempts.md).

- `BranchAcme` has tag 8. An attempt is the leaf at
  `{acme, hostname key, attempts (2), attempt id}`, and its body is the
  `AcmeIssuanceAttempt`.
- The hostname key is the first 8 bytes of the SHA-256 of the hostname, read
  as a big-endian integer (`projection.AcmeHostnameKey`). Chosen while
  building. Two hostnames with one key would share a branch, and each node
  that takes either would receive the attempts of both.
- A node takes the branch of each hostname it publishes
  (`Fold.AcmeHostnames`): the ACME routes of the deployment versions assigned
  to it, and of the deployments whose ingress it publishes. The fold marks
  the scope of a node when its instances, a pinned version or a published
  deployment change.
- The fold applies an attempt after the other types of one `Fold.Apply`
  call, so the scope is settled first.
- `Derived.AcmeChanged` is set by a snapshot and by a change under `acme`,
  and `Derived.Acme` then holds every attempt of the node's tree
  (`projection.ReadAcme`). Such a change does not set `NetChanged`.
- `Fold.AcmeClaims` gives the ACME manager each claimed hostname with its
  method and its publishing nodes. `Fold.Hostnames` is removed.
- `apigen.ClusterProtocolVersion` became 18. A worker on 17 would ignore the
  branch and wait for `NodeProjection.acme`, which is no longer sent.
- A worker reads the attempts of its stored tree at agent start
  (`applyStoredProjection`). They are marked as not delivered by a session,
  so the node serves from them and opens no order.

### Block numbers and the deployment record

Built on 2026-12-02 with the write log as blocks (see
[block-log-tables.md](block-log-tables.md)).

- Every number that named the write sequence names a block.
  `ProjectionFrame.block_seq` and `NodeProjection.block_seq` are the block
  of the frame, and `NetMapStatus` reports `persisted_block_seq` and
  `applied_block_seq`. Agreed by the user on 2026-12-02: `seq` is
  `block_seq` on the wire, and a frame is the changes of one block.
- In `lib/projection`: `Fold.Seed(blockSeq, inputs)`, `Fold.Apply(blockSeq,
  []apigen.Applied)`, `Fold.BlockSeq`, `Changes.BlockSeq`,
  `Derived.BlockSeq`, `Received.BlockSeq`, `Net.BlockSeq` and
  `ReadNet(tree, nodeID, scope, blockSeq)`.
- In `nodepublisher`: `AppliedBlockSeq()` and `WaitForBlock(ctx, blockSeq)`.
- The assignment leaf is a `NodeInstance`: the instance and a
  `DeploymentRecord`. The record holds the deployment, the `WriteMetadata`
  of the write that made the version in field 3, and a `deleted` mark in
  field 4. Field 2, which held the former meta, is reserved. The instance
  has no metadata in the leaf.
- `apigen.ClusterProtocolVersion` is 19. A worker on 18 would find no meta
  in a record and read every assignment as version 0. With the new number a
  session between a worker on 18 and a primary on 19 ends at the version
  marker.
- A worker's database is at format 3. Its open converts a database of format
  2, which v0.0.638 wrote: each assignment cached in
  `local_scheduled_instance_cache` is rewritten so its record carries
  `WriteMetadata` in place of the former meta
  (`DeploymentRecord.AdoptFormerMeta`). The version, the delete mark and the
  two times are carried. The block is left 0, because the former meta states
  a sequence of the log as it was before it was written as blocks.
- The stored projection tree of a worker is not converted. A node reads its
  network and its ACME attempts from it, which hold no record, and the first
  snapshot of a session replaces it.
- The blocks of a converted primary are numbered from 1, so a block number
  is lower than the sequence a worker's stored tree holds. A session opens
  with a snapshot, which replaces the stored tree whatever its number.

The field number of the record's metadata, the protocol number and the
conversion of the worker database were chosen while building and were not
discussed.

### The stored tree of a worker

A worker stores the pruned tree it holds and reads its network from it. The
stored tree is what a node starts from before it reaches the primary.

| Stored | Where |
|---|---|
| A row for each leaf, and for each branch with no child, under a path of the scope | The table `projection_tree` of `secondary.db`, keyed by the bytes of the path |
| The levels above the scope, with each scope path as a `KEEP` marker, the root and the block number | `local_kv`, key `projection_tree_spine` |

- The write is in the transaction that applies the frame's rows and map.
- A snapshot replaces every row. An update deletes the rows under each changed
  path and writes what the node holds there after the frame. The cost follows
  the size of the change and not the size of the tree. The spine is written
  whole with every frame.
- A branch with no child is a row because a held branch changes the root. An
  update also clears and rewrites the marker of each level above a changed
  path, so the rows are exactly what a full write would give.
- Every frame that verifies is written. A tree whose network cannot be read
  is stored like any other, and the node reports the error.
- `StoredProjectionTree` reads the rows and the spine back through `Restore`,
  which builds a snapshot from them and gives it to `Receive`. A stored tree
  that does not hash to its root is refused.
- The enrolment response is stored the same way.

Built on 2026-12-01: the assembled `ClusterNetMap` is removed. Its definition was removed from `datamodel/` on 2026-12-01.

- `projection.ReadNet` reads the kernel topology, the policy rules, the
  node's publish set and the DNS catalog from a tree and its scope. It is the
  one place that checks what the tree states: the keys and ports of the node
  and of each remote host, the underlay addresses and their family, a remote
  host in a peer group the node takes, one host for a routed prefix, and the
  rules. An error gives nothing.
- A worker applies a frame in two steps. It stores the rows and the tree in
  one transaction. It then reads the network from the tree it holds and
  programs the kernel. A read or a kernel error leaves the kernel as it was
  and is reported in `NetMapStatus.reconciliation_error`.
- At agent start a worker reads the stored tree for the cluster prefix
  (`storedClusterPrefix`) and programs its network from it
  (`applyStoredNet`).
- The primary's own node follows its frames in process and reads its network
  the same way (`Publisher.SnapshotAndSubscribeNet`).
- Removed: the `ClusterNetMap` and `ClusterNetMapRoute` messages, the
  `worker_cluster_net_map` key as a cache, the check of a map's stamp against
  the cached one, and the pass that validated and normalised a map. The peer
  and DNS leaves keep their bytes under the names `ProjectionPeer` and
  `ProjectionDnsService`.
- A worker last run by a release before v0.0.634 has no stored tree. Up to
  v0.0.638 it read the cluster prefix from the `worker_cluster_net_map`
  value that release left. That read was removed on 2026-12-02, with
  v0.0.638 as a required release
  ([api.md](../engineering/api.md#required-release-v00638)).
- Not changed: a worker's instances are still read from its instance rows.
- Chosen while building and not discussed: a tree whose network cannot be
  read no longer refuses the frame. The frame's rows and tree are stored and
  the error is reported. Before, a map the node could not accept left the
  whole frame unwritten. Enrolment likewise refuses a snapshot that does not
  verify or has no cluster prefix, and no longer one whose network cannot be
  read.

### Chosen while building

These were chosen while writing the code and were not discussed.

| Choice | Reason |
|---|---|
| A route leaf holds the ordinal, and the prefixes are derived at assembly | A leaf does not depend on the cluster prefix |
| A placement leaf for each instance and a serving leaf for each ordinal and node | A promotion on one node changes no leaf under `routes`. See [Tree](#tree) |
| An ordinal with a standby and a draining placement and no serving one keeps its serving leaf on the draining node | The state exists only between the two writes of a promotion. The old render gave such an ordinal no `/100` route. No committed state differs |
| `self` holds the node's whole entry, with its address and key beside `ingress_publish` | A map always lists its own node, and a node that hosts nothing is in no group |
| The tags `4` and `5` for `placements` and `serving`, and for `by_space` and `by_ingress` | The convention of the data model file: content starts at `@4` |
| A map lists the hosts of the routes in the scope, and not every member of the groups the node takes | The map is then equal to the map of the old render, apart from `ingress_publish` on other nodes, and a node sets up no tunnel to a peer it has no route to |
| A map is assembled for every frame that changes anything but `assigned` and `live` | One rule, with no list of which paths a map reads. A frame that changes a peer the map does not list gives the same map with a higher stamp |
| A scope change is a snapshot of everything the node takes, and not only of the paths it gained | One form of message for a path that is new to the node |
| A snapshot in the middle of a session is treated as one at its start: instances that are absent are finalised and statuses are sent again from the watermark | The same code path. A scope change is rare |
| An instance that leaves `assigned` reaches the worker as a `FINALIZED` row built from the leaf it held, and no longer as the row of the write | The tree is the payload. The worker reads only the state of such a row |
| A node that is evicted receives no frame for the block that evicts it | It is not a member and has no scope. Its session is ended by the eviction message |
| ACME state stays outside the tree | It had a writer outside any commit. Changed on 2026-12-01: see [The acme branch](#the-acme-branch) |
| The stored form of a worker's tree: a row for each leaf and each childless branch, and the spine as one value | A write follows the size of the change. One value for the whole tree would be written whole on every frame |
| A frame that the node refuses to apply writes no part of the tree, and the next applied frame writes all of it | The tree is written in the transaction of the frame's rows and map |
| The fold is seeded again from the tables inside the transaction if it reports an inconsistency | An instance that pins a deployment version the fold does not hold. It was not seen in tests |
| The node id of an enrolling worker is a field of the enrolment response | The worker needs it to read its own branch of the tree |
| `DeploymentRecord.metadata` at field 3 with cluster protocol 19, and the conversion of a worker's database to format 3, which carries the version, the delete mark and the two times and not the block | A worker on 18 would read every assignment as version 0. The former meta states a sequence of the log of v0.0.638, which names no block. Chosen on 2026-12-02. See [Block numbers and the deployment record](#block-numbers-and-the-deployment-record) |

### Not built

- The signature over the root. Since 2026-12-02 a holder of the full tree is
  the one that would check it (see [Verification](#verification)).
- A check of the scope against the rules.
- A saving on the spine, such as numbered hashes.
- Sending repeated leaf content once in a frame.
- Handles and a pool for the bodies of leaves.
- Scheduler rules applied by the mutation, and a wake for each pending drain
  decision in place of the sweep.
- Pruning of group membership by priority.
- Distributors.
- A new session that compares roots before it asks for a snapshot, and a
  worker's instances read from the stored tree.

### Limits found

- Every update carries the whole spine. A node with many scope paths receives
  every level above them in each update.
- A node in several groups has one copy of its entry in each. A node that
  takes two of those groups receives the entry twice, until repeated content
  is sent once. See [Repeated peer entries](#repeated-peer-entries).
- A scope change sends a snapshot. A rule added between two large spaces
  sends one to every host of both.
- The spine of a worker's stored tree is written whole with every frame.
- An error inside `b.Apply` itself, such as a UNIQUE constraint, stops the
  process since 2026-12-02.

### Tests that ran

The list records the tests as they ran when the tree was built, in the terms
of that time. Since 2026-12-02 a commit is a block, and a sequence is a
block number.

- `lib/projection`: the root does not depend on the order of edits; held
  branches; removal of a subtree; a snapshot and updates against the full
  tree over random edits and scope changes, with a check that a node which is
  sent nothing still holds what the full tree has under its scope; a path
  written back is no entry; refusal of a changed leaf, sibling hash, key or
  root, of a removed child, of a snapshot that lists changes, of a frame that
  hashes to the root and withholds a child of a scope path, and of an update
  with a change outside the scope, of the scope leaf, with other content, left
  out, or that removes a path that is not held or is still there.
- `state`: the tree against a rebuild from the tables, leaves and root, after
  every commit that the shared assertion follows (`CheckProjection`); a
  operation that rejects before its first apply; queued operations run in
  order, each with its own sequence; an error reported after an apply does not
  undo the write; a storage failure stops the process, on a read and in a
  block. The cancellation test was removed with the caller's context on
  2026-12-02.
- `nodepublisher`: over generated clusters, after every commit, the map a
  node derives from its frames equals the old render, and at the end its
  instances, live deployments and held tree equal a fresh snapshot; a route
  change sets the last route change of the node to the commit; a promotion on
  one node sends the other node nothing and is in force at once, and a
  promotion to another node holds the barrier until both report.
- `secondary`: a worker's rows, live deployments and map from a snapshot and
  from updates, and the `FINALIZED` row of an instance that is no longer
  assigned; the refusal of a projection with no tree, and the attempts of
  the tree held after a projection is stored; an enrolment response read from its tree, and the refusal of one
  with no node id, with a map the node cannot accept, or with a tree that
  does not hash to its root.
- The stored tree: in `lib/projection`, over random edits and scope changes,
  the rows after each write equal the rows of a full write and read back to
  the root of the full tree, with branches that have no child among them, and
  rows with one missing, with a changed leaf, or with no spine are refused;
  in `secondary`, the stored tree equals the held tree after a snapshot,
  after each kind of update, after a refused frame and the frame that
  follows, after the database is opened again, and after the snapshot of a
  new session.
- A temporary detector in `Commit`, run once on 2026-11-27 over the `app` and
  `storage` suites and then removed, found no production write that returns
  an error after `q.Apply` succeeded. It found one test that expects a UNIQUE
  constraint to refuse a second chunk record.

## Implementation plan

The plan was carried out on 2026-11-27, and the result was rebuilt on
2026-11-28. [Implementation](#implementation) records what stands. The text
below is the plan as it was written on 2026-11-27, kept as a record. Where it
names `changed_seq`, a version, `derived_from_seq` or a scope hash, the design
above replaces it.

The plan is for the current code: one primary, SQLite, and `Commit` as it is.
It does not depend on the block log.

### Step 1: the tree in the primary, the same messages to nodes

1. Add the tree, the paths, `changed_seq`, pruning and assembly as a package
   under `lib/`. `app/secondary` imports only `lib/`, and it needs the same
   code in step 2. Hash fields are left out until step 3.
2. Keep `cache.go` as the cache of base entities. Each mutation recomputes the
   leaves it affects from the cache and writes those whose bytes changed.
3. The ingress plan stays one evaluation over all nodes and deployments. It
   runs when its inputs change, and its output is written into the `peers`
   leaves and the publish set.
4. Add `scope` and `takers`, edited by recomputing the nodes a change can
   affect.
5. The mutations of a commit edit the tree inside `Commit`, as `q.Apply`
   writes the tables (see [Commit](#commit)).
6. For each dirty node, prune and assemble into today's `NodeProjection`.
   `derived_from_seq` is the version of the node.
7. Rewrite the barrier (`barrier.go`) over versions.
8. Remove `dirty.go`, the map held for each node, and the `node_netmap` table.

At start the tree and the scopes are built from the tables, as `seedCache` and
the global render do today. Every `changed_seq` is the current sequence.

### Step 2: the pruned tree on the wire

1. Add the pruned tree and its update as messages, with a marker for an
   element that was removed.
2. A worker stores its pruned tree, merges updates, assembles its map, and
   reports its version.
3. The primary applies its own node's projection the same way
   (`netmapapply.go`).
4. A node on the previous release keeps the messages of step 1 for one
   release.

### Step 3: hashes

1. The trie and the hash fields.
2. The scope hash, and the worker's check of the paths it received.
3. The signature follows with the block log.

Nothing consumes a hash before step 3. Dirtiness needs `changed_seq` and the
scopes.

### Commit

The tree is edited by the mutations of a commit, under the
[mutation contract](event-log-storage.md#mutation-contract).

Since 2026-12-02 the engine runs each write as an operation on its own
goroutine (see
[The engine and a write](../engineering/api.md#the-engine-and-a-write)):

```text
queue                       the caller waits on a channel
begin                       on the engine's goroutine, under the write mutex
the operation
  validation                may reject; nothing is touched
  b.Apply                   writes the tables and edits the trees
the scheduler               no error return (update triggers until 2026-12-02)
insert the write event      an error stops the process
set the sequence
commit                      an error stops the process
publish to nodes
answer the caller
```

- A queued operation is not cancelled by its caller. Until 2026-12-02 the
  caller's context was checked before the first touch.
- The store's write mutex is held from the start of the operation until the
  publication returns, and a reader of the tree takes it. A node that
  connects in between does not receive state that is not committed.
- Publishing stays after the commit.
- `pq` cannot import the publisher. `q.Apply` in `pq` returns the mutations
  it materialised, and `Block.Apply` in `state` applies them to the tree.
  There is no hook since 2026-12-02.
- The process stops on a failure in the block after the operation touched
  state (`Engine.fatal`). Start rebuilds the tree from the tables. Every
  storage error stops the process where it happens, on a read outside a
  block as well
  (see [A storage error stops the process](../engineering/api.md#a-storage-error-stops-the-process)).
- The engine does not see a rejection, so nothing detects an operation that
  reports one after it touched state. The write is kept and published. Until
  2026-12-02 the tables rolled back and the tree kept the edit until the
  next restart. Tests cover the contract.

### Tests

- After each commit in the domain test suites, whether it succeeded or
  returned an error, the tree is compared with a tree rebuilt from the tables.
  This is the test of the mutation contract.
- The old render is kept in tests during step 1. Its output for each node is
  compared with the new assembly across generated clusters.
- A node is in `takers` of a path exactly when the path is in its scope.
- The existing scope, render, publisher and barrier tests pin the special
  cases. Most are rewritten in step 1.
- The network policy cases of the VM suite
  ([../engineering/network-policy-e2e-coverage.md](../engineering/network-policy-e2e-coverage.md))
  cover the result on real nodes.

### Sticking points

- Some leaves depend on several entities. The DNS ordinals of a deployment
  depend on the states of all its instances, and a route depends on the
  instance and on the networking mode of its deployment. The mapping from a
  mutation to the leaves it affects is where the care goes.
- The UNIQUE constraints in the schema must be a backstop and not the check.
  Each call site that can violate one validates before `b.Apply`. The sites
  are sibling keys of values and assets, the node identifier, session ids,
  the nix repo, and the identity of a chunk record. They were not audited by
  reading. See [Tests that ran](#tests-that-ran) for what a run found.
- A trigger runs after `mutate` has touched state. The scheduler's `reconcile`
  returns storage errors and "scheduler did not stabilize deployment". Either
  stops the process, so a defect in the scheduler that one request triggers
  restarts the primary on each retry of that request. Since 2026-12-02 the
  guard is removed: a defect of that kind is a loop that does not end, under
  the write lock.
- ACME state had a writer outside any commit and no sequence, and kept its
  side channel in step 1. It is in the tree since 2026-12-01.
- A worker that merges updates must be told that an element is gone. A whole
  map never needed that.
- Pruning runs under the write lock, as rendering does today. Sends that do
  not hold up writes need immutable versions of the tree, which is later work.
- Applying an identical map on a node after a restart of the primary must be
  cheap. That was not checked.

### Code size

`nodepublisher` is about 1,800 lines without tests and 1,500 lines of tests.
The figures below are estimates.

| Step | Effect |
|---|---|
| 1 | About neutral. `dirty.go`, the bookkeeping for each node and the stamp table are removed. The tree, the paths, the scopes and pruning are added |
| 2 | An increase, mostly on the worker, which gains storage of the tree, merging and assembly. The old messages stay for one release |
| 3 | An increase of a few hundred lines for the trie and its proofs |

## Options set aside

| Option | Reason |
|---|---|
| A hash of each node's projection in the tenant block | The render of every affected node is in the write path |
| One tree whose leaves are base entities | See [Two roots](#two-roots) |
| One tree of entities for nodes and users, with a derived tree of sets and scopes | See [One tree for nodes and users](#one-tree-for-nodes-and-users) |
| One signature over the tenants of a write block | It saves signing operations only and adds a stored path to every tenant block. Tenants share no state |
| Signatures on branches in place of the root | A branch signed when it last changed cannot be told from a branch that is withheld. Freshness of an unchanged branch comes from its path to a fresh root |
| Signatures on chosen branches beside the root | Possible later for a branch that every node takes. The branch is signed again on every block, and the saving is in bytes and not in time |
| A flat list of scopes with their sibling hashes on the wire | The pruned tree carries the same information once |
| Maps in place of keyed arrays | A map has no defined order, and an element has no place for its key and hash |
| Editing the tree after `mutate` and the triggers have returned | The mutation contract makes it unnecessary and also removes the savepoint for each write in the block design |
| A check in `Commit` that stops the process when `mutate` errors after a touch | It adds code to the write path for a case that tests cover |

## Open questions

- Is ACME state a function of the log, so that the `acme` branch can be part
  of the signed tree? Answered on 2026-12-01: each try is an entity in the
  log and a leaf of the tree. See [The acme branch](#the-acme-branch).
- What marks a removed element in an update? Answered on 2026-11-28: an
  entry `(path, removed)` in the dirty set. See [Deltas](#deltas).
- Does `assigned` carry the pinned deployment version in full, or a reference
  that the node fetches once?
- Does the assignment leaf carry the write metadata of the instance and of
  the pinned deployment version? Raised by the user on 2026-11-30, so that a
  node can check the author's signature. A field for each is proposed in
  [entity-state-trees.md](entity-state-trees.md#write-metadata-in-the-assignment).
  Built in part on 2026-12-02: the `DeploymentRecord` of the leaf holds the
  `WriteMetadata` of the deployment version, in place of the `EntityMeta` it
  held before. The instance has no metadata in the leaf.
- Is `live` one list for a node or one element for each deployment?
- Does a stopped deployment keep a stopped instance on its node, with its
  route, so that the instance retains the volume and the `live` leaf goes?
  Stopped would then be a state an instance can leave again, and an instance
  on a lost node would be finalised. Deferred on 2026-11-28. It does not remove
  the split in [Own and shared parts](#own-and-shared-parts). Not worked
  through: routes to stopped placements in every taker's map, the deployment
  version a stopped instance pins when the deployment is edited, and volumes
  that belong to a deployment and not to an instance.
- Is the transformation part of the protocol version? If it is not, a release
  can change it, and a standby on another release cannot check the projection
  root during an upgrade. Answered on 2026-12-02: it is not, and no root is
  checked (see
  [The projection tree as a local concern](#the-projection-tree-as-a-local-concern)).
- Does a node check its scope against the rules, or only that it received
  every path its scope leaf lists? It belongs to the partial direction since
  2026-12-02 (see [Verification](#verification)).
- What refreshes the root of a worker that receives no update, so that it can
  tell a quiet cluster from a leader that withholds? A worker outside the
  scope of a commit is sent nothing for it. It belongs to the partial
  direction since 2026-12-02.
- Does a frame keep a hash of each changed subtree of the node as a guard
  against a fault, and does a reconnect compare subtree hashes (see
  [The projection tree as a local concern](#the-projection-tree-as-a-local-concern))?
- Is the membership of `peers.by_ingress` right as built: the hosts and the
  publishers of a deployment, while it has a publisher?
- Does a worker that starts from its stored tree check the scope leaf against
  anything, or is the root it was stored with enough?

## Sources

- [Kubernetes: Considerations for large clusters](https://kubernetes.io/docs/setup/cluster-large/)
- [Kubernetes: EndpointSlices](https://kubernetes.io/docs/concepts/Services-networking/Endpoint-slices/)
- [Kubernetes blog: Scaling Kubernetes networking with EndpointSlices](https://www.kubernetes.io/blog/2020/09/02/scaling-kubernetes-networking-with-endpointslices/)
- [Google Cloud blog: GKE 65k nodes and counting](https://cloud.google.com/blog/products/containers-kubernetes/gke-65k-nodes-and-counting)
- [AWS blog: Under the hood, Amazon EKS ultra scale clusters](https://aws.amazon.com/jp/blogs/containers/under-the-hood-amazon-eks-ultra-scale-clusters/)
