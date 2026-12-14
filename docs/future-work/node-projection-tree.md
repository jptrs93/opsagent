# Node projection tree

The [Rust node forest](../../rust/crates/projection) is a disposable
distribution index rebuilt from committed facts. It has no hash of its
own. The runtime exposes typed snapshots and changes for an authenticated
member. The cluster transport is still pending.

The rest of this note describes the Go implementation and its history.
Go builds one tree for a cluster (`lib/projection`,
held by the `state` package), of which each node receives a pruned copy in
`ProjectionFrame`s and keeps it in its database. What is built is described
in [networking.md](../engineering/networking.md#runtime-wiring). This
note keeps the directions for the tree that are not built, from discussions
held between 2026-11-27 and 2026-12-02.

## Status

| Topic | Section | Standing |
|---|---|---|
| The state root is needed only once the blocks of a stream are dropped, which is deferred | [Two roots](#two-roots) | Agreed |
| A peer keeps one leaf in each group. Content that repeats is sent once, below the tree | [Repeated peer entries](#repeated-peer-entries) | Agreed 2026-11-28; not built. The form of the table is proposed |
| Numbering the hashes a session has sent, to send each once | [Repeated peer entries](#repeated-peer-entries) | An idea; not a decision |
| Pruning a node from a peer group that another group covers | [Repeated peer entries](#repeated-peer-entries) | Deferred; a separate thread |
| A worker does not verify its pruned tree in the base case. Verification is performed by a node that holds the full state | [Verification](#verification) | Stated by the user 2026-12-02. The hashes and the frames that carry them are built and unchanged |
| The tree distributes a partial view to a worker. It has no hashes, it is not in the seal, and a verifier builds it from core state and caches it as a local concern | [The projection tree as a local concern](#the-projection-tree-as-a-local-concern) | Stated by the user 2026-12-02 and written in the data model files. Not built: the code hashes the tree and sends the hashes |
| The status watermark leaves the frame. The primary sends it at the start of a worker's write connection | [The projection tree as a local concern](#the-projection-tree-as-a-local-concern) | Stated by the user 2026-12-02. Not built |
| A distributor holds the full tree, consumes the raw writes and verifies for its workers | [Distributors](#distributors) | Stated by the user 2026-12-02. Not built, and not planned for the medium term |
| A body in the tree may be a handle to content held in a pool, in memory or on disk. The logical model and the hashes do not change | [Bodies behind handles](#bodies-behind-handles) | Agreed 2026-11-28; not built |
| A mutation applies the scheduler rules that can follow from it. A wake for each pending drain decision replaces the sweep | [Scheduler work in the mutation](#scheduler-work-in-the-mutation) | Direction agreed 2026-11-28; not built. The mechanism is proposed |
| A stopped instance that keeps its route and replaces the `live` leaf | [Open questions](#open-questions) | Deferred |

Also not built: a new session that compares roots before it asks for a
snapshot, and a worker's instances read from the stored tree.

The sizes in this note are estimates. Nothing was measured.

## Two roots

Two values are distinct.

| Root | Covers | Needed by |
|---|---|---|
| State root | The state of the data model, derived from the log by the rules of the fold. It is the result of a hash scheme over the entities that are not pruned, independent of the structure of a state tree (see [The state root](entity-state-trees.md#the-state-root)). Until 2026-12-03 the notes called it the live-state root | A stream whose blocks before a point are not kept, and a start from a snapshot |
| Projection root | A transformation of that state into the form a worker uses | A worker, and a node that distributes projections |

- Every node that holds the full history can replay it. A signature on the
  chain heads is enough for such a node, and it needs no state root.
- The state root is needed once the blocks of a stream are dropped. That is
  deferred for the node-reported stream, so the state root is deferred with
  it. Dropping blocks is not pruning in the sense of
  [api.md](../engineering/api.md#state-trees): an entity is pruned when a
  rule of the fold removes it from the state tree, whatever is kept of the
  blocks.
- The projection root is the leader's statement of what it tells workers. It
  is separate from the rules of the fold. Since 2026-12-02 the projection
  tree has no root in the seal (see
  [The projection tree as a local concern](#the-projection-tree-as-a-local-concern)).

## Repeated peer entries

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
the same mechanism as numbering the hashes a session has sent, applied to
leaf content, and the two can be built together.

With repeats sent once, removing a node from a group that another group covers
saves a key and an index for each repeat.

Three forms that change the tree were considered and set aside on 2026-11-28.

| Option | Reason |
|---|---|
| One list of peer entries, `peers.nodes`, with the groups holding member ids. A node takes the entry of every member of its groups | A member added to a group is a path that is new to the takers and unchanged in the tree, so the delta of a node needs a rule that follows the reference, and the worker needs the same rule to know what to hold. Each peer is then held as a separate child of `peers.nodes`, and the spine lists every one in each update: about 8 KB for 1,000 peers, and more when the node holds part of a large list |
| One list of peer entries that every workload node takes whole, with no groups | Every node holds the address and key of every node, and a change of a key reaches every node |
| A list of peer ids in each node's own branch | A node that gains its first placement in a space of 1,000 hosts is one leaf today. It would be an edit of 1,000 node branches. The tree is keyed by what a fact is about and not by the node that receives it |

## Verification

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

## The projection tree as a local concern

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
  derived from the tree. A frame states its block number (`block_seq`). The
  open question on a standby that checks the root during an upgrade goes.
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
| `datamodel/projections/node_projection_tree.dm` | The `scope` leaf is gone, and the header states that the tree has no hashes |
| `datamodel/block/block.dm` | The head of core is a `StreamHead`, with no node state root |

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

## Memory at 100,000 nodes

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

## Bodies behind handles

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

## Scheduler work in the mutation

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

## Open questions

- Does `assigned` carry the pinned deployment version in full, or a reference
  that the node fetches once?
- Does the assignment leaf carry the write metadata of the instance? Raised
  by the user on 2026-11-30, so that a node can check the author's signature
  (see
  [Write metadata in the assignment](entity-state-trees.md#write-metadata-in-the-assignment)).
  The `DeploymentRecord` of the leaf holds the `WriteMetadata` of the
  deployment version. The instance has no metadata in the leaf. Since
  2026-12-03 a node does not check the author's signature from a leaf
  (see [What the author signs](event-log-storage.md#what-the-author-signs)), so that reason goes.
- Is `live` one list for a node or one element for each deployment?
- Does a stopped deployment keep a stopped instance on its node, with its
  route, so that the instance retains the volume and the `live` leaf goes?
  Stopped would then be a state an instance can leave again, and an instance
  on a lost node would be finalised. Deferred on 2026-11-28. Not worked
  through: routes to stopped placements in every taker's map, the deployment
  version a stopped instance pins when the deployment is edited, and volumes
  that belong to a deployment and not to an instance.
- Does a frame keep a hash of each changed subtree of the node as a guard
  against a fault, and does a reconnect compare subtree hashes (see
  [The projection tree as a local concern](#the-projection-tree-as-a-local-concern))?
- Is the membership of `peers.by_ingress` right as built: the hosts and the
  publishers of a deployment, while it has a publisher?
- Does a worker that starts from its stored tree check the scope leaf against
  anything, or is the root it was stored with enough?
- For the partial direction only (see [Verification](#verification)): does a
  node check its scope against the rules, or only that it received every path
  its scope leaf lists? What refreshes the root of a worker that receives no
  update, so that it can tell a quiet cluster from a leader that withholds?
