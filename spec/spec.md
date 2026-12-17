---
title: OpenDeploy Protocol Specification
version: 0.1
status: Draft
date: 17 December 2026
---

## Abstract

OpenDeploy is a system for orchestrating and securing what runs on a
cluster of machines. What should be running is declared as state, and
machines reconcile what they run against it. Every mutation to the
state is recorded in an append-only log of hash-linked
blocks, starting from a founding block that identifies the cluster. A
verifier with access to the blocks can replay them and check that every
change obeyed the protocol's rules and that the cluster's current and
past state results from them. When the cluster runs in its strictest
mode, the founding block is the only anchor of trust. Every change is
signed by a key whose authority traces back to it, so a replay proves
who made each change and where their authority to make it came from.
This document specifies the protocol: what the log contains, how state
is allowed to change, how authority is derived and what each participant
must check.

## Status of this document

This draft is short on purpose. A section marked *To be written* has its
requirements only in the data model or in engineering notes for now.

## 1. Introduction

### 1.1 Goals

The goal of the protocol is to make the history of a cluster
independently verifiable. A verifier with access to that history can
establish the audit and integrity guarantees described in
[§](#guarantees-limits).

### 1.2 Scope

This specification defines what independent implementations of
OpenDeploy must agree on to interoperate and verify the same history.
It covers data representation, state transitions, authority,
verification, communication and participant obligations.

Internal implementation details, including storage layouts, indexes,
compaction, caching and concurrency, are outside its scope.

### 1.3 Prerequisites

This specification assumes familiarity with:

- cryptographic hash functions and digital signatures, including
  Ed25519, ECDSA P-256 and WebAuthn;
- TLS, including mutual authentication with client certificates;
- append-only logs, leaders and replicas, snapshots and replay;
- tagged binary encodings such as Protocol Buffers;
- clusters of machines and the deployment of software to them.

### 1.4 Terminology

| Term | Meaning |
| --- | --- |
| Cluster | The machines OpenDeploy manages together and their shared state |
| Tenant | One cluster's history. The hash of its founding control statement, the tenant ID, identifies it. |
| Primary | The role that accepts writes and builds the log. The leader holds it. A standby keeps a full copy and can be promoted. |
| Verifier | A participant that replays the log and checks it |
| Block | One step of the log. It holds accepted writes and seals the state they produce. |
| Core, reported | The two streams of state. Core holds desired state and authority. Reported holds observations. |
| Entity | A record in the state, identified by its type and ID, that changes through numbered versions |
| Operation | A kind of request the protocol defines, identified by an operation ID, for example `EntityWrites` |
| Write | One use of an operation by one author. It is accepted or refused as a whole and recorded in the log. |
| Author | The principal responsible for a write: a user, node, root key, service account or link |
| Mutation | One create, update, delete or clone of one entity |
| Consequence | A write the leader adds in the same block as a result of an accepted write, for example scheduling instances |
| `TrustedPrimary`, `VerifiedWrites` | The two trust modes, see [§](#trust-modes) |

A block holds writes, and a write holds mutations. An operation is a kind
of request and a write is one use of it. A consequence is a write the
leader makes in response to another write.

Other participants are listed in [§](#participants). Further terms follow
the [ubiquitous language](../docs/ubiquitous-language.md).

### 1.5 Conformance

The participants are the client, worker, standby, verifier and primary.
Each requirement binds a named participant. A requirement is **verifiable**
when a verifier can check it from history. Otherwise it is an
**obligation**. Statements are requirements unless marked informative.

This edition is written for the verifier and client first, then the
worker, then the primary.

### 1.6 Relationship to the data model

A client, worker, verifier or primary can be built from this
specification and the data model without reading any implementation.

The data model owns declarations, tags, entity laws, permissions,
operations, messages and transitions. This specification owns rules that
span entities or participants, and every procedure. Each rule has one
home. The other document links to it. A contradiction is a defect.

The `storage` and `proposed` modules are not part of the contract.

## 2. System overview

### 2.1 Participants

| Participant | Role |
| --- | --- |
| Leader | Accepts writes, adds consequences, builds and seals blocks |
| Standby | Receives full history. The control chain can promote it. |
| Worker | Runs instances from its node projection |
| Distributor | Serves a node projection in place of the primary |
| Custodian | A node that takes part in secret release |
| Verifier | Replays history and checks it |
| Client | A browser, CLI or agent acting for a principal |

### 2.2 Core and reported state

Core holds desired state and authority. Reported holds observations,
metrics and read sessions. A block may carry both streams. They commit
atomically, with no order between them. Author proofs cover core only.

### 2.3 Trust modes

The control chain selects one mode for each epoch.

| Mode | Core writes | Block seal |
| --- | --- | --- |
| `TrustedPrimary` | The primary authenticates authors and enforces access and laws | Stream heads, no signature required |
| `VerifiedWrites` | Independent authors supply proofs | Stream heads and the leader's signature |

## 3. Data representation

### 3.1 Canonical encoding

Every record has numbered fields. A union selects its case by tag. Each
value has exactly one encoding, with fields in increasing tag order. A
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

Each field of a root starts unredacted. `[redact]` moves a field and its
branch to the redacted record. Inside that branch `[unredact]` moves a
field back. The nearest annotation wins. Both records keep the original
tags and nesting. A list, array or map is never split. An optional record
or union that spans both records carries the same presence or case in
each.

A reader without the redacted record receives its digest. A partition
decides disclosure to a holder of redacted history. It grants no access.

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

Each root has one `permissions` access law. It names the permissions a
viewer or author needs.

### 6.2 Grants

A grant selects users and holds rules. A rule allows or denies
permissions within one scope, either spaces or deployments. A grant
applies only to approved users.

### 6.3 Evaluation

*To be written:* how allows and denies combine, and how visibility
follows from what remains.

### 6.4 Authentication boundary

An access law starts from the author. It reads no connection, credential
or proof. Authentication establishes the author, see [§](#authority) and
[§](#communication).

## 7. Writes

### 7.1 Operations

Each write is one operation. The data model declares its messages,
transitions and permitted mutations.

### 7.2 Authors

The [author kind](../datamodel/block/block.dm) names the principal: user,
node, root key, service account, or a link (invite, recovery, agent
session invite). Agents write as the user they act for.

### 7.3 Proposals and ID assignment

The author signs a proposal. In it every leader-allocated create or clone
ID is 0. A reference to an earlier create in the same write uses 2⁵² plus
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

*To be written:* when a primary may acknowledge and publish a write.

## 8. Blocks

### 8.1 Structure

A [block](../datamodel/block/block.dm) has a sequence number, an epoch,
a core part, a reported part, a time and a seal. At least one part is
present.

A write that touches both streams has a part in each. Both parts repeat
the write's header and proof, and they commit together.

### 8.2 Stream heads

For each stream, informative summary of the block declaration. `E` covers
one write's part in that stream.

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

Each stream head carries a state root over the
[minimum materialised state](../datamodel/materialised/min_materialised_state.dm).
The root commits to retained versions, write metadata, next IDs and prune
counts. Projections and indexes do not contribute.

*To be written:* the hash scheme. A provisional scheme is in the
[engine notes](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state).

### 8.4 Seal

The leader signs `H(tenant, epoch, block_seq, H(core head), H(reported head))`
with Ed25519. `VerifiedWrites` requires the signature.

### 8.5 Genesis

Block 1 opens epoch 1. Its first core write is `System.ApplyControl` by
root key 0, which creates the founding control record. The founding
statement hash is the tenant ID.

### 8.6 Pruning

Only a prune block removes versions from the minimum materialised state.
It holds one leader-signed `System.Prune` per stream and no mutations.
The [retention rules](../datamodel/materialised/retention.dm) select what
it removes.

## 9. Authority

### 9.1 Key chain

A permanent key authorises a temporary signing key. A signing key expires
or is revoked. A link pre-signs a copy key that its redemption names.

| Principal | Permanent | Signs writes with |
| --- | --- | --- |
| User | `UserKey` | `UserSigningKey` |
| Agent | Owner approval | `AgentSigningKey` |
| Service account | | The key of its `InstanceSession` |
| Node | Node signing key | The same key |
| Root | `RootKey` | The same key |
| Link | `UserInvite`, `NodeInvite`, `UserRecovery` | Its copy key |

### 9.2 Write proofs

A [write proof](../datamodel/wire/authority.dm) names a key, a nonce and
a signature. The key resolves against the state before the write. The
signature covers the tenant, core stream tag, key ID, nonce, write header,
optional admission digest and the ordered proposed core mutations. It is
Ed25519, or ES256 within a WebAuthn assertion.

*To be written:* the exact challenge, the author-time window and replay
protection.

### 9.3 Control chain

A [control record](../datamodel/entities/core/control_record.dm) holds a
signed statement. The statement sequence is the epoch. Each successor
names the previous statement hash and the exact block it resumes from.
Its record is the first core write of the new epoch. The previous policy
governs every change.

### 9.4 Mode changes

An upgrade to `VerifiedWrites` revokes all user and agent signing keys
and ends instance sessions. Permanent keys and read sessions survive.

## 10. Verification

### 10.1 Inputs

A verifier starts from the tenant ID, obtained independently, and the log
from block 1.

### 10.2 Procedure

Outline. Order and failure handling are *to be written*.

1. Check that block 1 holds the founding control record and that its
   statement hash equals the tenant ID.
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

In `VerifiedWrites`, the verifier also checks each core write's signature
and traces the author's authority back to the founding block. The log
therefore provides an audit of what changed in core state, who made each
change and what permitted it.

Verification cannot establish whether the supplied history is current.
A newer head may have been withheld. Nor can it establish whether workers
ran what was assigned, whether reported observations are true or why
the leader chose one valid consequence over another.

## 11. Secret custody

### 11.1 Seals

A `PrimarySealed` secret is encrypted by the primary. A `CustodialSealed`
secret is encrypted by the writer with a fresh data key, which is wrapped
under the custodial public key and sealed by the keeper.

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

A member requests history with its durable cursors. The primary selects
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
keeps running without the primary.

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
- **E. Worked example:** *planned*. A user creates a deployment in
  `VerifiedWrites`, from proposal to stream heads, with the redacted
  view and one refused assignment.
