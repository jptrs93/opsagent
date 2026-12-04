# Primary replication, failover, and the acceptance rule

This note records the plan for running more than one primary: a leader and a
hot standby for each shard, an elector outside the shard that names the
leader, and a control stream in the write log that records who may write from
which point. It also records the earlier design, in which the writer nodes ran
Raft among themselves, and why it was set aside.

This note extends the write contract in
[../engineering/api.md](../engineering/api.md), the trust design in
[user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md),
the log design in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md),
and the storage design in [event-log-storage.md](event-log-storage.md).

## Status

Nothing in this note is implemented. A block of the log built on 2026-12-02
holds an `epoch`, which is fixed at 1 (`pq.Epoch`): there is no elector and
no control stream. The note records a discussion held on
2026-11-26 and 2026-11-27. On 2026-11-27 the plan changed from Raft among the
writer nodes to a pair of data nodes with a separate elector. The details of
that plan have not all been examined.

| Topic | Section | Standing |
|---|---|---|
| Writer nodes are assumed honest | [Assumptions](#assumptions) | Agreed |
| A shard is a leader and a hot standby, and an elector outside the shard names the leader | [Shard and elector](#shard-and-elector) | Plan |
| The acceptance rule is a control stream in the log, signed by the elector or the cluster admin | [Control stream](#control-stream) | Plan |
| Only the leader signs blocks | [Proof](#proof) | Plan |
| Replication to the standby is asynchronous, and a failover may lose the last blocks | [Replication modes](#replication-modes) | Plan |
| The leader withholds publication until the standby replies, and continues alone after a timeout | [Replication modes](#replication-modes) | Preferred in the discussion |
| A durable mode in which a write needs the standby | [Replication modes](#replication-modes) | Later addition |
| A lease from the elector bounds a leader that was replaced | [Fencing](#fencing) | Deferred; not in the first iteration |
| A pool of spares, and the elector signs a spare in as the new standby | [Spares](#spares) | Preferred in the discussion |
| A worker connects to the leader and to the standby | [Worker connections](#worker-connections) | Preferred in the discussion |
| Sparse proofs | [Sparse proofs](#sparse-proofs) | Agreed |
| A verifier node holds the full stream and checks it for the workers behind it. A proof for a holder of partial state is no longer the base case | [Proof for a holder of partial state](#proof-for-a-holder-of-partial-state) | Stated by the user 2026-12-02. Not built |
| Unsealing follows accepted state; no threshold cryptography | [Secrets](#secrets) | Agreed |
| Raft among the writer nodes | [Earlier design](#earlier-design-raft-among-the-writer-nodes) | Set aside on 2026-11-27 |
| Workers as voters beside a pair of data nodes | [Options set aside](#options-set-aside) | Set aside |

The statements about other systems and about hosting providers are from
memory or from a web search on 2026-11-26 and 2026-11-27. They were not
checked against primary sources unless a source is listed. The probabilities
and timings are estimates.

## Problem

A cluster has one primary. Its state is a SQLite database. At the time of
the plan Litestream copied that database to a bucket. Since v0.0.641 the
primary uploads the blocks of its write log
([backup.md](../engineering/backup.md)). Three changes are wanted, in an order that
can be built step by step.

- A custom event log replaces SQLite and Litestream. The backup protocol is
  the stream of events.
- A hot standby consumes the log and can take over.
- A managed service runs many tenants on many pairs of primaries.

## Assumptions

Writer nodes are honest. A writer node can crash or be cut off. It does not
sign two conflicting writes on purpose.

Two hazards follow from having more than one copy of the log.

| Hazard | Description |
|---|---|
| Lost tail | The node that takes over lacks the last writes of the node that failed |
| Split brain | The old leader is alive, is cut off, and keeps accepting writes |

## Shard and elector

| Role | Holds the log | Behaviour |
|---|---|---|
| Leader | Yes | Validates and writes blocks, signs them, publishes to workers, and sends blocks to the standby |
| Standby | Yes | Receives blocks from the leader and applies them. It is ready to lead |
| Elector | No | Decides which node leads and signs that decision. It holds one small record for each shard |
| Spare | No, until it is signed in | Becomes the standby of a shard that lost a node |
| Remote copy | Yes, with a lag | A copy at a second site, promoted by the operator |

A shard is one leader and one standby. One elector serves many shards. The
elector is one process at first and a small replicated group later (see
[Elector](#elector)).

With a leader A, a standby B, and an elector C, the shard survives the loss of
any one node.

| Event | Result |
|---|---|
| A fails | C signs B as the leader. B continues from its own head |
| B fails | A continues. C signs a spare in as the new standby |
| C fails | A and B continue. No change of leader is possible until C returns |

### Against three voters

| | A pair and an elector | Three Raft voters |
|---|---|---|
| Copies of the data | Two | Three |
| After one failure | One copy until a spare has caught up | Two copies |
| A slow replica | Delays publication until the timeout | The other follower answers |
| Machines for many shards | Two for each shard, and one elector for all | Three for each group |
| Replication path | Written in this codebase | A library |
| Elections | In the elector only | In every group |

The writer node needs no election and no vote counting. It still needs log
matching, truncation of a discarded tail, catch-up, and rejoining.

## Acceptance rule

The log states who may write. The statement is a stream of its own, the
control stream.

### Control stream

The control stream is a stream of a tenant's log with its own signing rule. An
entry is valid only with the signature of the elector or of the cluster admin.
The leader cannot add to it. Every worker receives it in its projection.

| Field | Meaning |
|---|---|
| Epoch | The sequence of the control stream. It rises by one with each entry |
| Previous hash | The hash of the entry before, so a holder can check that it has every change |
| Leader | The node that may sign blocks in this epoch |
| Fork point | The block number of the tenant and the head hashes from which the leader continues |
| Standby | The node that receives blocks in this epoch |
| Signature | The elector's, or the admin's for a manual change |

A change of leader is the entry "this node is the leader, resuming from
block N". An entry that names a new standby and keeps the leader is the
sign-in of a spare.

### Validity of a block

- A block carries the epoch it was written in.
- A block is valid when the leader named for its epoch signed it, and its
  block number is not after the fork point of the next entry.
- An entry voids every block of an earlier epoch after its fork point.
- Order is by epoch first and block number second.
- The first block of an epoch refers to the control entry, so a replay of the
  whole chain meets the change of leader in order.
- A fork point is never before the fork point of the entry before it.

A worker checks the signatures and the epochs. It cannot check the head hash,
because it does not hold the chain. The old leader, the standby, and the
remote copy check it.

### Evidence

A control entry proves itself. It does not matter which path delivers it.

- The new leader sends it to every worker in the projection.
- The elector sends it to the nodes it can reach.
- Any node or worker that holds it can present it to the old leader.

The old leader, on seeing the entry:

1. Stops accepting writes.
2. Removes from its log the blocks past the fork point and keeps them aside
   for inspection. It deletes and replays the state of the tenants they
   touched (see [State store](event-log-storage.md#state-store)).
3. Catches up from the new leader.
4. Becomes the standby or a spare, as the elector signs.

A worker that is ahead of the fork point takes a fresh projection from the new
leader. A projection is full state, so nothing else is undone. A worker stores
the highest epoch it has seen, so a restart does not return it to the old
leader.

The entry corrects a fork. It does not prevent one. A worker or a client that
reaches only the old leader cannot know of the change (see
[Fencing](#fencing)).

### Fork point for each tenant

Leadership belongs to the shard. A block number belongs to a tenant, and a
write block has no number of its own (see
[Numbers](event-log-storage.md#numbers)). The proposal
is that the elector signs one record over the heads of every tenant of the
shard, and each tenant's control stream gets its entry with a path to that
signature.

The entry "this tenant is served by this leader from block N" is also the
way a tenant moves from one shard to another.

### Manual change

The cluster admin or the recovery key signs a control entry in place of the
elector. A manual promotion and an automatic one are the same entry with a
different signer. A cluster with no elector uses only this.

## Replication modes

The leader sends each block to the standby after its own sync returns, so the
log of the standby is a prefix of what the leader has written durably. The
modes differ in what the leader waits for.

| Mode | The leader waits for | A failover can lose |
|---|---|---|
| Asynchronous | Nothing | The blocks the standby had not received |
| Withheld publication | A reply from the standby on the connection, before it publishes the block to workers and answers the client. It continues alone after a timeout | Blocks that were never published. Published blocks only when the leader was already running alone |
| Durable | The standby, or a control entry that names no standby | Nothing |

- The reply in the second mode is on the connection only. It is not signed and
  not written to the log.
- The second mode costs about a millisecond for a standby in the same site.
  MySQL semi-synchronous replication works this way.
- The durable mode is a later addition. It uses the same reply. The difference
  is two policies.

| Decision | Available | Durable |
|---|---|---|
| The leader gets no reply from the standby | It continues alone after a timeout | It continues only after the elector records that the shard has no standby |
| The elector finds the leader gone and cannot confirm that the standby is current | It promotes the standby | It waits for an operator |

### Why loss is acceptable

- The standby is in the same site. A write takes a few milliseconds and
  reaches the standby tens of milliseconds later.
- A cluster makes a few thousand writes to desired state in a day. Status
  writes are reported again and do not count. Unreplicated data therefore
  exists for well under 1% of the time.
- A lost block matters to a worker only when the worker received it before the
  crash.
- The purpose of a hot standby is a short recovery time. A copy that loses
  nothing is the durable mode.

This reasoning covers a crash. It does not cover a leader that is alive and
was replaced.

## Fencing

The elector cannot tell a leader that is down from a leader it cannot reach.
A leader that is alive and replaced keeps accepting writes until it learns of
the change, and every one of those writes is void. The loss is then not a
block or two.

The first iteration has no fencing. It relies on the control entry reaching
the old leader as [Evidence](#evidence).

- A leader that the new leader, the elector, or any informed worker can reach
  steps down within seconds.
- A leader that is cut off from all of them, together with some workers and
  clients, keeps accepting their writes for as long as it is cut off. Those
  writes are void.

A lease from the elector was proposed as the bound and is deferred.

- The leader renews a lease with the elector about once a second.
- A leader that cannot renew for a few seconds stops accepting writes.
- The elector promotes the standby only after the lease has run out.
- The lease depends on the rate of two clocks over a few seconds. It does not
  need synchronised clocks.

## Effects of a lost tail

| Effect | Handling |
|---|---|
| A worker applied a void block | It takes a fresh projection from the new leader |
| The new leader would reuse an id that a void block allocated | Id allocation skips ahead at a change of leader. Volumes and chunk records are keyed by id |
| A revocation was in a void block | An eviction or a removal of access is undone without notice. Withheld publication covers the crash case, and it is the strongest reason for that mode |
| A client was told that a write succeeded | The same |
| A session, an enrol link, or a certificate came from a void block | It is orphaned |
| The remote copy followed the old leader and is ahead of the new one | It truncates to the fork point. The elector could promote the copy that is furthest ahead |
| The old leader returns | See [Evidence](#evidence) |

## Proof

A block is accepted when the leader of its epoch signed it. A verifier checks
the leader's signature and the control entry that names that leader.

| Rule | Statement |
|---|---|
| The signature covers the head | The leader signs once for one tenant block: the tenant, the epoch, the block number, the `write_seq` and the head hash of each of the tenant's streams, and the projection root (see [Two roots](node-projection-tree.md#two-roots)). One signature covers every event before it. The leader signs each tenant block separately. One signature for a write block, over a Merkle root of these tuples with a path stored for each tenant, was discussed and set aside |
| The proof is beside the log | The leader signs the hash of an event, so the signature cannot be inside that event |
| A control entry is positional | It applies from its fork point |
| Among conflicting branches the higher epoch wins | A leader that sees a higher epoch stops |
| A new verifier needs a starting point | The key of a retired leader can sign an old branch. A verifier that follows the control stream is not affected. A new verifier starts from a state hash that a trusted party signed (see [Who vouches](write-log-state-hash-and-protocol-version.md#who-vouches)) |

The types that carry these values are in
[Model](event-log-storage.md#model).

### Two signatures

| Signature | Place | Covers |
|---|---|---|
| The author's | On a mutation, inside the event | The entity document the author wrote |
| The leader's | Beside a tenant block | The heads of the tenant's streams after that block, and the projection root |

The author does not sign the whole write. The author never saw the block
number, the assigned ids, or the events the scheduler added to the same
block.

The standby does not sign. A signature from the standby on each block, as a
second acceptor, is a possible later addition for the durable mode.

### Sparse proofs

The leader signs a head for every block. Stored signatures are kept at
intervals, because a signature covers everything before it.

| Kept | Reason |
|---|---|
| The latest signature | It covers the live tail |
| The signature at the end of each compacted file | A file verifies without the files after it |
| The last signature of each epoch | A new leader does not vouch for what the old leader wrote |

A record is verified by recomputing its stream's chain from a stored hash to
the next kept signature. A consumer of the stream receives each batch with the
signature for its head. A signature is about 100 bytes, so a log that carries
writes at human rate can keep every one.

### Proof for a holder of partial state

A holder of a full stream proves anything from the chain. A worker holds only
its own entities and cannot follow the chain. A worker trusts the leader it is
connected to, checked against the control stream. A separate proof matters
when a node that distributes state is not the leader.

The chosen proof is the projection root. The leader signs the root of one tree
of the items workers use. A worker receives the tree pruned to its scope and
checks it against the signed root. The design is in
[node-projection-tree.md](node-projection-tree.md). The options discussed
before it are in
[Proofs for partial state](write-log-state-hash-and-protocol-version.md#proofs-for-partial-state).

Stated by the user on 2026-12-02: a proof for a holder of partial state is no
longer the base case. A verifier node holds the full stream, checks it, and
serves the workers behind it. A verifier compares the state root of core that
it built with the one the leader signed. The projection root leaves the
signed value, because the projection tree is built by the node that
distributes it (see
[The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern)).
The rows of the tables above that name the projection root predate this. A
verifier on a machine of the tenant is a second party that replays, beside
the standby. It signs nothing.
See
[Verifier nodes](user-signed-mutations-and-two-key-secrets.md#verifier-nodes)
and
[Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification).

## Elector

- The elector holds, for each shard, the latest control entry. It holds no
  tenant data.
- It decides from its own probes. Reports from workers of
  which nodes they can reach are a possible later input. They would let the
  elector tell a leader that is down from a leader that only the elector
  cannot reach.
- It is one process at first. With one elector, a failure of the elector
  leaves the shard running and unable to change its leader.
- A replicated elector is a small group that agrees on each record before it
  signs. Its state is small, so Raft or an etcd cluster fits. The sketch in
  `testexamples/raftsketch` shows how `etcd-io/raft` is embedded.
- The keys that may sign the control stream are named by the cluster admin.

The elector joins the trusted set for rollback. Its key can void recent writes
by naming a node that is behind. It cannot author content.

### Spares

- A pool of spares serves every shard.
- When a shard loses a node, the elector signs a spare in as the standby. The
  spare catches up from the compacted files and the stream.
- The shard has one copy for the few minutes this takes.
- A node that returns after it was replaced joins the pool.

## Interfaces

### Stream

One stream carries a snapshot at N and the blocks after N. It serves every
consumer.

- The standby.
- The backup to a bucket.
- The remote copy.
- A spare that is catching up.
- A witness or an export.
- A verifier node, which checks every write of the core stream and builds
  the state itself (see
  [Verifier nodes](user-signed-mutations-and-two-key-secrets.md#verifier-nodes)).
  Added on 2026-12-02.

A consumer reads from the leader or from another consumer. One format serves
all of them, and the
[state hash](write-log-state-hash-and-protocol-version.md#state-hash) verifies
each in the same way.

### Progress reports

A consumer reports its position on the stream connection. A shard has no
single number, so the proposal is that a consumer sends the block number it
holds for each tenant when it connects, and acknowledges blocks by a counter
local to the connection. The
server holds the value in memory and shows it through a status endpoint. It is
not written to the log: it changes with every block, and it describes a
consumer and not the cluster. The reply that withheld publication waits for is
this report from the standby.

The heartbeat of the stream carries the head of the server. The consumer keeps
the last head it heard and the time, so it can show its last known lag after
the server is lost.

### Worker connections

A worker holds a connection to the leader and a connection to the standby.

- The projection and the statuses use the leader's connection. The standby's
  connection carries control entries and keepalives.
- At a change of leader the worker already has an authenticated connection to
  the new leader.
- A worker that is still connected to a replaced leader hears the control
  entry from the standby.
- A control entry names the leader and the standby, so a worker learns of a
  new standby from the stream. DNS serves enrolment, and a worker that was
  offline through several changes.
- With edge proxies or distributor nodes, a worker connects to those, and each
  of them holds the two connections.
- Stated by the user on 2026-12-02 as the base case with distributors: a
  worker reads its projection from a distributor and writes its statuses to
  the leader on a connection of its own. The leader sends the status
  watermark at the start of that connection, so a new leader that lost the
  last blocks is sent the statuses it lacks. See
  [Streams of a worker](user-signed-mutations-and-two-key-secrets.md#streams-of-a-worker).

### Read-only service

The standby and the remote copy can serve reads.

- A node answers with its role, the leader it knows of, and the block number
  it has reached.
- A node that is behind the block a worker last saw waits until it has
  applied that block before it serves the worker.
- An existing session works, because sessions are replicated state. A sign-in
  is a write and does not, unless the node issues a read-only session.
- A browser does not retry across DNS answers by role. A proxy or an edge
  service handles this.

## Aggregates with other rules

One ordered log has one order of acceptance. A different rule therefore means
a different stream, or no log.

| State | Rule | Form |
|---|---|---|
| Desired and observed state | The leader's signature | The tenant's blocks |
| Who leads | The elector's or the admin's signature | The control stream |
| Read-only session | The signature of the node that issued it | A short-lived signed token with no log. Revocation stays in the tenant's blocks |

Statuses stay in the tenant's one order of writes, as a stream that is pruned
on its own (see [Streams](event-log-storage.md#streams)). A signed stream for
each worker outside that order was proposed and remains a later option.

## Secrets

The primary's half of a secret
([Two-key secrets](user-signed-mutations-and-two-key-secrets.md#two-key-secrets))
follows accepted state.

- The leader holds the primary's key and can remove the outer layer alone.
- A node unseals only what accepted state permits. A worker may fetch a secret
  because an instance on it pins that secret, and that placement is
  an accepted write.
- The standby holds the key in advance. The elector holds no secrets, so an
  automatic promotion cannot hand the key over. A spare receives the key when
  it is signed in.
- The remote copy does not need the key until it is promoted.
- Threshold decryption across the writer nodes is not used. The outer layer
  alone opens nothing, and the case it covers is outside the honest-node
  assumption.

## Layout for a managed service

### Tenants

A co-tenant binary hosts many tenants. Each tenant has its own log files. A
shard hosts many tenants, and a change of leader covers all of them.

### Failure domains

- The leader and the standby of a shard are in different buildings of one
  site. Every write stays inside the site.
- A replicated elector has three members in three buildings.
- The remote copy is at a second site, fed by the stream and promoted by the
  operator. The loss of the whole site means no writes until then, and the
  copy may lack the last blocks.
- Capacity grows by adding shards.
- A control-plane outage does not stop workloads. A worker runs from its
  cached assignments and cached secrets while the primaries are unreachable
  (`engine.md`, `secrets.md`).

An earlier working plan placed three Raft voters in three buildings of one
site. The placement of the pair, the spares, and the elector has not been
discussed again beyond the points above.

### Hosting

Bare metal reduces the risk that is shared across zones. A running dedicated
server does not depend on a provider's cloud control plane. Power, cooling,
and the provider's network remain shared, and only a second provider covers a
network fault of the provider.

OVH is the preferred provider for cost. The following was found on
2026-11-26.

- The Paris region has three availability zones, about 30 km apart, with one
  data centre each. Dedicated servers of the Scale and High Grade ranges are
  offered there.
- The other OVH locations are single sites. The fire at Strasbourg in 2021
  affected every building of that site.
- In Canada, OVH has a site at Beauharnois and a newer site in the Toronto
  region. No OVH site in Vancouver was found.
- Directories of data centres describe Beauharnois as eight buildings. OVH
  does not state the number, and it is not confirmed that a customer can
  choose the building of a server.
- OVH US is a separate company, a subsidiary of OVH Group, under United
  States jurisdiction. It has two sites, Vint Hill in Virginia and Hillsboro
  in Oregon, each one availability zone. A directory lists a second building
  at Vint Hill as planned for 2027. The two sites are too far apart for
  synchronous writes. A separate account is expected.
- Sydney has three data centres, in facilities leased from other operators.
  Which site a server lands in, the distance between the sites, and whether
  Sydney counts as one zone were not confirmed. The nearest other OVH site is
  Singapore.

## Incremental path

1. The custom log, with the stream as the backup.
2. A leader, a standby on the stream, and the control stream. The admin signs
   a promotion. This step already needs the epoch, the fork point, and the
   handling of a discarded tail.
3. Withheld publication.
4. The elector as one process, with the spares.
5. A replicated elector, and the durable mode. The lease is added when the
   window of a leader that is cut off needs a bound.

The replication path is written in this codebase and has no library behind
it. The control stream rules and the truncation and rejoining of an old
leader are checked with a model checker before step 4.

## Earlier design: Raft among the writer nodes

Until 2026-11-27 the plan was that the writer nodes ran Raft among themselves
in every mode, with `etcd-io/raft` embedded.

| Part | Earlier design |
|---|---|
| Acceptance rule | A list of signers in the log: "A only", "A and B", or "2 of A, B, C", changed by an accepted write or an admin override |
| Proof | A quorum of signatures on a head, valid only when the last entry was written in the signing term |
| Leader | Chosen by the voters. No durable record named it |
| A failed voter | Replaced by a spare that received the log and did not vote |
| Layout | Three voters in three buildings of one site, and a remote read-only copy |

It was set aside for four reasons.

- A group needs three copies of the data. `etcd-io/raft` has no voter without
  a log.
- Every shard runs its own elections. One elector serves every shard.
- The writer node carries the consensus library, the quorum signatures, and
  the commit rule of Raft.
- A leader with a hot standby, and a possible loss of the last blocks, is
  acceptable to most clusters.

What carries over:

- The acceptance rule as state in the log. It became the control stream.
- The fork at a named point. It became the fork point of a control entry.
- The stream as the backup protocol.
- Sparse proofs.

A protocol without a leader was also discussed and is not simpler. A rule of
"sign the first write seen" deadlocks when each node signs its own write, and
the safe way to change a signature is the first phase of Paxos. No
deterministic protocol guarantees both safety and progress when messages can
be delayed and a node can crash.

## Options set aside

| Option | Description | Reason |
|---|---|---|
| Raft among the writer nodes | See [Earlier design](#earlier-design-raft-among-the-writer-nodes) | The same |
| A pair of data nodes with workers as voters | The standby is promoted by a majority of delegated voters among the workers | A dedicated elector is simpler to reason about and serves many shards |
| A signature from the standby on every block | A write needs both nodes before it exists | It is the durable mode. It is not the base design |
| A protocol without a leader | Each node signs and shares writes | See [Earlier design](#earlier-design-raft-among-the-writer-nodes) |
| A Byzantine protocol such as HotStuff | A quorum of more than two thirds signs each block | It needs four nodes to survive one fault. It gives little when one operator runs every node |
| Threshold decryption of the primary's key | No single writer node can unseal | See [Secrets](#secrets) |
| A hierarchy of quorums, or five nodes | More nodes for more uptime | Capacity grows by adding shards |
| Rust for the consensus layer | `tikv/raft-rs` is a port of `etcd-io/raft`, and `openraft` is newer | The backend is Go |

## Prior art

- **Vertical Paxos.** Primary-backup replication with a separate
  configuration master that names the leader and the set of replicas. The
  master is itself replicated.
- **MySQL semi-synchronous replication.** The primary waits for one replica to
  receive a transaction and falls back to asynchronous replication after a
  timeout.
- **Kafka and Patroni.** A set of in-sync replicas with a controller, and a
  PostgreSQL primary with a standby and a lock in an external store. These are
  from memory.
- **Tailscale.** Its control plane moved from etcd to SQLite with Litestream
  in 2022. That is a move away from an external database, and to no consensus
  at all. A control plane can run on one node and a streamed backup, because
  the data plane works without it.

## Open questions

- When is the lease added, and what are its durations?
- Who holds the manual override in the managed service: the operator's key,
  the customer's admin key, or both?
- How does the elector sign for many tenants at one change of leader?
- By how much does id allocation skip at a change of leader?
- Does the elector promote the standby or the copy that is furthest ahead?
- How long does the leader wait for the standby before it continues alone?
- Does the standby or the remote copy unseal secrets while it only serves
  reads?
- Are reports from workers an input to the elector?

## Sources

- [Vertical Paxos and Primary-Backup Replication (Microsoft Research)](https://www.microsoft.com/en-us/research/publication/vertical-paxos-and-primary-backup-replication/)
- [Murat Demirbas: Vertical Paxos and Primary-Backup Replication](https://muratbuffalo.blogspot.com/2022/12/vertical-paxos-and-primary-backup.html)
- [Tailscale: A database for 2022](https://tailscale.com/blog/database-for-2022)
- [Tailscale: An unlikely database migration](https://tailscale.com/blog/an-unlikely-database-migration)
- [OVHcloud: Paris 3-AZ region announcement](https://corporate.ovhcloud.com/en/newsroom/news/3az-paris-2024/)
- [OVHcloud: regionalisation and availability zones](https://www.ovhcloud.com/en/about-us/global-infrastructure/expansion-regions-az/)
- [OVHcloud: bare metal 3-AZ resilience](https://www.ovhcloud.com/en/bare-metal/uc-3-az-resilience/)
- [OVHcloud: dedicated servers hosted in Canada](https://www.ovhcloud.com/en/bare-metal/dedicated-server-canada/)
- [OVHcloud: Toronto data centre](https://www.ovhcloud.com/en-ca/lp/new-toronto-datacenter/)
- [Baxtel: OVH Beauharnois campus](https://baxtel.com/data-center/ovh-beauharnois-quebec-bhs)
- [OVHcloud US: infrastructure locations](https://us.ovhcloud.com/about/global-infrastructure/locations/)
- [OVHcloud US: CLOUD Act FAQ](https://us.ovhcloud.com/resources/faqs/cloud-act)
- [Baxtel: OVH Vint Hill campus](https://baxtel.com/campus/ovh-us-east-vint-hill-campus)
- [OVHcloud: new Sydney data centre](https://corporate.ovhcloud.com/en/newsroom/new-datacentre-sydney/)
- [NEXTDC: OVHcloud doubles Australian capacity](https://www.nextdc.com/news/rapid-expansion-ovhcloud-doubles-australian-server-capacity-opening-new-data-center-nextdc)
