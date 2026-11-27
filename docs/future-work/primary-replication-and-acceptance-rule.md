# Primary replication, failover, and the acceptance rule

This note records a discussion about running more than one primary: a warm
standby, automatic failover, and several writer nodes for a managed service.
Its central idea is that the write log states which signatures make a write
accepted, and that this rule is itself changed by an accepted write.

This note extends the write contract in
[../engineering/api.md](../engineering/api.md), the trust design in
[user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md),
and the log design in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md).

## Status

Nothing in this note is implemented. No decision has been made to build it.
The note records a discussion held on 2026-11-26. Most of it is discussion and
not an accepted plan.

| Topic | Section | Standing |
|---|---|---|
| Writer nodes are assumed honest | [Assumptions](#assumptions) | Agreed |
| The acceptance rule is state in the log | [Acceptance rule](#acceptance-rule) | Preferred in the discussion |
| Signatures are required before a write exists; there is no separate acknowledgement | [Signatures before acceptance](#signatures-before-acceptance) | Agreed |
| Raft supplies the behaviour of writer nodes | [Writer behaviour](#writer-behaviour) | Preferred in the discussion |
| `etcd-io/raft`, used in every mode including one node | [Writer behaviour](#writer-behaviour) | Proposed |
| Two interfaces: the Raft transport and a committed stream | [Interfaces](#interfaces) | Proposed |
| Read-only sessions under their own rule. Observed state under its own rule was proposed, and statuses were then kept in the tenant's order of writes | [Aggregates with other rules](#aggregates-with-other-rules) | Proposed |
| A spare that replaces a failed voter | [Replacing a failed voter](#replacing-a-failed-voter) | Proposed |
| Sparse proofs | [Sparse proofs](#sparse-proofs) | Agreed |
| Unsealing follows accepted state; no threshold cryptography | [Secrets](#secrets) | Agreed |
| Three voters in three buildings of one site, a remote read-only copy | [Layout for a managed service](#layout-for-a-managed-service) | Accepted as the working plan |
| Workers as voters beside a pair of data nodes | [Options set aside](#options-set-aside) | Set aside |

The statements about other systems, about `etcd-io/raft`, and about hosting
providers are from memory or from a web search on 2026-11-26. They were not
checked against primary sources unless a source is listed.

## Problem

A cluster has one primary. Its state is a SQLite database, and Litestream
copies that database to a bucket. Three changes are wanted, in an order that
can be built step by step.

- A custom event log replaces SQLite and Litestream. The backup protocol is
  the stream of events.
- A warm standby consumes the log and can take over.
- A managed service runs several primaries for many tenants.

## Assumptions

Writer nodes are honest. A writer node can crash or be cut off. It does not
sign two conflicting writes.

Two hazards follow from having more than one copy of the log.

| Hazard | Description |
|---|---|
| Lost tail | The node that takes over lacks the last writes of the node that failed |
| Split brain | The old writer is alive, is cut off, and keeps accepting writes |

## Acceptance rule

### The rule as state

The log states which signatures make a write accepted. The rule has two
parts.

| Part | States |
|---|---|
| Write acceptance | Whose signatures a write needs |
| Rule change | Who may change the rule: the signers the current rule names, and the cluster admin or the recovery key |

| Rule | Tail loss when a node fails | When a node is down |
|---|---|---|
| A only | Accepted | The admin changes the rule to B |
| A and B | None | Writes stop until the admin changes the rule to the surviving node |
| 2 of A, B, C | None | Writes continue |

A verifier checks a write with the log alone. The rule joins three things that
were separate: the primary's
[acceptance signature](user-signed-mutations-and-two-key-secrets.md#acceptance-signature),
the promotion of a standby, and the configuration of the consensus group. It
is the same kind of record as the
[protocol version](write-log-state-hash-and-protocol-version.md#protocol-version).

### Validity and agreement

The rule states what a valid proof is. It does not prevent two conflicting
writes at one sequence from each collecting enough signatures. The behaviour
of the signers prevents that: each signs at most one value for a position.

- With honest nodes, two majorities share a node, and that node signs one
  value. The rule "2 of A, B, C" is safe.
- With one malicious node, "2 of A, B, C" is not safe. The shared node can
  sign both values.
- A fork needs a node to sign twice. The two signatures are proof of which
  node did it.

### Signatures before acceptance

A write does not exist until it has the signatures its rule requires. There is
no separate acknowledgement step and no state in which a write is stored but
not confirmed.

- A signer stores the write durably before it signs.
- Nothing is published, to a user or to a worker, before the proof is
  complete.
- No mode degrades automatically. Under "A and B" a failure of B stops writes
  until the rule is changed.

### Proof

| Rule | Statement |
|---|---|
| The signature covers the head | A signer signs, for one tenant block, the tenant, the term, the sequence, and the head hash of each of the tenant's streams. One signature covers every event before it. A signer signs once for a block, over a Merkle root of these tuples, and each tenant stores the signature with its path to the root |
| The proof is beside the log | The signers sign the hash of an event, so the proof cannot be inside that event. Different valid sets of signers would also give different bytes |
| The last entry is from the signing term | A quorum of signatures on a head is a proof only when the last entry of that head was written in the term the signatures name. An older entry stored on a majority can still be replaced. This is the commit rule of Raft |
| A rule change is positional | A change is accepted under the old rule and applies from the next sequence |
| Every acceptance carries a term | Among conflicting branches the higher term wins. A signer that sees a higher term stops |
| A new verifier needs a starting point | The key of a retired signer can sign an old branch. A verifier that follows the log is not affected. A new verifier starts from a state hash that a trusted party signed (see [Who vouches](write-log-state-hash-and-protocol-version.md#who-vouches)) |

In a quorum rule the log never names a leader. A change of leader shows only
as a new term in the signatures, and there is no promotion event. In the rule
"A only" the rule names the single signer, and a promotion is a rule change.

The types that carry these values are in
[Model](event-log-storage.md#model).

### Two signatures

| Signature | Place | Covers |
|---|---|---|
| The author's | On a mutation, inside the event | The entity document the author wrote |
| The acceptors' | Beside a tenant block | The heads of the tenant's streams after that block |

The author does not sign the whole event. The author never saw the sequence,
the assigned ids, or the mutations the scheduler added to the same event.

### Sparse proofs

Signers sign a head for every block. Stored proofs are kept at intervals,
because a proof covers everything before it.

| Kept | Reason |
|---|---|
| The latest proof | It covers the live tail |
| The proof at the end of each compacted file | A file verifies without the files after it |
| The proof at each rule change, signed under the old rule | New signers do not vouch for what the old signers accepted |

A record is verified by recomputing its stream's chain from a stored hash to
the next kept proof. A consumer of the committed stream receives each batch
with the proof for its head.

Dropping the proofs between loses which nodes signed each block, and the
evidence of a double signature. It does not lose validity. A proof is about
150 bytes, so a log that carries writes at human rate can keep every proof.

### Proof for a holder of partial state

A holder of a full stream proves anything from the chain. A worker holds only
its own entities and cannot follow the chain. A worker trusts the acceptor it
is connected to, as it does today. A separate proof matters when a node that
distributes state is not an acceptor, such as a read-only replica, or when a
quorum rule makes acceptance worth more than one node's word. The options are
in
[Proofs for partial state](write-log-state-hash-and-protocol-version.md#proofs-for-partial-state).

### Admin override

The cluster admin or the recovery key can change the rule without the signers
the current rule names. This is the only way out when those signers are lost.
It forks the log by design.

- The override names the head it builds on. That head is the fork point.
- The old writer discards its events after the fork point.
- Under "A only" the discarded events may already be published. A worker that
  applied them resynchronises from a snapshot.
- The new branch would reuse the ids of the discarded events. Id allocation
  skips ahead at an override.

### Acceptor groups

In a managed service many tenants share one group of writer nodes. A rule that
lists node keys in each tenant's log needs a write in every log when a node is
replaced.

- A tenant's rule names an acceptor group.
- The group has its own membership chain.
- A verifier follows the tenant's log and the membership chain of its group.

## Writer behaviour

### Raft

Raft supplies the behaviour that keeps two valid proofs from existing. Nodes
do not compete for each sequence. They agree on one leader for a term, and
only the leader proposes.

| Node | Behaviour |
|---|---|
| Any node | Takes a write and forwards it to the leader |
| The leader | Validates the write against its state, builds the resulting event, appends it, and sends it to the others |
| A follower | Accepts an entry only from a leader whose term is at least its own, and only when the entry fits the end of its log. It stores, then signs |
| A voter | Votes once in a term, and only for a candidate whose log is at least as complete as its own |

Raft is the replicated log only. The state machine stays in this codebase: the
library hands over entries in order once they are committed, and the fold
applies them. The single-writer `Commit` model stays as it is, because one
leader validates every write against one state.

| Library | Provides | The application supplies |
|---|---|---|
| `etcd-io/raft` | The algorithm as a state machine | Log storage, transport, and the apply step |
| `hashicorp/raft` | The algorithm, a transport, and snapshot handling | A store and a state machine behind its interfaces |

`etcd-io/raft` is proposed. The log files and the transport are supplied by the
application, and those are the two places the custom parts go. The signatures
are added in the transport: a follower signs when it answers an append. The
library opens no connections and has no port. It hands the application
messages addressed to node ids, and the application sends them, here over the
existing mutually authenticated cluster listener. The
library is embedded and its core is not modified.

### Rules as Raft configurations

| Rule | Raft configuration |
|---|---|
| A only | One voter. The standby is a consumer of the committed stream |
| A and B | Two voters. Any failure stops writes |
| 2 of A, B, C | Three voters |

Raft stores its set of voters as entries in its log. The admin override is a
forced change of that set.

### One path

Raft runs in every mode, including a single node. A group with one voter
commits when the local write is durable, with no network step. "A only" is
therefore a configuration and not a second write path. The steps are the same
in every mode: validate under the write lock, propose, wait for the commit,
apply, publish. The proof uses the same code with a quorum of one.

### Leadership

A leader has no fixed lifetime. It leads until another node stops hearing its
heartbeats for a randomised timeout, takes a higher term, and wins a majority.

- The old leader learns of the higher term at its next contact and steps
  down.
- Until then it cannot commit. Followers that voted in the higher term refuse
  its entries, and its signatures name the old term.
- Timing affects availability only. It does not affect safety.

`etcd-io/raft` keeps two kinds of state.

| Kind | Fields | Persisted |
|---|---|---|
| Hard state | The current term, the vote of this node in that term, the commit index | Yes |
| Soft state | The current leader, the role of this node | No |

No durable record names the leader. The library also offers check quorum (a
leader that cannot reach a majority steps down), pre-vote (a node that was cut
off cannot force an election when it returns), and leadership transfer.

A read needs care. A stale leader can answer from old state unless it confirms
its leadership with a heartbeat round, or relies on a lease that depends on
clocks.

### Why a leader

A protocol without a leader was discussed and is not simpler.

- A rule of "sign the first write seen for a sequence" deadlocks when each
  node signs its own write.
- A tie-break that lets a node withdraw its signature is unsafe. The withdrawn
  signature may already have completed a proof that the node has not seen.
- The safe way to change a signature is to ask a majority what they have
  signed and to adopt any value that may be accepted. A handshake of "I want
  to send" and "go ahead" is this step. With numbered rounds and that reply it
  is the first phase of Paxos.
- A leader is a node that holds that agreement from a majority for every
  later write. It performs the costly step once.

No deterministic protocol guarantees both safety and progress when messages
can be delayed and a node can crash. Every protocol breaks the symmetry with
timeouts, rounds, or randomness.

## Interfaces

### Two interfaces

| Interface | Used by | Carries |
|---|---|---|
| Raft transport | Voters, and a node that is catching up before it becomes a voter | Entries that are not yet committed, votes, heartbeats |
| Committed stream | Every other consumer | A snapshot at N and the accepted events after N |

They are separate for three reasons.

- Entries on the Raft transport can still be replaced. Only members see them.
- Members authenticate to each other as primaries. Stream consumers are a
  wider set.
- Under shared consensus the Raft group covers a set of primaries, and a
  stream covers the log of one tenant.

Both can share one listener, with different credentials for each.

### Committed stream

The committed stream is the backup protocol. It serves every role that does
not vote.

- The backup to a bucket.
- A read-only replica at a remote site.
- The standby under the rule "A only".
- A witness or an export.

A consumer reads from any member or from another consumer.

One format of a snapshot and the events after it serves the backup, a replica,
the start of a new voter, and the authority chain of a new worker. The
[state hash](write-log-state-hash-and-protocol-version.md#state-hash) verifies
each of them in the same way.

Every node runs the same binary with three parts: a Raft member, a stream
server, and a stream consumer. The cluster state decides which parts are
active.

### Standby under "A only"

A is a Raft group with one voter. B consumes A's committed stream and is not a
member of the group.

| Event | Behaviour |
|---|---|
| Normal running | B applies the stream to its tables and serves read-only traffic. A worker that reaches B is told that B is read-only and that A is the writer |
| Promotion | The admin signs a rule change to "B only" with a higher term and B's head as the fork point. B starts a group with one voter from its log |
| A returns | A sees the higher term, stops writing, discards its events after the fork point, and consumes B's stream. This needs no admin action, because a consumer has no power |
| A move to "A and B" or to three voters | B joins A's group as a learner and then as a voter. A accepts the change, so no override is needed |

An option to wait a short time for B and then continue was discussed and
dropped. It guarantees nothing. A cluster that must lose no tail uses the rule
"A and B".

### Progress reports

A consumer reports the sequence it has reached on the stream connection. The
server holds the value in memory and shows it through a status endpoint. It is
not written to the log: it changes with every event, and it describes a
consumer and not the cluster.

The heartbeat of the stream carries the head of the server. The consumer keeps
the last head it heard and the time, so it can show its last known lag after
the server is lost.

## Aggregates with other rules

One ordered log has one order of acceptance. A different rule therefore means
a different log, or no log.

| State | Rule | Form |
|---|---|---|
| Desired state | The acceptance rule | The main log |
| Observed state | The signature of the node that observed it | A signed stream per worker, merged by the node's clock as it is today |
| Read-only session | The signature of the node that issued it | A short-lived signed token with no log. Revocation stays in the main log |

Moving observed state out of the main log takes the writes that arrive at
machine rate off the consensus path. A read-only replica can also accept
statuses and issue read-only sessions while the writers are unreachable.

It was later agreed that statuses stay in the tenant's one order of writes,
as a stream that is pruned on its own (see
[Streams](event-log-storage.md#streams)). The signed stream per worker
remains a later option. The read-only session token is unaffected.

## Secrets

The primary's half of a secret
([Two-key secrets](user-signed-mutations-and-two-key-secrets.md#two-key-secrets))
follows the same condition as writes, at the level of authorisation only.

- Each writer node holds the primary's key and can remove the outer layer
  alone.
- A node unseals only what accepted state permits. A worker may fetch a secret
  because a scheduled instance on it pins that secret, and that placement is
  an accepted write.
- A node that only follows, such as a remote replica, does not need the key.
  The rule change that makes it a writer gives it the key.
- Threshold decryption across the writer nodes is not used. The outer layer
  alone opens nothing, the shares would be dealt again at every rule change,
  and the case it covers is outside the honest-node assumption.

## Discovery and read-only service

- Workers resolve one DNS name that returns the addresses of every node.
- A worker tries the nodes in turn, retries after a connection failure, and
  refreshes the list at an interval.
- Each node answers with its role, the leader it knows of, whether it accepts
  writes, and the sequence it has reached.
- Any node takes a write and forwards it to the leader. A worker does not need
  to reach the leader.
- A replica that is behind the sequence a worker last saw waits until it has
  applied that sequence before it serves the worker.

A read-only replica has three limits.

- It shows the sequence and the time it is current to.
- An existing session works, because sessions are replicated state. A sign-in
  is a write and does not, unless the replica issues a read-only session.
- A browser does not retry across DNS answers by role. A proxy or an edge
  service outside the main site handles this.

## Layout for a managed service

### Tenants

A co-tenant binary hosts many tenants. Each tenant has its own log files. The
tenants on one set of nodes share one consensus group. The membership of that
group is infrastructure state. A failover of a site is one action by the
operator for all its tenants.

### Failure domains

- Automatic survival of the loss of a site needs three sites. With two sites,
  no arrangement of nodes survives the loss of the site that holds the
  majority.
- Three nodes are enough. Five tolerate two failures at once, which helps only
  when a node fails during the maintenance of another, and every commit waits
  for more signatures.
- Capacity grows by adding independent groups and spreading tenants across
  them, not by enlarging a group. A machine failure then leaves each group it
  served with two of three members.
- A control-plane outage does not stop workloads. A worker runs from its
  cached assignments and cached secrets while the primary is unreachable
  (`engine.md`, `secrets.md`).

### Replacing a failed voter

A group of three voters keeps a spare that receives the log and does not
vote.

1. A voter is unreachable for a sustained period, measured in minutes so that
   a restart or an upgrade does not trigger a replacement.
2. The leader proposes one change that makes the spare a voter and removes the
   failed voter. The two live voters are a quorum, so the change needs no
   override. It is an ordinary rule change, from "2 of A, B, C" to
   "2 of A, B, D".
3. A new machine becomes the next spare.

- The spare is not a fourth voter. Four voters need three signatures and
  survive one failure, the same as three.
- A spare in the same building as a surviving voter leaves two voters in one
  building until the group is rebalanced.
- A removed node that returns learns that it is no longer a member and joins
  again only as a spare.
- The read-only replica at the second site can serve as the spare. The two
  local voters still decide commits.

### Working plan

| Part | Placement |
|---|---|
| Three voters | Three buildings of one site. Every commit stays inside the site |
| A read-only replica | A second site, fed by the committed stream, promoted by the operator |

The loss of the whole site means no writes until the operator promotes the
replica, and the replica may lack the last events.

A voter at the second site in place of the third local voter was compared and
not chosen.

- It does not slow commits while both local voters are up and one of them
  leads.
- Commits wait on the link between the sites whenever a local voter is down,
  including during each upgrade.
- The leader must be kept at the main site.
- It gives no automatic survival of the loss of the main site, because one
  node cannot form a quorum.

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

1. The custom log, with the committed stream as the backup.
2. A group with one voter, a standby that consumes the stream, and promotion
   by a signed rule change. This step already needs the term, the fork point,
   and the handling of a discarded tail.
3. The rules "A and B" and "2 of A, B, C", with signed heads and proofs.
4. The managed service: a shared group, acceptor groups, and a remote
   read-only replica.

The parts that Raft does not cover are checked with a model checker before
step 3: the proof rule, the override, and the handling of a fork.

## Options set aside

| Option | Description | Reason |
|---|---|---|
| A pair of data nodes with workers as voters | The standby is promoted by a majority of delegated voters, which hold no data. One quorum decides both "promote the standby" and "the primary continues alone", so only one of them can win. Each admin-signed configuration allows one transition | The three rules map onto Raft configurations with one implementation. `etcd-io/raft` has no voters without data |
| A lease from the voters | The writer may write only while it holds a lease | It stops split brain and not a lost tail, and it needs bounded clock drift |
| A protocol without a leader | Each node signs and shares writes | See [Why a leader](#why-a-leader) |
| A Byzantine protocol such as HotStuff | A quorum of more than two thirds signs each block | It needs four nodes to survive one fault. It gives little when one operator runs every node |
| Threshold decryption of the primary's key | No single writer node can unseal | See [Secrets](#secrets) |
| A hierarchy of quorums, or five nodes | More nodes for more uptime. Three groups of three need four nodes to commit and stop at four badly placed failures, where a flat group of nine survives any four | See [Failure domains](#failure-domains) |
| Rust for the consensus layer | `tikv/raft-rs` is a port of `etcd-io/raft`, and `openraft` is newer | The backend is Go, and the Go libraries have the longer record |

## Open questions

- Who holds the override in the managed service: the operator's key, the
  customer's admin key, or both?
- Is the primary's key wrapped to a standby in advance? If it is not, a
  promotion needs the recovery code.
- Does a read-only replica unseal secrets? It lets a worker start cold while
  the writers are unreachable, and it honours a revocation late by the lag of
  the replica.
- By how much does id allocation skip at an override?
- Are workers ever voters again, for a self-hosted cluster with two data
  nodes?

## Sources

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
