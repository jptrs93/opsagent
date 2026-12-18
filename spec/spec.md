---
title: OpenDeploy Protocol Specification
version: 0.1
status: Draft
date: 18 December 2026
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

### 2.2 State and projections

The data model represents the cluster's state as a graph of
[entities](#entities).

- The cluster itself and its configuration
- Enrolled nodes and their capabilities
- Users and service accounts
- Access policies and [grants](#grants) that determine who can view or
  change each resource
- Application workloads and the nodes assigned to run them
- Configuration and secrets that workloads depend on
- Network policies that govern how workloads may communicate
- The status of nodes and workloads as reported by workers

A **projection** is a view of the entity graph. A [user's projection](#viewer-state)
contains what they are authorised to see. A [node's projection](#node-projection)
contains what it needs to fulfil its responsibilities.

### 2.3 Reconciliation

Each worker compares its node projection with what is running locally
and acts to bring the two into agreement. It repeats this process as
the projection changes or local conditions change.

Workers report their observations to the leader, which records them
in the reported stream. An observation can prompt the leader to revise
an assignment. The resulting core write changes the projections of the
affected workers, and they reconcile again.

### 2.4 Trust and verification

The cluster's creator holds the **root key** independently of the
leader. The [founding block](#genesis) commits to the root public key.
The creator signs the initial administrators' credentials and grants
with the root key and can use it to authorise replacement credentials
during account recovery.

All signing credentials are asymmetric. Core state records the public
keys and their bindings to identities. Administrators can approve
other users' credentials. Users can delegate signing authority to
temporary session keys.

{{figure od-authority}}

In a cluster that has used [`VerifiedWrites`](#trust-modes) since
genesis, verification of a user-authored core write requires two checks.

- **Signing authority.** The verifier validates the [signature](#write-proofs)
  over the proposal and its ordered core mutations, traces the
  [chain of authority](#key-chain) to the root key and checks that the
  key was authorised to sign for the author at the time of the write.
- **Validity of the state transition.** The verifier evaluates the
  [access laws](#access) against the author's permissions and any limits
  on delegation in the preceding state. It checks the mutations and
  resulting state against the other [laws](#laws) of the data model.

These checks establish authorship independently of the leader, provided
the verifier obtained the cluster ID independently and each signer
retains sole control of its private key. The leader's [block seal](#seal)
covers the [consequences](#consequences) it adds but cannot substitute
for a required author signature. In `TrustedLeader`, the verifier relies
on the leader to authenticate authors.

## 3. Data representation

### 3.1 Canonical encoding

For a declared type, `enc(x)` is the canonical byte sequence representing
`x`. The enclosing field or protocol supplies the type and byte length.
A decoder must consume the entire input and reject any encoding that
differs from the rules below. Byte literals are hexadecimal.

#### Integers and lengths

`V(n)` encodes an unsigned 64-bit integer in base 128, least significant
group first. Each byte carries seven bits of the value. Its high bit is
set on every byte except the last. Use the shortest representation.
Zero encodes as `00`. A tenth byte, if present, must be `01`.

`L(b)` is `V(length(b))` followed by the bytes `b`. Lengths count bytes.
An empty sequence has length prefix `00`. A decoder must reject lengths
that exceed the remaining input.

#### Fields

A record concatenates its fields in strictly increasing tag order,
with no record prefix.
A field with tag `t` and wire type `w` consists of `V(8t + w)` followed
by the value below. The tag is the number following `@` on the field
declaration. A decoder must reject unknown tags, duplicate tags and
wire types inconsistent with the declaration.

| Declared type | Wire type | Value after the field key |
| --- | --- | --- |
| `u8`, `u32`, `u64` | 0 | `V(n)` |
| `i32`, `i64` | 0 | `V(2n)` for non-negative `n`, otherwise `V(−2n − 1)` (ZigZag) |
| `bool` | 0 | `00` for false, `01` for true |
| Enum | 0 | `V(n)` for the declared case number `n` |
| `f64` | 1 | Eight bytes of IEEE 754 binary64, least significant byte first |
| `string` | 2 | `L(UTF-8 bytes)` without normalisation |
| `bytes`, `[]u8`, `[N]u8` | 2 | `L(raw bytes)`, exactly `N` payload bytes for a fixed array |
| Record, union, list or map | 2 | `L(enc(x))` |

A named scalar uses its underlying type. A reference uses the type of
the target key. For wire types 0 and 1, `enc(x)` is the value column
above. For wire type 2, `enc(x)` is the payload inside `L`.

Decoders must reject out-of-range integers, undefined boolean or enum
values, invalid UTF-8 and incorrect fixed lengths.
The [laws](#laws) impose further constraints on decoded values.

#### Omission and presence

An ordinary field is a non-optional record field. Omit it exactly
when its value is zero, false, an all-zero fixed byte array or a
length-delimited value with an empty payload. Both floating-point
zeros count as zero. Where a floating-point
value is encoded, preserve all 64 bits. Decoding an omitted field
supplies the corresponding default. An omitted nested record
decodes from the empty byte sequence. An explicitly encoded default in
an ordinary field is invalid.

An optional field (`?T`) is omitted exactly when absent. If present,
encode the field as `T` even when its value is the default. For example,
an absent `?bytes` at tag 1 contributes no bytes. A present empty value
contributes `0a 00`.

A union (`oneof`) encodes exactly one field using the selected
alternative's tag. The selected field is always present, including for
false, zero or an empty record. If the alternative itself has optional
type and its value is absent, encode its key with wire type 3 and no
payload. An empty union is invalid. An enum must likewise select a
declared case.

A [split entity](#field-partitions) encodes as the two present fields
of [`StoredMutationBody`](../datamodel/block/block.dm), redacted at
tag 2 followed by unredacted at tag 3. Each partition is a record with
the original field tags. Both fields are present even when empty.

#### Lists and maps

A list concatenates its items in order. A map concatenates alternating
keys and values. Neither carries an element count. In a field, the
outer length delimits the entire collection.

Each item, key or value uses the value column above without a field key
or default omission. This retains the length prefix of each string,
record or nested collection. An optional item is `00` if absent or
`01` followed by the item encoding if present. A byte list (`[]u8`)
uses one raw byte per item.

Map keys occur in strictly increasing order by value. Compare strings
lexicographically by their unsigned UTF-8 bytes, excluding the length
prefix. Reject duplicate or unordered keys, incomplete pairs and
truncated items. See [Appendix D](#d-test-vectors) for examples.

### 3.2 Identifiers

#### Cluster and entities

The **cluster ID** is the 32-byte digest of the founding
[control statement](#control-chain). It remains constant across epochs.

Within a cluster, the pair `(entity_type, entity_id)` identifies an
entity. A mutation header encodes the type as a `u32` and the ID as a
`u64`. The type is the global number `n` in the entity declaration
`@Rn`. For example, `PlainValue@R5` has type 5. Within the entity the
`[key]` field uses its declared type.

For leader-allocated IDs, each type has an independent consecutive
sequence. It starts at 1 except for `Deployment` and `Instance`, where
1 is reserved for the node proxy and allocation starts at 2. Deletion
does not release an ID for reuse. [§](#proposals-and-id-assignment)
defines proposal placeholders and their resolution.

Some keys are fixed or derived. `SystemConfig` has ID 1.
`NodeObservedStatus` and `NodeReportedStatus` use the node ID.
`InstanceStatus` uses the instance ID.

#### Operations

An [operation ID](../datamodel/wire/operation_ids.dm) is a `u32`.
The high 16 bits select the partition and the low 16 bits select the
operation within it. Assignments start at 1. The full value 0 denotes
an unspecified operation in historical writes.

| Partition | Number | Source of the operation number |
| --- | --- | --- |
| Client | 1 | [Client protocols](../datamodel/protocols/client/) |
| Cluster | 2 | [Cluster protocols](../datamodel/protocols/cluster/) |
| System | 3 | [System operations](../datamodel/wire/operation_ids.dm) |
| Internal | 4 | Private runtime calls |

A write records the client, cluster or system operation that caused it.
An internal call preserves that operation ID. For example,
`Client.EntityWrites` has operation number 28 and ID `0x0001001c`.

### 3.3 Time and ordering

`block_seq` and `write_seq` are unsigned 64-bit sequence numbers.
An event is the part of a write recorded in one stream.

- The first block has `block_seq = 1`. Each subsequent block increments
  it by one, including at an epoch boundary.
- Each stream starts with `write_seq = 0` before its first write. Each
  event increments it by one in list order. An absent stream leaves its
  sequence unchanged.
- The two parts of a write spanning both streams commit in the same
  block. Each takes its own stream's next sequence number. Within a
  block there is no ordering between events in different streams.
- Mutations within an event follow list order and share its write
  sequence number.

Block `time` and `author_time` are signed 64-bit counts of milliseconds
since 1970-01-01 00:00:00 UTC. The leader assigns one acceptance time
to all writes in a block. The author supplies the time in the write
header. Sequence numbers determine log order, including when timestamps
coincide or clocks disagree.

### 3.4 Cryptographic primitives

#### Hash inputs

`H(x₁, …, xₙ)` is the 32-byte SHA-256 digest of the concatenated
byte sequences in the stated order. Concatenation adds no separators,
lengths or padding. `H(empty)` hashes zero bytes. Digests used as inputs
are their 32 raw bytes. Hexadecimal in examples is for display.

| Notation | Bytes |
| --- | --- |
| `enc(x)` | Canonical encoding from [§](#canonical-encoding) |
| `BE32(n)`, `BE64(n)` | Exactly four or eight bytes, most significant first. Signed values use two's complement. |
| `"text"` | Literal UTF-8 bytes without quotes or terminator |
| `X...` | Each element in order, contributing zero bytes for an empty sequence |

A domain prefix is present only where the formula specifies it. For
example, the digest of a control statement `s` is
`H("OpenDeploy/control/v1", enc(s))`. The [stream hash](#stream-heads)
instead begins with the preceding stream hash. Fixed-width integers
in a hash input use a different encoding from integers in a record.
For example, `BE32(300)` is `00 00 01 2c` and `V(300)` is `ac 02`.

A **commitment** binds the log to a value through a digest. To check
a disclosed value, recompute the specified digest and require byte
equality with the commitment. [Appendix D](#d-test-vectors) gives a
worked example for a split entity.

#### Signatures

| Scheme | Public key | Signature |
| --- | --- | --- |
| Ed25519 | 32 raw bytes | 64 raw bytes |
| ES256 through WebAuthn | Uncompressed P-256 point, `04` followed by two 32-byte big-endian coordinates `x`, `y` | DER-encoded ECDSA pair `(r, s)` with SHA-256 |

Ed25519 signs the exact message specified by the operation. Where the
message is a digest, its 32 bytes are the input to Ed25519. For a
WebAuthn [write proof](#write-proofs), the client data carries the
challenge as unpadded base64url. The ES256 message is the authenticator
data followed by `H(client_data_json)`, using the original JSON bytes. The
[custody suites](#secret-custody) specify their own primitives.

## 4. Entities

### 4.1 Identity and versions

Each [entity type](#catalogue) belongs to one stream. The pair
`(entity_type, entity_id)` identifies one entity throughout its
lifetime. The [mutation header](../datamodel/block/block.dm)
names that pair, the mutation kind and the resulting `u32` version.

| Kind | Required prior state of the target | Version | Body |
| --- | --- | --- | --- |
| Create | ID never used | 1 | New record |
| Clone | ID never used | 1 | New record derived from the source |
| Update | Live at version `v` | `v + 1` | Complete replacement record |
| Delete | Live at version `v` | `v + 1` | Absent |

A clone names a live source of the same type in `source_id`. For
every other kind `source_id` is zero. Where a body is present its
key must equal `entity_id`. Deletion ends the entity's lifetime and
retains its final version number. A verifier must reject an invalid
transition, a mismatched key or a version increment that overflows.

The full block records the assigned IDs and resolved references.
There is no separate list of assignments. A verifier checks the
assignments and reconstructs the [proposal](#proposals-and-id-assignment)
using the preceding state, mutation order and operation rules.

### 4.2 Field partitions

A **split entity** has two partitions. The **unredacted partition**
remains visible in redacted history. The **redacted partition** can be
withheld as a unit. The entity declaration determines the split for
every version, even when all fields on one side are absent.

1. Begin at the entity root with all fields unredacted. A `[redact]`
   annotation moves the field and its descendants into the redacted
   partition. A nested `[unredact]` restores that branch to the
   unredacted partition. The nearest annotation wins.
2. Preserve the original field tags and nesting on each side. A list,
   array or map belongs entirely to one partition.
3. Where an ancestor spans both sides, retain its structure on both.
   Optional presence and the selected union alternative must agree.
4. Encode each partition according to [§](#canonical-encoding).
   Reconstruct the record by joining corresponding branches. Reject
   a field on the wrong side or inconsistent shared structure.

These rules apply to history. The [access rules](#access) determine
what each identity may read through a projection.

### 4.3 Body commitments

The full block carries the [stored mutation body](../datamodel/block/block.dm).
A redacted core frame carries [`CoreMutation`](../datamodel/wire/core_stream.dm).
Both representations determine the same body commitment `C` used in
the [stream hash](#stream-heads).

Let `U` be the canonical bytes of the unredacted partition or the
entire unsplit record. Let `R` be the canonical bytes of the redacted
partition. The table lists fields by tag within the stored body.

| Mutation | Full block | `unredacted` in the frame | `commitments` in the frame |
| --- | --- | --- | --- |
| Delete | Body absent | Absent | Empty |
| Unsplit record | `payload@1 = U` | `U` | Empty |
| Split record | `redacted@2 = R`, `unredacted@3 = U` | `U` | `H(R)` followed by any custody digests |

Presence is significant. A present empty `U` contributes the two bytes
`0a 00` to `B` below. An empty `R` still contributes `H(empty)` to the
list. The full block stores no separate `commitments` list. Derive the
list from the stored fields when hashing the mutation or producing a
redacted frame. Neither representation carries `C` as a separate field.

```text
B = 0a followed by L(U)              (MutationBody with payload present)

Delete     C = H(empty)
Unsplit    C = H(B)
Split      C = H("OpenDeploy/parts/v2", H(B), commitments...)
```

#### Custody digests

Append the following digests after `H(R)` in the order shown.
Each element contributes exactly 32 bytes to the hash input. Other
split records have no additional digests.

| Record | Additional digests |
| --- | --- |
| [`Secret`](../datamodel/entities/core/secret.dm) with `CustodialSealed` | `H(V(key_id))`, `H(encrypted_value)`, `wrap_hash` |
| [`CustodialKeyRecovery`](../datamodel/entities/core/custodial_key_recovery.dm), Standard | `H(enc(wrapped_private_key))` |
| `CustodialKeyRecovery`, TDH2a | `H(enc(wrapped_custodian_share))`, `H(enc(wrapped_primary_share))` |

For a custodial secret, hash the raw encrypted value, including its
nonce and authentication tag. Copy `wrap_hash` directly from the
[stored seal](#seals). It is already the digest of the inner wrap.

A verifier must check body presence, the partition encoding it receives
and the number of commitments required by the entity type and variant.
On disclosure of the full record, derive the list again and compare
each element in order. Checking the inner wrap against `wrap_hash`
also requires opening the keeper seal. See [Appendix D](#custodial-secret)
for a worked example.

### 4.4 References

A reference such as `Space.id` specifies the target type and key.
The applicable laws determine when the target must exist and whether
a reference prevents deletion. A reference alone implies no cascading
update or delete.

A [version pin](../datamodel/entities/core/supporting.dm) identifies
an exact version of an entity. Updating the target leaves the pin
unchanged. For example, `SecretRef` binds a secret ID and a version.
A workload that pins version 4 continues to name version 4 when
version 5 is created.

### 4.5 Spaces

A [space](../datamodel/entities/core/space.dm) groups workloads and
their resources. Space 1 is the default space. A system secret has
an absent `space_id`. There is no space 0.

A deployment, asset, plain value or secret retains its space for its
lifetime. A [cross-space move](../datamodel/protocols/client/writes.dm)
is one write. It clones the source into the destination, rewrites the
required references and deletes the source. Pins to the clone name
its new ID and version 1.

For a secret move, the writer supplies fresh encrypted parts for the
destination. The keeper binds the new seal to the clone's assigned ID.
A rename or directory change within the same space preserves the entire
existing seal, even after key rotation.

### 4.6 Catalogue

The [core](../datamodel/entities/core/) and
[reported](../datamodel/entities/reported/) modules declare the entity
types in each stream. Each root declaration (`@Rn`) supplies its type
number, key, fields, partition annotations and laws.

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
hash of the stream's history and the state root. Before the first block
the sequence number is zero and each digest is 32 zero bytes.

For a present stream, compute one `M` per mutation and one `E` per
event, each in list order. Use the [hash conventions](#hash-inputs)
from §3.4. The stream tag is 3 for core and 4 for reported. The
`signature` input is the content of the event's signature field or
the empty byte sequence if absent.

```text
M    = H(H(enc(mutation_header)), body_commitment)
E    = H(H(enc(write_header)), M..., H(signature))
hash = H(previous_hash, BE32(stream_tag), BE64(block_seq), BE64(time), E...)
```

`previous_hash` is the `hash` field of the preceding stream head.
Derive `body_commitment` according to [§](#body-commitments).
An absent stream keeps its previous head.

### 8.3 State roots

The **state root** is a commitment to the stream's
[minimum materialised state](../datamodel/materialised/min_materialised_state.dm).
The root commits to retained versions, write metadata, next IDs and prune
counts. Projections and indexes do not contribute.

*To be written:* the hash scheme. A provisional scheme is in the
[engine notes](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state).

### 8.4 Seal

The **seal** records both stream heads at the end of a block. The
leader signs the following digest with Ed25519. `VerifiedWrites`
requires the signature.

```text
H(cluster_id, BE64(epoch), BE64(block_seq),
  H(enc(core_head)), H(enc(reported_head)))
```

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
| User approval, service account creation, grant or grant template change, worker enrolment approval | User | Permanent `UserKey` |
| Ordinary user session write | User | Temporary `UserSigningKey` authorised by a `UserKey` |
| Agent session write | User who approved the agent | `AgentSigningKey` approved for that session |
| Workload write | Service account | Key registered in the `InstanceSession` |
| Node write | Node | Node signing key |
| Root write | Root key | Root signing key |
| User invite, node invite or recovery link redemption | Invite or recovery link | Copy key registered for that link |

In `VerifiedWrites`, the leader and verifier require a signature from
a live `UserKey` of the author on the **entire client proposal** if
any mutation does one of the following.

- Activates a pending or recovering user through `UserApproval`.
- Creates a `ServiceAccount`.
- Creates, updates or deletes an `AuthzGrant` or `AuthzGrantTemplate`,
  including as part of a deployment move.
- Changes a worker from `EnrollmentRequested` to `MemberActive`.

Determine the required signer from the operation, its mutations and
the state immediately before the write. The proof's `key_id` selects
a key of that type. The author must also hold the required permissions.
Root and control operations retain their own signing rules.

The approval proof covers the decision, any grants in the write and
the admission digest of the target user's unrevoked keys in ascending
key ID order. Rejecting a pending user or worker and approving an
agent session remain ordinary user session writes.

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

For each [core mutation](../datamodel/wire/core_stream.dm), the
verifier derives the [body commitment](#body-commitments) from
`unredacted` and `commitments`. It checks the resulting stream hash,
the seal, the write proofs required by the trust mode and the laws it
can evaluate. A matching commitment authenticates any later disclosure
of the corresponding bytes. It cannot establish that hidden fields
satisfy their laws.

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

A `LeaderSealed` secret stores the value encrypted under a leader
master key. A `CustodialSealed` secret uses a fresh data encryption
key (DEK) for each new value. The stored `Secret` has `sealed` present
and `value` absent in both cases.

For a custodial value, the writer encrypts the value with the DEK and
wraps the DEK under the custodial public key. Let `W` be the canonical
encoding of the resulting [`DataKeyWrap`](../datamodel/protocols/client/secrets.dm),
including the encrypted DEK, the writer's proof and the origin. The
keeper encrypts `W` under its own key, binding the seal to the resolved
secret ID and the content hash.

The full block stores these four fields in `Secret.sealed.CustodialSealed`
inside the redacted partition.

| Field | Stored value |
| --- | --- |
| `key_id@1` | ID of the custodial key used by the writer |
| `encrypted_value@2` | Value ciphertext with nonce and authentication tag |
| `wrap_hash@3` | `H(W)` |
| `sealed_dek_wrap@4` | Keeper key version, ciphertext of `W` and nonce |

The encrypted DEK occurs only inside the keeper seal in the full block.
Opening that seal recovers `W`. Recovering the DEK still requires the
custodial unwrapping procedure.

#### Keeper seal

Let `K`, `E` and `D` be the three [custody digests](#custody-digests)
for the secret, in order. Thus `D = wrap_hash`. The keeper uses
XChaCha20-Poly1305 with a fresh random 24-byte nonce, plaintext `W`
and the following associated data. Here `||` denotes concatenation
and `size(x)` counts bytes.

```text
S       = "OpenDeploy/custody/ristretto255-xchacha20poly1305/v3"
F(x)    = BE64(size(x)) || x
content = H(S, F("content"), F(K), F(E), F(D))
aad     = "OpenDeploy/keeper/v2" || BE64(secret_id) || content
```

The keeper stores the authentication tag with the ciphertext and the
nonce separately. On opening, the keeper must use the indicated key
version, authenticate the seal with the same associated data, decode
the wrap and verify `H(W) = wrap_hash`. Failure at any step precludes
release.

#### Author and leader commitments

For a signed custodial value write, the author commits to the three
[custody digests](#custody-digests) before the keeper seal exists.
The accepted mutation also commits to `H(R)`, which covers the whole
redacted partition including the keeper seal. A verifier reconstructing
the signed proposal omits this first digest and retains the other three.
A redacted reader can therefore check the author's commitment without
access to either ciphertext.

#### Control material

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

### D. Test vectors

These examples are informative. Hexadecimal pairs denote bytes in
transmission order. Spaces separate groups for readability.

#### Canonical values

The collection examples give the complete collection payload, before
any enclosing field key and length.

| Input | Expected bytes |
| --- | --- |
| `V(0)`, `V(127)`, `V(128)`, `V(300)` in sequence | `00 7f 8001 ac02` |
| `V(2⁶⁴ − 1)` | `ff ff ff ff ff ff ff ff ff 01` |
| `[]i64` containing `−1, 0, 1, −2` | `01 00 02 03` |
| `[]?i64` containing absent, `0`, `−1` | `00 0100 0101` |
| `[]?f64` containing absent, `1.0` | `00 01 000000000000f03f` |
| `map<string, u64>` mapping `"b"` to 300 and `"aa"` to 0 | `02 6161 00 01 62 ac02` |
| [`BoolSetting`](../datamodel/entities/core/system_config.dm) selecting `bool(false)` | `0a 02 08 00` |
| `MutationBody` with present empty `payload` | `0a 00` |

#### Write header

This [`EventHeader`](../datamodel/block/block.dm) uses the author and
operation from [§](#anatomy-of-a-log) with `author_time = −1` to
exercise ZigZag encoding. The five rows concatenate in tag order.

| Field | Value | Expected bytes |
| --- | --- | --- |
| `author_kind@1` | `User` | `08 01` |
| `author@2` | 7 | `10 07` |
| `session@3` | `AgentSession.id` (alternative 2), ID 12 | `1a 02 10 0c` |
| `author_time@4` | −1 ms | `20 01` |
| `operation_id@5` | `0x0001001c` | `28 9c 80 04` |

#### Split mutation

The [`PlainValue`](../datamodel/entities/core/plain_value.dm) update
in [§](#anatomy-of-a-log) changes entity 18 in space 2 to version 4.
The key is `LOG_LEVEL`, the value is `info` and `directory_id` is
absent. Let `A` be the encoded mutation header, `R` the redacted
partition and `U` the unredacted partition.

```text
A       08 05 10 02 18 12 20 04
R       12 09 4c4f475f4c4556454c 22 04 696e666f
U       08 12 18 02
```

The stored body is `12 11` followed by `R`, then `1a 04` followed by
`U`. To compute the [body commitment](../datamodel/block/block.dm),
encode `U` as the payload of `MutationBody`. This gives
`B = 0a 04 08 12 18 02`. A redacted reader receives `U` and the single
commitment `H(R)`. Both readers compute the same `C` and the same
[mutation hash](#stream-heads) `M`.

```text
C = H("OpenDeploy/parts/v2", H(B), H(R))
M = H(H(A), C)

H(A)  f1fd644b3511fb736db0e0f71b4fdb86ead442fe5120c93c160b000c721628cd
H(B)  d7b3b4a208e096cdd3947c0405ef7bc77a47cdbf07aefb96fffd49477a835233
H(R)  9709b39b641c5a0e873683707a87ab4000f768ce4c29ea0d38bf11b0d0bb7203
C     966a329bffcea9e949a3dbdc7fc1892affaede20a6519c4c7813147a4f2d67f5
M     b40d19b1c911d8d0a30ddea5e3eb5e0b024b21f11d17ab3e576cadbc9925c05a
```

#### Custodial secret

This vector tests encoding and commitment order. It uses synthetic
bytes for ciphertexts and proofs. `xx × n` means `n` copies of the
hexadecimal byte `xx`.

Use secret ID 9, key `sample`, space ID 3 and no directory. Set
`key_id` to 300 and `encrypted_value` to `06 × 72`. Encode a
`DataKeyWrap` with `point = 01 × 32`, `ciphertext = 02 × 72`,
`challenge = 03 × 32`, `response = 04 × 32`, `second` absent and
`origin = 05 × 32`. The resulting `W` is 210 bytes.

Set `wrap_hash = H(W)` in the stored `CustodialSealed` record.
Use keeper key version 1, ciphertext `07 × 226` and nonce `08 × 24`.
The unredacted partition `U` is `08 09 12 06 73616d706c65 18 03`.
The four [commitments](#body-commitments) in the redacted frame are
`H(R)`, `H(ac 02)`, `H(06 × 72)` and `H(W)`, respectively.

```text
H(R)      3cac26cbed1036604234f3c1f305e2b211381f66371a884e7eda9e49dd02cb20
H(ac 02)  6ab5d0d823d6c395820281f3293fd1b68db260f3a861997cb2d3a42a2c9bc16a
H(06×72)  5dc9b30dfe5f29789e8681daf25909bca763fc80195f7c7523ce3452b0c3f215
H(W)      1f98e351c4b72889dc5aae8f6834c96da2cdf20843fb865d5ed77654ed639328
C         c1fc7bfc32a77b2dc33bf756f099edafa02b1879cd83e9cf93d7596c1f13e991
```

Changing only the keeper ciphertext changes `H(R)` and `C`. The last
three commitments and the [keeper's content hash](#keeper-seal)
remain unchanged.

```text
content  1e823d236b56a21251122cd30ae098faae199364d1f05c21ae7e43b6061c41c7
```

#### Invalid encodings

| Type | Rejected bytes | Reason |
| --- | --- | --- |
| Unsigned varint | `80 00` | Non-minimal zero |
| Unsigned varint | `ff ff ff ff ff ff ff ff ff 02` | Exceeds 64 bits |
| `MutationHeader` | `10 02 18 00` | Explicit zero for ordinary `entity_id` |
| `MutationHeader` | `10 02 10 02` | Repeated `kind` |
| `MutationHeader` | `10 01 08 05` | Decreasing field tags |
| `MutationHeader` | `10 05` | Unknown mutation kind |
| `MutationBody` | `0a 02 01` | Truncated payload |
| `BoolSetting` | `0a 02 08 02` | Invalid boolean |
| `map<string, u64>` | `01 62 01 01 61 02` | Key `"b"` precedes `"a"` |
