---
title: OpenDeploy Protocol Specification
version: 0.1
status: Draft
date: 17 December 2026
---

## Abstract

OpenDeploy is a system for orchestrating and securing what runs on a
cluster of nodes [machines]. What should be running is declared as
state, and nodes reconcile what they run against it. Every mutation to
the state is recorded in an append-only log of hash-linked
blocks, starting from a founding block that identifies the cluster. A
verifier with access to the blocks can replay them and check that every
change obeyed the protocol's rules and that the cluster's current and
past state results from them. When the cluster runs in its strictest
mode, the founding block is the only anchor of trust. A verifier can
trace the authority for each change to core state back to that block
and check which keys signed the proposals and sealed the blocks.
This document specifies the protocol: what the log contains, how state
is allowed to change, how authority is derived and what each participant
must check.

## Status of this document

This draft is short on purpose. A section marked *To be written* has its
requirements only in the data model or in engineering notes for now.

## 1. Introduction

### 1.1 Goals

The goal of this specification is to give OpenDeploy a precise,
implementation-independent definition of correct behaviour. This
provides a basis for reasoning about the system's correctness and
security. A verifier with access to a cluster's block history must be
able to independently establish the audit and integrity guarantees
described in [§](#guarantees-limits).

### 1.2 Scope

This specification defines what independent implementations of
OpenDeploy must agree on to interoperate and verify the same history.
It covers data representation, state transitions, authority,
verification, communication and participant obligations.

Internal implementation details, including storage layouts, indexes,
compaction, caching and concurrency, are outside its scope.

### 1.3 Prerequisites

This specification assumes familiarity with the following concepts and
technologies.

- Cryptographic hash functions, digital signatures and commitments
- Public-key cryptography, including Ed25519, ECDSA P-256 and WebAuthn
- TLS, including mutual authentication with client certificates
- Authentication, authorisation and delegation
- Deterministic state machines, append-only logs, snapshots and replay
- Hash trees and cryptographic proofs
- Distributed systems, including leaders and replicas
- Tagged binary encodings such as Protocol Buffers
- Software deployment and cluster orchestration

### 1.4 Terminology

#### Cluster and state

| Term | Meaning |
| --- | --- |
| Cluster | The nodes OpenDeploy manages together and their shared state |
| Cluster ID | The hash of the founding [control statement](#control-chain), which permanently identifies the cluster |
| Node | A member of the cluster identified by its public key |
| Entity | A versioned record in the cluster's state, identified by its type and ID |
| Space | A boundary within the cluster for grouping resources and controlling access |
| Deployment | A versioned specification of a workload and how it should run |
| Instance | A record of one copy of a deployment version, its assigned node and its target state |

#### Participants

A node can have several responsibilities. For example, the leader can
also be a worker.

| Participant | Responsibilities |
| --- | --- |
| Leader | Accepts writes, schedules work, adds consequences, builds and seals blocks, and distributes state |
| Standby | Replicates the full log and retains the [control material](#seals) needed to take over as leader |
| Worker | Reconciles workloads against its node projection and reports their status |
| Verifier | Replays the log and checks that the history conforms to the protocol |
| Distributor | Serves node projections on behalf of the leader |
| Custodian | Uses a key or key share to help release secrets |
| Client | Sends requests to the cluster on behalf of a user or workload |

#### Identity and authority

| Term | Meaning |
| --- | --- |
| Identity | Who or what the cluster recognises as acting or being represented in a request |
| User | An identity representing a person |
| Agent | Software authorised to act on behalf of a user within the permissions delegated to it |
| Service account | An identity a workload uses to act in the cluster |
| Author | The identity to which the log attributes a particular write |
| Authority | The right to perform an action under the protocol's rules |

An agent can sign a write on behalf of a user. The user is the author.
[§](#key-chain) explains how a verifier links the signing key to the
author.

#### History and change

| Term | Meaning |
| --- | --- |
| Log | The ordered, append-only history of the cluster |
| Block | A group of accepted writes and a seal that commits to the resulting state |
| Operation | A kind of request defined by the protocol, such as `EntityWrites` |
| Write | One use of an operation by one author, accepted or refused as a whole |
| Mutation | The creation, update, deletion or cloning of one entity |
| Consequence | A write the leader adds to the same block in response to an accepted write |
| Law | A rule that determines whether a proposed change is valid |

Further terms follow the [ubiquitous language](../docs/ubiquitous-language.md).

### 1.5 Conformance

Each requirement binds a named participant. A requirement is **verifiable**
when a verifier can check it from history. Otherwise it is an
**obligation**. Statements are requirements unless marked informative.

This edition is written for the verifier and client first, then the
worker, then the leader.

### 1.6 Relationship to the data model

Any participant can be built from this specification and the data model
without reading an existing implementation.

The data model owns declarations, tags, entity laws, permissions,
operations, messages and transitions. This specification owns rules that
span entities or participants, and every procedure. Each rule has one
home. The other document links to it. A contradiction is a defect.

The data model calls the `TrustedLeader` mode
[`TrustedPrimary`](../datamodel/entities/core/control_record.dm) and the
`LeaderSealed` variant [`PrimarySealed`](../datamodel/entities/core/secret.dm).

The `storage` and `proposed` modules are not part of the contract.

## 2. System overview

### 2.1 Anatomy of a log

The cluster produces an append-only sequence of hash-linked [blocks](#blocks).
Each block contains the writes accepted by the leader and a seal that
commits to the resulting state.

The log has two streams. **Core** records what should run and who has
authority to change it. **Reported** records observations such as
whether a workload is running, along with metrics and read sessions.
A block can contain writes in either stream or both.

Each [write](#writes) represents one operation and contains an ordered
sequence of mutations. The operation ID determines which rules apply,
including which mutations the write may contain. A write is accepted
or refused as a whole. The protocol defines {{operationCount}} operations
in total, including read-only queries that produce no writes.

Each mutation creates, updates, deletes or clones one entity. The
[data model](#catalogue) defines {{entityTypes}} entity types, of which
{{coreTypes}} belong to the core stream and {{reportedTypes}} to the
reported stream.

Every entity has a [canonical binary encoding](#canonical-encoding).
The same logical value always produces the same sequence of bytes, so
independent implementations can compute identical hashes and verify
signatures.

{{figure od-block-detail}}

### 2.2 State and relationships

Replaying the log up to any block reconstructs the cluster's state at
that point. Some [entities](#entities) describe individual nodes and
their capabilities. Others specify which workloads should run where,
what configuration they should use and how they may communicate.
The state also includes the observations each node has reported.

[References](#references) connect these entities. An assignment links
a workload to a node. Several workloads can refer to the same
configuration, and a network policy can allow traffic between workloads
on different nodes. These relationships determine which parts of the
cluster's state matter to each node.

The protocol's [laws](#laws) constrain both individual entities and
their relationships. For example, node access policies determine
which nodes may run workloads from a given space.

### 2.3 Access and projections

The cluster's state also records who may see or change it. The protocol
defines the [permissions](#permissions) each action requires.
[Grants](#grants) are entities that allow or deny those permissions to
users and service accounts over particular resources. They also govern
which permissions a user may delegate to an agent.

The leader checks a proposed write against the access rules in force
before the write. A change to a grant is itself a write, so the log
records who changed access and when.

A **projection** selects and organises information from committed
state for a particular purpose. Projections can overlap.

- A [viewer projection](#viewer-state) contains what the viewer is
  authorised to see. Two users may see the same workload even if only
  one may change it.
- A [node projection](#node-projection) contains what a worker needs
  to carry out its assignments. It includes the relevant configuration,
  routes and network rules, even when a rule also affects other nodes.

{{figure od-projections}}

### 2.4 Reconciliation

Each worker compares its node projection with what is running locally
and acts to bring the two into agreement. It repeats this process as
the projection changes or local conditions change.

Workers report their observations to the leader, which records them
in the reported stream. An observation can prompt the leader to revise
an assignment. The resulting core write changes the projections of the
affected workers, and they reconcile again.

### 2.5 Trust and verification

A verifier starts with an independently obtained cluster ID and checks
that it matches the hash of the founding control statement in
[block 1](#genesis). Each subsequent [control statement](#control-chain)
names the leader and sets the rules for the next part of the log.
The verifier checks that the previous rules authorised the change.

By [replaying the log](#verification), the verifier can reconstruct
the state at each block, check each write against the rules and
permissions in force at the time, and compare the result with the
block's seal.

The [trust mode](#trust-modes) determines how the verifier establishes
who authorised a change. In `TrustedLeader`, the verifier relies on the
leader to authenticate authors. In `VerifiedWrites`, the verifier checks
the required signatures on core proposals, the [authority](#key-chain)
of the signing keys and the leader's signature on each block seal.

In either mode, a verifier can establish what the log records about
a worker's observations. Whether those observations were accurate is
[beyond what the log can prove](#guarantees-limits).

## 3. Data representation

### 3.1 Canonical encoding

The **canonical encoding** of a value is the single byte sequence the
protocol permits for it. Every record has numbered fields. A union
selects its case by tag. Fields appear in increasing tag order. A
decoder rejects unknown, repeated or unordered tags, an explicit zero
where omission is canonical, and unknown enum cases.

*To be written:* the encoding of each primitive type.

### 3.2 Identifiers

- An entity type is a global `u32` tag. An entity ID is a `u64` that the
  leader assigns consecutively within each type.
- An operation ID is a `u32`. The high 16 bits select the partition:
  Client 1, Cluster 2, System 3, Internal 4. The low 16 bits select the
  operation. Zero is unspecified.

### 3.3 Time and ordering

Blocks are ordered by `block_seq`. Writes are ordered by `write_seq`
within each stream. Block time is the leader's acceptance time in Unix
milliseconds and applies to every write in the block. Author time is the
author's clock.

### 3.4 Cryptographic primitives

A **digest** is the output of a hash function. A **commitment** is a
digest that binds the log to a particular value. A verifier can check
a value supplied later by recomputing its commitment and comparing it
with the one in the log.

| Primitive | Use |
| --- | --- |
| SHA-256, written `H` | All commitments |
| Ed25519 | Seals, node keys, signing keys |
| ES256 through WebAuthn | Passkey credentials |

Each hashed structure has a domain prefix, for example
`OpenDeploy/control/v1`. Custody suites are in [§](#secret-custody).

## 4. Entities

### 4.1 Identity and versions

An entity is identified by its type and ID. A mutation creates, updates,
deletes or clones it. Create and clone start at version 1. Update and
delete add one. A clone names its source. Each entity type belongs to
exactly one stream.

### 4.2 Field partitions

The **unredacted partition** contains the fields that remain visible in
redacted history. The **redacted partition** contains the fields that
can be withheld together and replaced by a commitment. Together the
two partitions reconstruct the full record.

Each field starts in the unredacted partition. `[redact]` moves a field
and its branch to the redacted partition. Inside that branch
`[unredact]` moves a field back. The nearest annotation wins.
Both partitions keep the original tags and nesting. A list, array or
map is never split. An optional record or union that spans both
partitions carries the same presence or case in each.

Partitioning determines what a holder of redacted history can see.
Access to the full record is governed by [§](#access).

### 4.3 References

A reference is a typed ID, not a foreign key. A lifetime rule sits on the
delete of the target or on the referencing field.

### 4.4 Spaces

An entity's space is fixed for life. A move clones the entity into the
target space and deletes the source in one write.

### 4.5 Catalogue

The [entity catalogue](../datamodel/entities/) lists every entity, its
fields, partitions and laws.

## 5. Laws

### 5.1 Levels

| Level | Reads |
| --- | --- |
| Value | One record |
| Instance | One entity before and after a mutation |
| Entity | All live entities of one type |
| Global | Several types or the log |
| Access | The author and the state before the write, see [§](#access) |

### 5.2 Evaluation

Access is checked against the state before the write. Other laws check
the state the write produces. A write is accepted whole or refused whole.

### 5.3 Refusals

A refused write changes nothing. The refusal names the law that refused
it.

*To be written:* refusal classes and law identities.

## 6. Access

### 6.1 Permissions

A **permission** allows a particular action, such as viewing a deployment.
Each entity type's `permissions` access law names the permissions a viewer
or author needs.

### 6.2 Grants

A [**grant**](../datamodel/entities/core/authz_grant.dm) assigns rules to
approved users or to named service accounts. A grant for all users
excludes service accounts.

A **rule** allows or denies permissions. Its **scope** determines which
resources it covers. **Delegation** allows an agent to exercise a user's
permissions through an agent session. The rules determine which
permissions the user may delegate.

### 6.3 Evaluation

*To be written:* how allows and denies combine, and how visibility
follows from what remains.

### 6.4 Authentication boundary

Authentication establishes who is acting and on whose behalf. An
access law checks what the author may do, taking any delegation into
account. It reads no connection, credential or proof. See
[§](#authority) and [§](#communication).

## 7. Writes

### 7.1 Operations

Each write is one operation. The data model declares its messages,
transitions and permitted mutations. Only [`System.Prune`](#pruning)
has no mutations.

### 7.2 Authors

The [write header](../datamodel/block/block.dm) identifies the author
by kind and ID. It can name a user, node, service account, root key,
invite or recovery link. When a write uses a session, the header also
identifies that session.

Every write has an author, even when it has no individual signature.
For example, in `VerifiedWrites` the leader's block seal covers the
consequences it adds to the block.

### 7.3 Proposals and ID assignment

When a write carries a [write proof](#write-proofs), the signature
covers the proposal. In it every leader-allocated create or clone ID
is 0. A reference to an earlier create in the same write uses 2⁵² plus
its position, where the operation allows it. The leader assigns
consecutive IDs per type in order and resolves those references. A
verifier checks the assignments and reverses them before checking the
signature. See [`AuthoredWrite`](../datamodel/protocols/common.dm).

### 7.4 Consequences

The leader adds consequences as System writes after the whole accepted
write, in the same block, for example `ScheduleInstances`. Laws define which consequences
are valid. Choosing among valid ones is left to the leader. A verifier
checks consequences against laws and does not re-run the scheduler.

### 7.5 Acknowledgement

*To be written:* when the leader may acknowledge and publish a write.

## 8. Blocks

### 8.1 Structure

A [block](../datamodel/block/block.dm) has a sequence number, an epoch,
a core part, a reported part, a time and a seal. At least one part is
present.

#### Core and reported state

Writes are ordered within each stream. The two streams commit atomically
with no order between them. A write that touches both streams has a
part in each. Both parts repeat the write's header and proof. The
author's proof covers only the core mutations.

### 8.2 Stream heads

A **stream head** records the latest write sequence number, the running
hash of the stream's history and the state root. The following formula
summarises how the hash advances. `E` covers one write's part in that
stream.

```text
M    = H(H(mutation header), body commitment)
E    = H(H(write header), M..., H(signature or empty))
head = H(previous head, stream tag, block_seq, time, E...)
```

For each [core mutation](../datamodel/wire/core_stream.dm), replay derives
the body commitment from `unredacted` and the ordered `commitments` list
using the [block rules](../datamodel/block/block.dm). An absent stream
keeps its previous head.

### 8.3 State roots

The **state root** is a commitment to the stream's
[minimum materialised state](../datamodel/materialised/min_materialised_state.dm).
The root commits to retained versions, write metadata, next IDs and prune
counts. Projections and indexes do not contribute.

*To be written:* the hash scheme. A provisional scheme is in the
[engine notes](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state).

### 8.4 Seal

The **seal** records both stream heads at the end of a block. The
leader's signature covers
`H(cluster_id, epoch, block_seq, H(core head), H(reported head))`
and uses Ed25519. `VerifiedWrites` requires the signature.

### 8.5 Genesis

**Genesis** is the founding block of the cluster. It is block 1 and
opens epoch 1. Its first core write is `System.ApplyControl` by root
key 0, which creates the founding control record. The founding
statement hash is the cluster ID.

### 8.6 Pruning

Only a prune block removes versions from the minimum materialised state.
It holds one leader-signed `System.Prune` per stream and no mutations.
The [retention rules](../datamodel/materialised/retention.dm) select what
it removes.

## 9. Authority

### 9.1 Key chain

A **signing key** can be authorised to sign proposals on behalf of an
author. The verifier checks the signature against the corresponding
public key, checks that the key was authorised for the recorded author
at the time of the write and applies the access rules for that action.

| Signed proposal | Recorded author | Signing key |
| --- | --- | --- |
| User session write | User | Temporary `UserSigningKey` authorised by a `UserKey` |
| Agent session write | User who approved the agent | `AgentSigningKey` approved for that session |
| Workload write | Service account | Key registered in the `InstanceSession` |
| Node write | Node | Node signing key |
| Root write | Root key | Root signing key |
| User invite, node invite or recovery link redemption | Invite or recovery link | Copy key registered for that link |

Temporary user and agent signing keys expire and can be revoked.
Revoking the authorising user key invalidates its delegated keys.

An agent signs with its own key. The verifier checks that the key
belongs to the named agent session and user, then checks the permissions
delegated to the agent. The signature establishes use of the agent's
key. It cannot establish that the user personally requested the write.

A service account has no key of its own. For signed writes, the
workload generates a key pair. Its node signs the creation of the
[instance session](../datamodel/entities/core/instance_session.dm)
that binds the public key to the instance and service account. The
workload signs subsequent proposals with its private key. The verifier
checks the service account's permissions.

### 9.2 Write proofs

A [write proof](../datamodel/wire/authority.dm) names a key, a nonce and
a signature. The key resolves against the state before the write. The
signature covers the cluster ID, core stream tag, key ID, nonce, write
header, optional admission digest and the ordered proposed core
mutations. It is Ed25519, or ES256 within a WebAuthn assertion.

*To be written:* the exact challenge, the author-time window and replay
protection.

### 9.3 Control chain

A **control statement** names the leader and any standbys and sets the
policy for an **epoch**, the sequence of blocks governed by that
statement. A [control record](../datamodel/entities/core/control_record.dm)
holds the statement and its authorisation. The statement sequence
number identifies the epoch. Each successor names the previous
statement hash and the exact block it resumes from.
Its record is the first core write of the new epoch. The previous policy
governs every change.

Only a standby named in the preceding statement can replace the leader.
The current leader can continue into the next epoch.

### 9.4 Trust modes

The control chain selects one mode for each epoch.

| Mode | Core writes | Block seal |
| --- | --- | --- |
| `TrustedLeader` | The leader authenticates authors and enforces access rules and laws | Stream heads, no signature required |
| `VerifiedWrites` | Independent authors supply proofs | Stream heads and the leader's signature |

#### Mode changes

An upgrade to `VerifiedWrites` revokes all user and agent signing keys
and ends instance sessions. Permanent keys and read sessions survive.

## 10. Verification

### 10.1 Inputs

A verifier starts from the cluster ID, obtained independently, and the
log from block 1.

### 10.2 Procedure

Outline. Order and failure handling are *to be written*.

1. Check that block 1 holds the founding control record and that its
   statement hash equals the cluster ID.
2. For each block, check the sequence and the epoch of the active
   statement.
3. Decode every write and check value laws.
4. For each signed core write, resolve the key, reverse ID assignments
   and check the proof and access laws.
5. Apply the mutations and check instance, entity and global laws.
6. Recompute both stream heads and state roots and compare them with the
   seal.
7. In `VerifiedWrites`, check the seal signature with the leader key of
   the active statement.
8. At a control change, check its authorisation under the preceding
   policy.

### 10.3 Redacted verification

For a split record, `unredacted` carries the unredacted partition and
`commitments` starts with the digest of the redacted partition, even
if that partition is empty. Any custody digests follow in order. For
an unsplit record, `unredacted` carries the whole record. A delete omits
`unredacted`. Both have an empty `commitments` list.

The verifier checks heads, signatures and the laws it can evaluate.

*To be written:* which laws a redacted verifier can evaluate.

### 10.4 Guarantees & limits

Successful verification of the full, unredacted history establishes
that every change obeyed the protocol's rules. The stated author held
the permissions the change required at that point in history. Replaying
the changes reproduces the cluster's state at each block, including the
last block supplied.

In `VerifiedWrites`, the verifier checks the required proofs for core
writes and the leader's signature on each block seal. The log records
what changed, the author of each write and the authority for it.
For delegated writes, the session and proof identify the key that
acted on the author's behalf.

Verification cannot establish whether the supplied history is current.
A newer head may have been withheld. Nor can it establish whether workers
ran what was assigned, whether reported observations are true or why
the leader chose one valid consequence over another.

## 11. Secret custody

### 11.1 Seals

For a `LeaderSealed` secret, the leader encrypts the value directly with
a master key. For a `CustodialSealed` secret, the writer encrypts the
value with a fresh data key and wraps that key under the custodial
public key. The keeper seals the wrap.

The leader and standbys each host the keeper. Each retains the
**control material** needed after a change of leader. This includes
the master keys, keeper keys and, for TDH2a, the leader's share of
each live key pair.

### 11.2 Suites

The cluster selects its custody suite at genesis: Standard or TDH2a.

### 11.3 Key epochs

Genesis reserves the system and global key epochs. Creating a space
reserves its first epoch in the same block.

*To be written:* establishment, release, rotation and recovery.

## 12. Communication

### 12.1 Connections

Members connect over HTTP/2 with cluster mTLS. Browsers use WebSocket.
Bodies use binary encoding.

### 12.2 Exchanges

Each exchange runs one operation through the messages and transitions it
declares. A failure reason is stable. Its detail is safe to disclose.

*To be written:* framing, termination and version negotiation.

## 13. State distribution

### 13.1 Viewer state

A client subscribes to scoped state and receives a snapshot followed by
frames. A connection holds one subscription. A reconnect starts a fresh
view.

### 13.2 Node projection

A worker receives a projection snapshot and updates with signed control
evidence.

### 13.3 History modes

A member requests history with its durable cursors. The leader selects
Redacted, Entities or Full. Standbys always take Full. A cursor on a
superseded branch receives a rebase with signed control history.

*To be written:* replay to live without a gap, and resumption.

## 14. Node obligations

These requirements are obligations. A verifier cannot check them from
history.

### 14.1 Execution

A worker runs the instances its projection assigns and reports their
status in reported.

### 14.2 Disconnected operation

A worker keeps its last projection and the secrets it depends on, and
keeps running without the leader.

### 14.3 Networking

*To be written:* address derivation, name resolution, network policy
enforcement and ingress. Workers must agree on all four.

## 15. Compatibility and evolution

### 15.1 Editions

Each edition pins a data model version and its test vectors.

### 15.2 Historical interpretation

A block is interpreted under the rules of its time. Hashes use the
original encoding, so a schema change leaves them unchanged. A changed
built-in definition is a migration.

*To be written:* protocol and encoding versions.

## 16. Security considerations

*To be written.*

## Appendices

- **A. Entity catalogue:** [entities](../datamodel/entities/)
- **B. Operation registry:** [operation IDs](../datamodel/wire/operation_ids.dm)
  and [protocols](../datamodel/protocols/)
- **C. Law index:** *to be generated*
- **D. Test vectors:** *planned*
