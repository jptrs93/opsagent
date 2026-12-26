---
title: OpenDeploy Protocol Specification
version: 0.1
status: Draft
date: 25 December 2026
---

## Abstract

OpenDeploy is a system for orchestrating and securing what runs on a
cluster of nodes [machines]. What should be running is declared as
state, and nodes reconcile what they run against it. Every mutation to
the state is recorded in an append-only log of hash-linked
blocks, starting from a founding block that identifies the cluster. A
verifier with access to the blocks can replay them and check the
state transitions against the protocol. When the cluster has used its
strictest mode since inception, the verifier can also trace the signing
authority behind each required author proof back to the founding block.
This document specifies what the log contains, how state may change,
how signing authority is derived and what each participant must check.

## Status of this document

This draft specifies the target behaviour of cluster protocol 30 and
block log format 5. [§](#control-sequence) defines the control sequence
and the rules for reading it independently of the rest of the log.
A section marked *To be written* has its requirements only in the data
model or in engineering notes for now.

The [history rewrite](../rust/crates/history-rewrite/README.md)
does not convert a format 4 history to the control sequence of this
edition. The [migration rules](#historical-interpretation) state this
limit, what a conversion must establish and which evidence survives a
change of representation.

## 1. Introduction

### 1.1 Goals

The goal of this specification is to give OpenDeploy a precise,
implementation-independent definition of correct behaviour. This
provides a basis for reasoning about the system's correctness and
security. A verifier with access to a cluster's block history must be
able to independently establish the audit and integrity guarantees
described in [§](#guarantees-and-limitations).

### 1.2 Scope

This specification defines what independent verifier implementations
must agree on to interoperate and verify the same history.
It covers data representation, state transitions, signing authority,
verification, communication and participant obligations.

Internal implementation details, including file layouts, indexes,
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
| Cluster ID | The [control head](#control-digest) at sequence 1 and the [trust anchor](#trust-anchor) for the cluster |
| Node | A member of the cluster identified by its public key |
| Entity | A versioned record in the cluster's state, identified by its type and ID |
| Space | A boundary within the cluster for grouping entities and controlling access |
| Deployment | A versioned specification of a workload and how it should run |
| Instance | A record of one copy of a deployment version, its assigned node and its target state |

#### Participants

A node can have several responsibilities. For example, the leader can
also be a worker.

| Participant | Responsibilities |
| --- | --- |
| Leader | Accepts writes, schedules work, adds consequences, builds and seals blocks, and distributes state |
| Standby | Replicates the full log and retains the [control material](#control-material) needed to take over as leader |
| Worker | Reconciles workloads against its node projection and reports their status |
| Verifier | Replays the log and checks that the history conforms to the protocol |
| Distributor | Serves node projections on behalf of the leader |
| Custodian | Uses a key or key share to help release secrets |
| Client | Sends requests to the cluster on behalf of a user or workload |

#### Identity and signing authority

| Term | Meaning |
| --- | --- |
| Identity | A user, node or service account recognised by the cluster |
| User | An identity representing a person |
| Agent | Software authorised to act on behalf of a user within the permissions delegated to it |
| Service account | An identity a workload uses to act in the cluster |
| Author | Who or what the protocol identifies as responsible for a request or write. An author may be a user, service account, node, invitation, recovery link or the root |
| Signing key | The cryptographic key used to sign on behalf of an author |
| Signing authority | The right of a key to sign on behalf of a particular author |
| Control principal | A stable identity in the [control sequence](#control-sequence) with its own signing public key |
| Root | The principals named by `RootSigning`, acting together by [threshold](#control-authorisation) |
| Permission | An [enum value](#permissions-and-scope), such as `deployment.write`, whose meaning comes from the access laws that require it |

An agent can sign a write on behalf of a user. The user is the author.
[§](#signing-authority) explains how a verifier links the signing key to the
author.

#### History and change

| Term | Meaning |
| --- | --- |
| Log | The ordered, append-only history of the cluster |
| Block | A group of accepted writes and a block seal |
| Block seal | The last global write number, both branch heads and any required leader signature |
| Control sequence | The independently verifiable history of control decisions within the log |
| Leadership epoch | The version of the [leader assignment](#leadership-and-handover) governing a block |
| Operation | A kind of request defined by the protocol, such as `EntityWrites` |
| Proposal | The changes an author submits for acceptance |
| Write | One use of an operation by one author, accepted or refused as a whole |
| Write event | One accepted write, with its header, ordered mutations and any signature |
| Write proof | The signature and supporting data used to authenticate a proposal |
| Mutation | The creation, update, deletion or cloning of one entity |
| Consequence | A write the leader adds to the same block in response to an accepted write |
| Law | A rule governing a value, a state, a change of state or access to an action |

Further terms follow the [ubiquitous language](../docs/ubiquitous-language.md).

### 1.5 Conformance

Each requirement binds a named participant. A requirement is **verifiable**
when a verifier can check it from history. Otherwise it is an
**obligation**. Statements are requirements unless marked informative.

This edition is written for the verifier and client first, then the
worker, then the leader.

### 1.6 Relationship to the data model

The [OpenDeploy data model](../datamodel/README.md) is a set of
`.dm` files written in the **Bunait Data Specification Language**.
The model and this specification together define the contract for each
participant. The [control module](../datamodel/control/) defines the
entities nested inside the [control sequence](#control-sequence).
The `storage` and `proposed` modules are excluded.

The model defines types, tags, entity laws, permissions, operations,
messages and transitions. This specification defines the procedures
and rules that connect them across entities and participants. Each
rule has one definition. Implementation notes and worked examples
are informative.

| Bunait construct | Where it is explained |
| --- | --- |
| Types, fields, tags and keys | [§](#declarations) |
| References and pins | [§](#references-and-version-pins) |
| OpenDeploy annotations `[redact]` and `[unredact]` | [Field partitions](#field-partitions) |
| Law blocks and law identifiers | [§](#declarations-and-identifiers) |
| `laws access` on entities and operations | [§](#access-laws) |
| Protocols, operations, messages and transitions | [§](#operations) |

## 2. System overview

### 2.1 Anatomy of a log

The cluster produces an append-only sequence of hash-linked [blocks](#blocks).
Each block contains the writes accepted by the leader and a [block seal](#block-seal)
that commits to both the history and the resulting state.

Each [write](#anatomy-of-a-write) represents one operation and contains an ordered
sequence of mutations. Each mutation creates, updates, deletes or clones
one entity. A write is accepted or refused as a whole.

The protocol defines {{operationCount}} operations, including read-only
queries that produce no writes. Each operation determines which
combinations of mutations are permitted and under what conditions.

**Core** and **Reported** are partitions of the entity graph. Each
outer entity type belongs to one partition. Core carries the
[control sequence](#control-sequence) and describes what should run
and who may change it.
Reported includes observations such as whether a workload is running,
read sessions and metadata about logs and metrics.

All writes share one ordered log. A write that changes both partitions
occupies one position in that log. The block seal commits to the history
and state of each partition separately. A subscriber can therefore
verify the history of Core without receiving every report.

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
  change each entity
- Application workloads and the nodes assigned to run them
- Configuration and secrets that workloads depend on
- Network policies that govern how workloads may communicate
- The status of nodes and workloads as reported by workers

For example, a `Deployment` can refer to a `PlainValue` for configuration
and a `Secret` for credentials.

A **projection** is a view of the entity graph. A [user's projection](#viewer-state)
contains what they are authorised to see. A [node's projection](#node-projection)
contains what it needs to fulfil its responsibilities.

### 2.3 Reconciliation

Each worker compares its node projection with what is running locally
and acts to bring the two into agreement. It repeats this process as
the projection changes or local conditions change.

Workers report their observations to the leader, which may revise
assignments in response.

The protocol defines [what workers must do](#node-obligations) and the
rules for reporting their observations. Workers choose how to reconcile
their local environment. [Verification of the log](#guarantees-and-limitations)
cannot establish whether workers ran what was assigned or reported
their observations truthfully.

### 2.4 Trust and verification

The cluster's creator holds the keys of the **root** independently of
the leader. The [founding decision](#trust-anchor) records the root's
signers and their threshold in `RootSigning`. The signers
approve the initial administrators' credentials and grants and
authorise replacement credentials during account recovery.

All signing credentials are asymmetric. Core state records the public
keys and their bindings to identities. Administrators can approve
other users' credentials. Users can delegate signing authority to
temporary keys.

{{figure od-authority}}

The [control sequence](#control-sequence) determines which principal
leads the cluster and which [trust mode](#trust-modes) applies. Users
sign their proposals for changes to Core in both modes. In
`TrustedLeader`, a verifier relies on the leader for authentication.
In `VerifiedWrites`, the history must establish the signing authority
of each independent author. The leader signs each block seal.

For a user proposal affecting Core in `VerifiedWrites`, the verifier makes
two distinct checks.

- **[Signing authority](#signing-authority).** The [write proof](#write-proofs)
  must be valid, and the signing key must have been authorised to act
  for the recorded author at the time of the write.
- **[Validity of the state transition](#acceptance-and-retries).** The
  [access laws](#access-laws) must allow the author to make the changes,
  and the changes must satisfy the [state laws](#laws).

If the verifier obtained the cluster ID independently and the cluster
has used `VerifiedWrites` since genesis, the verifier can trace the signing
keys back to the founding block. The leader's [block seal](#block-seal)
covers the [consequences](#consequences) it adds. The leader cannot
forge an author's signature while the author retains exclusive control
of the signing key.

## 3. Entities

An entity is a structured document with a stable identity. Its fields
may contain scalar values, nested records, lists, maps and references
to other entities.

Entity versions are immutable. Updating an entity creates a new version
containing the complete document. Depending on the semantics of the
entity and its relationships with other entities, earlier versions may
remain relevant alongside the latest version.

An entity is the unit of mutation and conflict detection. Access and
transition laws can restrict which fields an author may change.
Information with independent visibility, lifetime or concurrency
requirements is modelled as separate entities. For example, a user's
profile is held in a `User` entity, while each permanent signing
credential is held in a separate `UserKey` entity.

[Appendix A](#a-1-entity-catalogue) lists every entity type, its key
and its declaration.

### 3.1 Identity, versions and lifetime

Within a cluster, the pair `(entity_type, entity_id)` identifies one
entity. Core, Reported and Control share a single space of type
numbers. Control types start at 1001. A version number identifies a
particular state of an entity.
In the [example block](#anatomy-of-a-log), the update to `PlainValue(18)`
creates version 4. The type number is 5, the entity ID is 18 and the
previous version is 3.

The main log's [mutation header](#type-MutationHeader) carries the type
number as a `u32`, the entity ID as a `u64`, the mutation kind and the
resulting version as a `u32`.

| Kind | Required prior state of the target | Version | Body |
| --- | --- | --- | --- |
| Create | ID never used | 1 | New record |
| Clone | ID never used | 1 | New record derived from the source |
| Update | Live at version `v` | `v + 1` | Complete replacement record |
| Delete | Live at version `v` | `v + 1` | Absent |

Deletion retires an allocated ID permanently.

Version numbers also provide **optimistic concurrency control**.
An author proposing an update or deletion based on version `v` must
specify version `v + 1`. If another write has already advanced the
entity's version, the leader refuses the entire write.

Two updates based on the same version conflict even if they change
different fields.

A clone names a live source of the same type in `source_id`. For
every other kind `source_id` is zero. Where a body is present its
key must equal `entity_id`. A deletion retains the final version
number. A verifier must reject an invalid transition, a mismatched
key or a version increment that overflows.

[Control mutations](#type-ControlMutationHeader) use `u32` entity IDs
and support create, update and delete. The body tag must match the
type number in the header. An update must change the entity.

#### Lifecycle status

An entity can declare its lifecycle as a status enum with permitted
transitions. Each transition requires a write. Its position and time
come from the [block that accepted it](#time-and-ordering).

Validity may also depend on time and related entities. For example,
a signing key with status `Active` becomes unusable at `expires_at`
or when its parent key is revoked. Neither condition requires a write
to the signing key.

### 3.2 Declarations

The [`PlainValue` declaration](../datamodel/entities/core/plain_value.dm)
defines a named configuration value.

{{bunait plain_value space vault_directory scalars:FileName scalars:SpaceNumber scalars:Label}}

`PlainValue@R5` declares a root type with global entity type number 5.
Each field has a name, a stable numeric tag scoped to the record and
a type. In `id@1: u64 [key]`, tag 1 identifies the field and `[key]`
makes its value the entity ID. The field named `key` holds the
configuration name, such as `LOG_LEVEL`.

A `[singleton]` declaration fixes the entity ID at 1 without an
explicit key field. For example, each update of
[`LeaderAssignment`](#type-LeaderAssignment) advances the version
of the same entity.

In version 4 of `PlainValue(18)`, `value` is `info` and `space_id`
references space 2. The `?` in `?VaultDirectory.id` makes the directory
reference optional. It is absent in this version.

Some consumers receive a partially redacted version of the block log.
OpenDeploy defines two custom Bunait annotations, `[redact]` and
`[unredact]`, to specify which fields are withheld from these consumers.
Here, `key` and `value` are redacted. A nested `[unredact]` can keep a
field visible within an otherwise redacted structure. These annotations
also affect how the entity is encoded.

The `laws` blocks constrain the values and changes the protocol
permits. [§](#laws) illustrates each level using this declaration.

### 3.3 References and version pins

A reference such as `Space.id` specifies the target type and key.
The applicable laws determine when the target must exist and whether
a reference prevents deletion. A reference alone implies no cascading
update or delete.

A [version pin](../datamodel/entities/core/supporting.dm) identifies
an exact version of an entity. For example, a deployment can use
`PlainValueRef` to pin `PlainValue(18)` at version 4. If a later write
creates version 5, the deployment still uses `LOG_LEVEL=info` from
version 4.

### 3.4 ID allocation

For leader-allocated IDs, each type has an independent consecutive
sequence. It starts at 1 except for `Deployment` and `Instance`, where
1 is reserved for the node proxy and allocation starts at 2.
[§](#from-proposal-to-accepted-write) defines proposal placeholders and
their resolution.

Some keys are fixed or derived. `SystemConfig` has ID 1.
`NodeObservedStatus` and `NodeReportedStatus` use the node ID.
`InstanceStatus` uses the instance ID.

For allocated [control entities](#control-entities), the proposer
assigns consecutive IDs from 1 per type in mutation order. A reference
to an earlier create uses its final ID before signing. Control state
retains each type's last allocated ID, initially zero, even if all its
entities are deleted. IDs and versions must never wrap.

### 3.5 Spaces

A [space](../datamodel/entities/core/space.dm) groups related entities
such as deployments, secrets and configuration values. Space 1 is the
default space. A system secret has an absent `space_id`. There is no
space 0.

A deployment, asset, plain value or secret retains its space for its
lifetime. A [cross-space move](../datamodel/protocols/client/writes.dm)
is one write. It clones the source into the destination, rewrites the
required references and deletes the source. Pins to the clone name
its new ID and version 1.

[§](#sealed-secrets) specifies how a move affects a secret's seal.

## 4. Data representation

### 4.1 Canonical encoding

Bunait defines the types and their meaning. OpenDeploy specifies the
binary encoding used for its protocol. For a declared type, each
logical value has exactly one canonical byte sequence, denoted
`enc(x)`. Independent implementations must produce identical bytes
for the same value and reject non-canonical encodings.

Fields appear in tag order. Optional fields distinguish absence from
a present value, even when that value is empty or zero. Map keys have
a defined order. Integer types constrain the range of values.
For example, a `u64` field uses a variable number of bytes.

#### Field partitions

An entity type with no `[redact]` annotations encodes as a single
record. For a **split entity**, fields start in the unredacted
partition. A `[redact]` or `[unredact]` annotation sets the partition
of a field and its descendants. The nearest annotation wins.

Each partition encodes independently as a record in a contiguous
sequence of bytes (a blob). The full mutation body carries both
blobs, even when one is empty.

A sender can therefore withhold the redacted blob and forward the
unredacted blob unchanged, without having to decode and re-encode
individual fields.

For `PlainValue(18)`, the **unredacted partition** contains the entity
ID `18` and space ID `2`. The **redacted partition** contains the key
`LOG_LEVEL` and value `info`. The optional directory ID is absent.

[Appendix E](#e-canonical-binary-encoding) specifies the encoding rules,
including [how to split and reassemble records](#split-records),
the integer encoding `V(n)` and the length prefix in `L(b)`.
[Appendix D](#split-mutation) shows the bytes of both partitions and
the resulting commitment.

### 4.2 Cryptographic primitives

#### Hashes and commitments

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
example, the [control state digest](#control-digest) is
`H("OpenDeploy/control-state/v1", enc(state))`. The [history hash](#branch-heads)
begins with the preceding history hash. Fixed-width integers
in a hash input use a different encoding from integers in a record.
For example, `BE32(300)` is `00 00 01 2c` and `V(300)` is `ac 02`.

A **commitment** binds the log to a value through a digest. A disclosed
value matches the commitment if its recomputed digest is identical
byte for byte. [Appendix D](#d-test-vectors) gives a worked example
for a split entity.

#### Signatures

| Scheme | Public key | Signature |
| --- | --- | --- |
| Ed25519 | 32 raw bytes | 64 raw bytes |
| Native ECDSA P-256 | Uncompressed point, `04` followed by the two 32-byte big-endian coordinates | 64 bytes, `r` followed by `s`, each a 32-byte big-endian integer |
| ES256 through WebAuthn | Uncompressed P-256 point, `04` followed by two 32-byte big-endian coordinates `x`, `y` | DER-encoded ECDSA pair `(r, s)` with SHA-256 |

A **signature** is the output of a signature scheme. A [write proof](#write-proofs)
also identifies the signing key and carries any data needed to check
the signature. [Appendix F](#signing-inputs) lists the messages signed
by each participant. The [custody suites](#secret-custody)
define their own proofs of correct encryption and contribution.

## 5. Laws

State laws constrain values, states and changes of state. Access laws
determine who may act. Bunait groups laws by the information needed
to check them.

### 5.1 Levels

The [`PlainValue` declaration](#declarations) contains four `laws`
blocks. Its `key` field also carries the value laws of the
[`FileName` scalar](../datamodel/entities/core/scalars.dm).

| Level | Reads | Example for `PlainValue` |
| --- | --- | --- |
| Value | One value | The configuration name must be non-empty. |
| Instance | One entity before and after a mutation | An update must preserve `space_id`. |
| Entity | Live entities of one type | Names must be unique within a space and directory. |
| Global | Several types or the log | A referenced directory must belong to the same space. |
| [Access](#access) | The author, the requested action and the state at the time of the check | An update requires both `plain_value.view` and `plain_value.write`. |

### 5.2 Declarations and identifiers

The following block from `PlainValue` declares an instance law.

{{bunait-block entities/core/plain_value laws instance}}

The block names the level. The clause `on update` selects the mutation
kind, and `immutable (space_id)` requires the old and new values to
match. A law written in `prose` has the same force as a law expressed
in Bunait syntax.

A declared state law has a stable identifier consisting of its
[module number](../datamodel/model.root), level, owner kind and number,
and law tag. For `fixed_after_creation@1` these are module 2
(`entities/core`), instance level, root type 5 and law 1. Names can
change without changing the identifier. The owner's access laws have
a separate numbering sequence, so `permissions@1` can also use tag 1.

### 5.3 Evaluation

[Access laws](#access) apply to the state before the write. The
remaining laws apply to the proposed result, with the previous version
available to laws that compare versions. The leader accepts or refuses
the write as a whole.

For example, the update to `PlainValue(18)` can change `value` while
preserving space 2. If the update also changes `space_id` to 3,
`fixed_after_creation@1` requires refusal of the entire write.

### 5.4 Refusals

A refused write changes nothing. When a law fails, the refusal
identifies that law.

*To be written:* refusal classes and the encoding of law identifiers.

## 6. Access

### 6.1 Authorisation model

Authorisation determines whether an **author** may perform an
**action** in the current state. An action can read information,
change state or both.

A **permission** is a named enum value, such as `deployment.write` or
`cluster.configure`. OpenDeploy defines {{permissionCount}} permissions
in {{permissionFamilies}} [families](../datamodel/entities/core/authz.dm).
Each permission is independent. Its meaning comes from the access laws
that require it.

OpenDeploy separates two questions.

1. **What does the action require?** [Access laws](#access-laws) state
   the conditions the author must satisfy. Some laws require the author
   to hold permissions. Others require a particular kind of author.
2. **Does the author hold a given permission on the required target?**
   The answer depends on the [grants](#grants) in force, any delegation
   and any rights the data model confers directly.

[Appendix C](#c-law-index) indexes the laws declared in the data model.
The examples in this chapter illustrate how to read those declarations.

### 6.2 Access laws

The data model declares `laws access` on operations and entity types.
The operation identified by the request or write determines which
laws apply. Its laws can impose conditions directly or refer to the
laws of the entities involved.

An access law may depend on who is acting, the mutation kind, the
stored and proposed values, or relationships between entities. It can
require several permissions together, allow alternatives or impose a
condition such as ownership. All applicable laws must hold. A write
must also satisfy the other [acceptance requirements](#acceptance-and-retries).

#### Example — Reading the laws for an update

Alice submits an update to [`PlainValue(18)`](#declarations). The
[`Client.EntityWrites@28` operation](#operations) declares one access law.

{{access Client.EntityWrites@28}}

Here, *root* means the entity type of the mutation. For this update,
the relevant declaration is [`PlainValue@R5`](../datamodel/entities/core/plain_value.dm).

{{access PlainValue@R5}}

The update therefore requires both `plain_value.view` and
`plain_value.write` on `PlainValue(18)`. Holding `plain_value.write`
alone would satisfy the permission requirement for creation, but
does not imply `plain_value.view`.

### 6.3 Permissions and scope

The **target** is the entity or context on which a permission is
checked. The **scope** of a grant rule selects the targets it covers.
An access law names the permission and target independently of how
a grant selects that target.

The permission family determines which scopes a rule can select.

| Permission family | Available scopes |
| --- | --- |
| Deployment | Named deployments, named spaces or all spaces |
| Secret, plain value, asset | Named spaces or all spaces |
| Custody | Named spaces, all spaces or the entire cluster, which adds the ingress scope and the leader scope |
| Service account | Named accounts or all accounts |
| All other families | Cluster-wide |

For an update or deletion, the stored entity determines which rules
cover it. For creation in a space, the destination space determines
the applicable scope. A rule naming existing entities cannot cover
the creation of another entity. Checks on related entities use their
own targets.

#### Example — One permission, several actions

The [observability operations](../datamodel/protocols/client/observability.dm)
require `deployment.view_logs` on a deployment to read its logs, metrics
or run reports. Those actions can be granted together. Granting them
independently would require distinct permissions.

### 6.4 Grants

A [**grant**](../datamodel/entities/core/authz_grant.dm) assigns rules
to named approved users, all approved users with optional exclusions,
or named service accounts. A grant for all users excludes service
accounts.

Each [**rule**](../datamodel/entities/core/authz.dm) allows or denies
one or more permissions of a single family within its scope. A grant
supplies rules directly or binds the scope arguments of a reusable
[template](../datamodel/entities/core/authz_grant_template.dm).

Through **delegation**, an agent acts on behalf of a user. The user
remains the author. An allow can extend to agents. A deny can cover
all use of a permission or only its delegated use.

### 6.5 Access evaluation

The state immediately before a write determines the author's access.
It includes earlier writes in the same block. A grant created by the
write cannot authorise it.

Each permission that an access law requires of a user or service
account is evaluated independently for each target.

1. Only enabled grants that include the author contribute rules.
   Each template expands using the grant's arguments.
2. A rule matches if it names the permission and its scope covers the target.
3. When an agent acts for the user, only allows with `delegation_allowed`
   apply, along with all matching denies. Otherwise all matching allows
   apply, and denies marked `delegated_only` have no effect.
4. Any applicable deny takes precedence. Otherwise the author holds
   the permission if an applicable rule allows it or the data model
   confers it directly.

The access law determines how the results combine. Different grants
can satisfy different requirements of the same action.

#### Example — Resolving Alice's permissions

Alice acts directly. Two enabled grants select her. The stored
`PlainValue(18)` belongs to space 2.

| Required permission | Grant rule | Result |
| --- | --- | --- |
| `plain_value.view` | Allow viewing plain values in all spaces | Matches space 2 |
| `plain_value.write` | Allow writing plain values in space 2 | Matches space 2 |

Both requirements for the update are satisfied. An additional rule
denying `plain_value.view` in space 2 would prevent the update even
though Alice would still hold `plain_value.write`.

### 6.6 Visibility

An entity's viewing laws determine who may see it. A read operation
specifies which entities to consider, when to evaluate those laws
and any additional conditions on the result.

Visibility in a [viewer projection](#viewer-state) depends on the
grants in force at the snapshot and at each subsequent block. A
change to a grant or a related entity can change what the viewer sees
even when the entity itself is unchanged. When access is lost, the
[viewer](../datamodel/protocols/client/state.dm) must discard the
affected records and their associated data.

#### Example — Visibility of a space

Under the [viewing law of `Space`](../datamodel/entities/core/space.dm),
Alice's permission to view plain values in space 2 also makes the
space itself visible to her. Seeing that space gives her no further
permissions on the deployments or secrets it contains.

### 6.7 Authentication boundary

Authentication establishes who is acting and on whose behalf. Access
laws use the established author and any delegation. They read no
connection, credential or proof. [§](#signing-authority) and
[§](#communication) describe how the system authenticates the author.

#### Example — Recovering an administrator

For [`Client.RecoverRootAdmin@17`](../datamodel/protocols/client/bootstrap.dm),
authentication establishes that the signers of the root approved the
request. The operation's access law then checks the author and the
account being recovered.

{{access Client.RecoverRootAdmin@17}}

The root is the author. Its authority to request recovery follows
directly from this law and requires no grant.

## 7. Writes

### 7.1 Anatomy of a write

A **write** is the atomic unit of change to the cluster's state. It
represents one operation by one author. The leader accepts or refuses
the write as a whole.

#### Proposed write

A [`ProposedWrite`](../datamodel/protocols/common.dm) describes the
changes the [author](#authors) requests. Its `ProposalHeader` names the
author, optional workload session, author time, full [operation ID](#operation-identifiers)
and request nonce. Its `ProposedMutation` entries appear in request
order and may span both partitions. The [signing rules](#signing-requirements)
determine what goes in `signature`. An ordinary [write proof](#write-proofs)
covers the header, including the operation ID, and every proposed
mutation in order.

{{write ProposedWrite}}

#### Stored write event

The leader records one [`WriteEvent`](../datamodel/block/block.dm)
per accepted write. Its `StoredMutation` entries contain the accepted
changes in order, after any [permitted transformations](#from-proposal-to-accepted-write).
The [example block](#anatomy-of-a-log) expands write 146 to show an
update to `PlainValue(18)`.

{{write WriteEvent}}

The leader copies every field of the submitted `ProposalHeader` into
`EventHeader` and retains the author's proof when present. A mixed
write has one header and one proof field. The nonce is optional in
`EventHeader` because the leader can generate a write, such as a
[consequence](#consequences), without a proposal.

### 7.2 Operations

Every write identifies the operation that caused it. The operation
determines which mutations are permitted. [Appendix B](#b-operation-registry) lists the evidence,
permitted transformations and effects for each operation, including
exchanges which produce no write under their own ID.

The [client protocol](../datamodel/protocols/client/writes.dm) declares
`EntityWrites`, the operation used in the [example block](#anatomy-of-a-log).

{{bunait-block protocols/client/writes operation EntityWrites}}

The `messages` block assigns each message a local tag and a payload
type. The `transitions` block defines the permitted order. The client
sends a `ProposedWrite` in `Request`. The server can then reply with
`Written` or `Refused`, either of which ends the exchange. The access
law requires every mutation to pass the access laws of its entity type.

#### Operation identifiers

An [operation ID](../datamodel/wire/operation_ids.dm) is a `u32`.
The high 16 bits select the partition and the low 16 bits select the
operation within it. Assignments start at 1. The full value 0 denotes
an unspecified operation in historical writes.

| Partition | Number | Source of the operation number |
| --- | --- | --- |
| Client | 1 | [Client protocols](../datamodel/protocols/client/) and the [link operation registry](../datamodel/wire/operation_ids.dm) |
| Cluster | 2 | [Cluster protocols](../datamodel/protocols/cluster/) |
| System | 3 | [System operations](../datamodel/wire/operation_ids.dm) |
| Internal | 4 | Private runtime calls |
| Control | 5 | [Control operations](../datamodel/control/write.dm) |

A write records the client, cluster or system operation that caused it.
An internal call preserves that operation ID. For example,
`Client.EntityWrites` has operation number 28 and ID `0x0001001c`.
The ID of a control operation is stated inside a
[control decision](#anatomy-of-a-control-write) and must never appear in a
write header.

The leader must reject any proposal whose `header.operation_id` does
not identify a write permitted by the exchange. This rule also applies
to unsigned proposals. A direct submission must name the invoked operation.
When an exchange carries a proposal for another operation, the [exchange
definition](../datamodel/protocols/client/links.dm) determines which IDs
it permits. For example, `CreateSignedLink` carries `CreateInvite` or
`CreateRecovery`. `CheckSignedLink` reads a registered copy after
checking proof of possession. `SubmitSignedLink` carries `AcceptInvite` or
`RedeemRecovery`. These four inner operation IDs remain in the client
partition. Retired exchange IDs remain reserved for historical events.

### 7.3 Authors

The [write header](../datamodel/block/block.dm) identifies the author
by kind and ID. It can name a user, agent, node, service account,
invite, recovery link or the root. For `User` and `Agent`, the ID is the
user's ID. The kind distinguishes a user acting in person from an agent
acting for that user, including in `TrustedLeader`. For `Root`, the ID
is the current `control_seq` for [writes of the root](#root-write-proofs)
and 0 at genesis.

New user and agent proposals omit `session`. Service accounts name the
`InstanceSession` that binds the workload to its node. A rewritten
history may retain earlier read-session handles for attribution.

Every write has an author, even when it has no individual signature.
For example, after authenticating a user the leader records a read
session. In `VerifiedWrites` the leader's block seal covers that
record. The user's login assertion is never a write proof.

### 7.4 Mutations

Each mutation changes one entity. A `ProposedMutation` describes the
requested change and a `StoredMutation` describes the accepted change.
Both logical records have two fields.

- `header@1` is a `MutationHeader`. It gives the entity type, ID,
  [mutation kind and resulting version](#identity-versions-and-lifetime).
  Only a clone has a nonzero `source_id`, identifying the original.
- `body@2` is a `MutationBody`. Its `payload` holds the
  [canonical encoding](#canonical-encoding) of the entity at that stage
  of the write, including both [partitions](#field-partitions) for a
  split entity. A delete has no payload.

A block encodes each accepted change as an
[`EncodedMutation`](#mutation-body-encoding). The logical body always
describes the complete resulting entity for a create, update or clone.
[Redacted core frames](#redacted-core-frames) have a separate delivery format.

In the [example block](#anatomy-of-a-log), the update to `PlainValue(18)`
has type number 5, kind `Update`, entity ID 18 and version 4. Its body
includes the space ID 2, the name `LOG_LEVEL` and the value `info`.

Only [`System.Prune`](#pruning) records a write with no mutations.

### 7.5 From proposal to accepted write

#### 7.5.1 Default rule

An ordinary proof covers the proposed changes. The [history hash](#branch-heads)
commits to the accepted changes. By default these are identical. The
leader preserves the header, proof, number and order of mutations,
every mutation header and every payload. An update supplies the complete
next version. A delete supplies its header alone.

{{figure od-acceptance}}

Here `S` denotes the state immediately before the write, including
earlier writes in the same block, and `W` denotes the accepted event.
For an ordinary write proof, `Q` is the ordered list of mutation hashes
in the [proposal digest](#proposal-digest). By default it contains the
[mutation hash](#branch-heads) `M` of each accepted mutation in order.

```text
Q = reconstruct(S, W)
  = [M(m) for m in W.mutations]    (default)
```

A verifier must perform both checks.

1. The verifier reconstructs `Q` from `S` and `W` and verifies the author's
   proof over the signed header, `Q` and any [signing context](#operation-specific-signing-context).
2. The verifier checks every difference between the proposed and accepted
   forms under the rules below. It must reject any other field change,
   insertion, omission or reordering, even if the proof verifies.

Reconstruction recovers the **signature input**. It need not recover
private bytes represented by commitments. The block stores no second
proposal, assignment list or record of how the leader applied these rules.

#### 7.5.2 Assigned IDs

For a create or clone with a [leader-allocated ID](#id-allocation),
the author sets both the mutation's target ID and the entity's key to
zero. The leader assigns consecutive IDs per type in mutation order.
A verifier checks that both fields contain the next ID before restoring
both zeros for the proposal digest. A clone's `source_id` and any fixed
or derived keys, such as the instance ID in `InstanceStatus`, remain unchanged.

In this example the next available `PlainValue` ID is 18.

| Field | Proposed mutation | Stored mutation |
| --- | --- | --- |
| `MutationHeader.entity_id@3` | 0 | 18 |
| `PlainValue.id@1` in the payload | 0 | 18 |
| `MutationHeader.version@4` | 1 | 1 |

The leader may return the assigned IDs in a
[`NodeReceipt`](../datamodel/protocols/cluster/writes.dm).

#### 7.5.3 References within a write

A reference to an earlier create or clone in the same write uses
`2^52 + i`, where `i` is the zero-based position of that mutation
among **all** proposed mutations. The leader resolves the placeholder
to the assigned ID only at the positions below. The verifier checks the
target type and restores the placeholder for the proposal digest.

| Operation | Permitted references |
| --- | --- |
| `AdmitAdmin` | The administrator grant and `UserKey` refer to the new `User` |
| `AcceptInvite` | The initial `UserKey` refers to the new `User` |
| `DeploymentMove` | Deployment address and volume dependencies and network policy peers refer to the cloned deployment |
| `PlainValueMove`, `AssetMove` | Deployment dependencies pin the cloned value or asset |
| `SecretMove` | Deployment dependencies and ingress certificate pins refer to the cloned secret |
| `Cluster.AcmeAttemptCertificate` | The issuance attempt pins the new certificate secret when it is created |

The author of a [move](#spaces) supplies the clone, every required
referring edit and the source deletion. The verifier checks the complete
set of edits and the proposed pins to version 1. If two grant changes
precede a deployment clone, references to it use `2^52 + 2`.
`EntityWrites` cannot use placeholders.

#### 7.5.4 Operation-specific transformations

The full operation ID selects the permitted transformation. It applies
only to the specified mutation kinds, entity types and positions.
[Appendix B](#b-operation-registry) lists the rules that apply together.
For example, deleting a secret through `EntityWrites` uses the default
rule. Moving a secret requires ID assignment, reference resolution where
applicable and a fresh guard seal.

**Custodial sealing.** In `SecretValue` (create or update),
`SecretMove` (clone) and `Cluster.AcmeAttemptCertificate` (create or
update), the first mutation is the `Secret`. For a custodial value, the
author omits the value and seal from the entity and supplies encrypted
material separately. The author commits to the placement and the
[three custody digests](#custody-digests). The leader constructs the sealed
value, binding the guard seal to the accepted secret ID. The verifier
reconstructs the [author's commitments](#author-and-leader-commitments)
by omitting only the digest of the complete redacted partition. All other proposed
mutations remain covered, including any changes to pins. A system
secret follows the same rule. Its writer seals it to the key of the
[ingress scope or the leader scope](#sealed-secrets).

**Preserving a secret.** Every `SecretPlacement` mutation updates a
`Secret` without supplying a value or seal. The leader copies the sealed
value from the preceding version. The accepted commitments must equal
the predecessor's, including the digest of the entire redacted partition.
The proposal hash uses the proposed unredacted fields and a single
commitment `H(empty)` for the empty redacted partition. The accepted
history still commits to the preserved value.

**Node binding.** In an `EntityWrites` update of a `Node`, the author
states `principal_id` as the preceding version holds it. The leader
sets the field in the stored mutation. For an active or draining member
it names the live principal that has the node's signing key. For any
other node it is absent. The verifier checks the stored value against
the control state and restores the preceding value for the proposal digest.

### 7.6 Acceptance and retries

The leader checks the proposal against the state immediately before
the write, including earlier writes accepted into the same block.
It must check the operation's permitted mutations and preconditions,
the [required evidence](#signing-requirements), [access](#access),
the applicable replay rule and
the [version of each target](#identity-versions-and-lifetime).
The proposed change must satisfy the [laws](#evaluation) as a whole.

#### Replay protection

For each new proposal, signed or unsigned, the author generates a
fresh, random 8-byte nonce in `ProposalHeader.nonce@6`. The leader
records it in `EventHeader.nonce@6`. System consequences and leader-issued read
sessions omit the nonce. A [pending agent request](#agent-approval-and-collection)
carries its own signed time and nonce. The leader copies both into the
event header and applies the same replay rule.

Within a cluster the following tuple identifies one request.

```text
(author_kind, author, author_time, nonce)
```

Unless the operation specifies an exception, the leader and verifier
must enforce both conditions.

- At acceptance, `0 ≤ block.time − author_time ≤ 300000` in milliseconds.
  For a [write of the root](#root-write-proofs) the upper bound is
  `604800000`, seven days. The signers of the root may be offline and
  sign at different times.
- No earlier accepted write may have the same request identity, including
  earlier writes in the same block. A mixed write counts once.

A refusal adds no entry to the set of accepted request identities.
After a restart or a change of leader, the same checks apply against
the accepted history.
An implementation may discard a request identity once its proposal can
no longer pass the time check. A leader that has not read the history
of the last seven days after a restart must refuse a write of the root
authored before the oldest block it read.

If a receipt is lost, the client can resend the original proposal.
A new [passkey assertion](#passkey-writes) over the unchanged proposal
preserves its request identity. The leader must never apply the same
request twice, even with a different proof. It rejects a duplicate
without returning the original receipt. A refusal alone does not
establish the outcome of the first attempt.

A fresh nonce identifies a new proposal even if the mutations are
identical. Uniqueness laws constrain the resulting state. For example,
two deployments cannot claim the same DNS label in one space.

#### Link key registration

An invitation or recovery record defines a shared policy. Each new URL
has an independent Ed25519 key pair. Before sharing the URL, the issuer
must register its public key with `Client.RegisterLinkKey` (68,
`0x00010044`). The issuer's live `UserSigningKey` signs exactly one
create with ID zero. The ordinary [replay checks](#replay-protection)
apply. The leader must reject registration through `Client.EntityWrites`
and any public key previously registered under any of the four types.

| Copy key | Parent | Required authority at registration and use |
| --- | --- | --- |
| `UserInviteKey` | `UserInvite` | Cluster administrator |
| `UserRecoveryKey` | `UserRecovery` for the specified user | Cluster administrator |
| `NodeInviteKey` | `NodeInvite` | `node.enrol` |
| `AgentSessionInviteKey` | `AgentSessionInvite` | Owner of the invitation |

The leader assigns the copy ID. The URL fragment contains the following
bytes encoded as unpadded base64url. The seed and cluster ID are 32 bytes
each. Neither requests nor the log may contain the seed.

```text
user or recovery = cluster_id || BE64(copy_id) || seed
agent            = cluster_id || BE64(invite_id) || BE64(copy_id) || seed
node             = cluster_id || BE64(invite_id) || BE64(copy_id) || seed
```

Registration consumes no use. If the receipt is lost, the issuer can
register another fresh key. All copies share the parent's expiry, status
and use count. The leader checks the parent and the [issuer's authority](#expiry-and-revocation)
at registration and at every use.

For user invitations, recovery and node enrolment, `CheckSignedLink`
identifies a copy by the intended redemption operation and copy ID.
The leader verifies the [holder's signature](#signing-inputs) before
returning the registered copy and cluster ID. A recovery response also contains the
complete target `User`, its version and live permanent keys. The recipient
must check the cluster ID, operation, copy ID and public key against
the link. The check consumes no use and may be repeated while the link
is valid. The signed check must remain private. Redemption requires a
fresh proposal signed by this copy key.

#### Node enrolment

In both trust modes, a node invitation authorises a request for
membership. The registered `NodeInviteKey` binds the copy public key,
parent invitation and issuer. The installer receives the trusted genesis
digest independently. The worker checks both the cluster ID in the link
and the ID returned by `CheckSignedLink` against this digest. It checks
the registered parent ID against the invitation before signing.
The public web endpoint has its own TLS trust configuration.

The worker derives its signing key, TLS key and WireGuard key from one
[node seed](#node-seed). The proposed `Node` states the signing key with
its scheme, the fingerprint of the TLS key, the WireGuard public key and
an [enrolment signature](#signing-inputs) by the signing key over the
cluster, the invitation and all three keys. The copy key signs the
complete `EnrollmentRequest` proposal. The leader must verify both
signatures and the certificate request, whose key must have the stated
TLS key fingerprint. The copy key proof and the enrolment signature
both enter the log, and a verifier checks them at replay. The signing
key, the TLS key fingerprint, the WireGuard public key, the invitation
and the enrolment signature of a `Node` never change. Only a
[leader replacement](#leader-replacement) gives the leader's node other keys.

The leader records one use of the invitation in the immediately
following `ConsumeNodeInvite` write. A separate approval admits the
pending node. The worker displays the
[fingerprint of its signing key](#node-seed), which the approver can
compare with the pending node.

Each successful `EnrollmentStatus` response contains the node certificate,
the internal CA certificate and the [control sequence](#control-sequence)
from genesis or the pinned checkpoint through the serving control head. The same response applies when a
worker resumes collection after a restart or
[recovers after CA rotation](#member-certificate-recovery). The worker verifies the
[control sequence](#cluster-ca-and-detached-verification), compares the CA
public key fingerprint with the authenticated policy and checks that the
node certificate chains to that CA and names its local TLS key. It saves
the verified chain before completing enrolment and using mutual TLS.

These checks apply even to workers that receive projections alone.
The [verification policy](#verification-policy) and local requirements determine
the additional block history a participant needs.

### 7.7 Consequences

A consequence is a separate `System` write with its own header, author
and global write number. The leader records it after the triggering
write in the same block. The triggering signature covers only the
author's proposal. The verifier checks the consequence against its
trigger and the state at its own position.

For example, accepting an invitation with one initial key produces
two consecutive writes.

| Position | Author | Operation | Mutations |
| --- | --- | --- | --- |
| `n` | User invitation | `Client.AcceptInvite` | Creation of the locked user and its initial key |
| `n + 1` | Leader | `System.ConsumeUserInvite` | Increment of the invitation's use count |

The assigned user ID and the reference from its key belong to write
`n`. The increment belongs to write `n + 1`. A missing or misplaced
mandatory consequence invalidates the block even when the invitation
proof verifies.

[Appendix B](#b-operation-registry) identifies companion writes. Each
must satisfy its trigger's conditions and ordering rules. Where the
protocol permits a choice, such as which instances to schedule, the
verifier checks the result against the laws without repeating the
leader's decision process.

### 7.8 Acknowledgement

*To be written:* when the leader may acknowledge and publish a write.

## 8. Blocks

### 8.1 Structure

A [`Block`](../datamodel/block/block.dm) contains `block_seq@1`,
`epoch@2`, a non-empty ordered list `writes@3`, `time@5` and `seal@6`.
Each entry in `writes` is one [stored write event](#stored-write-event).

In block format 5 each mutation carries its header and, except for
deletes, the [full body](#mutation-body-encoding). The author signs
the proposal where required. The history hashes commit to the accepted
mutations and the state roots commit to the resulting state. These
inputs are independent of the physical representation of a mutation
in a block.

#### Core and Reported state

Each mutation belongs to the [partition of its entity type](#a-1-entity-catalogue).
A write's mutations determine which partitions it affects. The write
header carries no partition tag.

| Write | Mutations | Histories that include the event |
| --- | --- | --- |
| Core-only | All in Core | Core |
| Reported-only | All in Reported | Reported |
| Mixed | At least one in each partition | Both |

The reserved [prune operation](#pruning) is the sole exception. It
has no mutations and affects both partitions by definition.

The **core history** consists of every write affecting Core, in global
order. The **reported history** follows the same rule for Reported.
A [**core subscriber**](#redacted-core-frames) receives the core history
with field redaction. It receives every mutation of a mixed write,
including those affecting Reported.

A mixed write takes effect atomically in its original mutation order.
Both histories commit to the same complete event at the same global position.
The [proposal digest](#proposal-digest) covers all proposed mutations
in order, regardless of partition.

#### Time and ordering

`block_seq` and `write_seq` are unsigned 64-bit sequence numbers.
Both start at 1 and continue across epoch boundaries. `block_seq`
advances by one per block and `write_seq` by one per write, including
a mixed write. Mutations share their write's position.

The seal records the last global `write_seq` in the block. For a block
of `n` writes, `seal.write_seq` must equal the preceding block's last
position plus `n`. The position before genesis is zero.
The write at zero-based index `i` has position `seal.write_seq − n + 1 + i`.

Block `time` and `author_time` are signed 64-bit counts of milliseconds
since 1970-01-01 00:00:00 UTC. The leader assigns one acceptance time
to all writes in a block. Block time must never decrease. The author
supplies the time in the write header. Sequence numbers determine
log order, including when timestamps coincide or clocks disagree.

A change takes effect at the block time of the write that made it.
For example, the effective time of a revocation is the
acceptance time of the first revoked version. The [materialised metadata](../datamodel/materialised/write_metadata.dm)
records the block time and write position separately from the author time.

### 8.2 Mutation body commitments

The [history hash](#branch-heads) incorporates a body commitment `C`
for each mutation, derived from its [full body](#mutation-body-encoding).
The full block stores neither `C` nor a separate list of commitments.

`U` denotes the canonical bytes of the unredacted partition or the
entire unsplit record. For a split record, `R` denotes the canonical
bytes of the redacted partition. The ordered list `commitments`
begins with `H(R)`, followed by any [custody digests](#custody-digests).
An empty `R` still contributes `H(empty)`. The hash input `B` consists
of the tag and length of a bytes field numbered 1 followed by `U`.
A present empty `U` gives `B = 0a 00`.

```text
B = 0a followed by L(U)

Delete     C = H(empty)
Unsplit    C = H(B)
Split      C = H("OpenDeploy/parts/v2", H(B), commitments...)
```

For the update to `PlainValue(18)`, the only element of `commitments`
is `H(R)`, which covers `LOG_LEVEL` and `info`. [Appendix D](#split-mutation)
computes `C` for this update.

### 8.3 Branch heads

Each partition has a [`StreamHead`](../datamodel/block/block.dm) with
two commitments, a running history `hash` and a `state_root`. Before
genesis each digest is 32 zero bytes. A branch that no write affects
keeps its previous head.

Each accepted mutation has a hash `M` and each event has a hash `E`,
both computed under the [hash conventions](#hashes-and-commitments).
`E` covers **every** mutation in list order, even for a mixed write.
The contribution `P` depends on the evidence in `WriteEvent.signature`
under the [signing requirements](#signing-requirements).

| Evidence | Contribution `P` |
| --- | --- |
| Ordinary `WriteProof` | Hash of the [canonical write proof](#canonical-write-proof) |
| Raw contribution signature on `Cluster.AcquireCustody` | Hash of the 64 signature bytes |
| [`RootWriteProof`](#root-write-proofs) on a write of the root | Hash of the stored bytes of the encoded proof |
| Absent field | `H(empty)` |

```text
M = H(H(enc(mutation_header)), body_commitment)
E = H(H(enc(write_header)), M..., P)
```

[§](#mutation-body-commitments) defines `body_commitment`. Each branch
includes all writes affecting it in block order. Each write contributes
a pair `W` consisting of its global position and complete event hash.
The branch tag is 3 for Core and 4 for Reported.

```text
W    = BE64(write_seq) || E
hash = H(previous_hash, BE32(tag), BE64(block_seq), BE64(time), W...)
```

For example, [block 42](#anatomy-of-a-log) follows write 145. Its
four writes contribute to the two histories as follows.

| Position | Write | Core history | Reported history |
| --- | --- | --- | --- |
| 146 | Core-only | `W146` | — |
| 147 | Reported-only | — | `W147` |
| 148 | Mixed | `W148` | `W148` |
| 149 | Reported-only | — | `W149` |

Both branches use the same bytes for `W148`. A core subscriber receives
writes 146 and 148 with their original positions. It can reconstruct
the core history hash and check the seal at position 149. [Appendix D](#branch-heads-and-block-seal)
gives the intermediate digests for a test case with these positions.

### 8.4 State roots

The **state root** commits to the partition's
[minimum materialised state](../datamodel/materialised/min_materialised_state.dm).
The root commits to retained versions, write metadata, next IDs and prune
counts. Each version belongs only to its entity type’s partition, even
when a mixed write produced it. Projections and indexes do not contribute.

For this draft, [Appendix F](#state-root-calculation) specifies the
provisional calculation used by format 5. A verifier needs the full
values to recompute it. A redacted consumer can authenticate a signed
head without recomputing the state root.

### 8.5 Block seal

The **block seal** records the final global `write_seq` and both branch heads.
When signing the seal, the leader signs the following 32-byte digest
with Ed25519, using the key named in the [leader assignment](#leadership-and-handover).

```text
H(cluster_id, BE64(epoch), BE64(block_seq), BE64(write_seq),
  H(enc(core_head)), H(enc(reported_head)))
```

The digest has no domain prefix. The leader's signature is required in
`VerifiedWrites` and on a [leader replacement](#leader-replacement)
in either mode. Otherwise it is optional in `TrustedLeader`. The
verifier must check any supplied signature.

The signature binds the leader to both histories and states, including reported-only
events and leader-generated consequences. It establishes which changes
the leader recorded. An independent author's [write proof](#write-proofs)
is separate evidence about the proposal.

### 8.6 Genesis

**Genesis** is block 1. It opens epoch 1. Its first write is
`System.ApplyControl` with author kind `Root` and author ID 0, the
reserved author of the founding writes. This write creates version 1 of
`ControlWrite`, the **founding decision**. Its position alone identifies
it. The verifier checks it against the [trust anchor](#trust-anchor).
`System.BootstrapAccess` by the same author creates the first
[guard key](#secret-guard) and its recovery copy in block 1.

### 8.7 Pruning

The protocol reserves `System.Prune` for finite retention.
The current implementation supports only indefinite retention.
Only a prune block removes versions from the minimum materialised state.
It contains a single leader-signed `System.Prune` with no mutations.
Its author time equals block time. It advances both histories at the same
global position.
The [retention rules](../datamodel/materialised/retention.dm) select what
it removes. Every [control decision](#control-sequence) and its signatures
remain available for replay from genesis.

## 9. Control sequence

The **control sequence** is a small, independently verifiable log nested
within the main event log, with its own entity model. It defines the
foundations of trust within the cluster, including who leads it, who may
hold secret material and who has the authority to change these
arrangements. Every participant receives the full control sequence
from its [trust anchor](#trust-anchor) and can verify it independently
without receiving the wider event log.

### 9.1 Control entities

The **control state** describes the cluster's current trust
relationships. Each participant reconstructs it by replaying decisions
that create, update or delete the following entities.

| Responsibility | Entity | What it records |
| --- | --- | --- |
| Identity | [`ControlPrincipal`](#type-ControlPrincipal) | A participant's signing key and scheme |
| Authority | [`RootSigning`](#type-RootSigning) | Root signers and the threshold they must meet |
| Authority | [`ControlGrant`](#type-ControlGrant) | Changes a principal may authorise |
| Leadership | [`LeaderAssignment`](#type-LeaderAssignment) | The leader and the block from which its epoch resumes |
| Leadership | [`StandbyAssignment`](#type-StandbyAssignment) | A principal serving as a standby |
| Distribution | [`DistributorAssignment`](#type-DistributorAssignment) | A trusted source of projections |
| Custody | [`CustodyEntitlement`](#type-CustodyEntitlement) | Scopes whose keys a principal may hold |
| Recovery | [`WrappingRecipient`](#type-WrappingRecipient) | A public key and scheme for offline recovery |
| Recovery | [`RecoveryPolicy`](#type-RecoveryPolicy) | The selected custody and guard recipients |
| Verification | [`VerificationPolicy`](#type-VerificationPolicy) | Write trust mode and minimum verification levels |
| Cluster identity | [`ClusterIdentity`](#type-ClusterIdentity) | The internal CA fingerprint and founding nonce |

Genesis establishes a single leader assignment, root signing policy,
recovery policy, verification policy and cluster identity. Later
decisions can update these five entities but cannot remove them.

### 9.2 Principals and appointments

A **principal** is a stable identity in the control sequence. Its
public signing key authenticates its actions and must be unique among
live principals. Appointments and grants refer to the principal by ID,
so they survive a change of signing key.

An appointment gives a principal a responsibility. A grant lets the
principal authorise specific changes. For example, a standby can take
over as leader, but its appointment alone gives it no authority to
approve that promotion. A [recovery recipient](#recovery-recipients)
needs only a wrapping key and can remain offline.

A participant can resolve every principal from control alone. An
external administrator can sign decisions without enrolling a node.
Where a principal is bound to a `Node`, the binding is one-to-one.
Both records carry the same signing key and a key change updates both
in one outer write. A full verifier also checks the node binding.
Enrolling a worker grants no control role.

{{figure od-principal}}

Each standby or distributor appointment, grant and entitlement has
its own ID and always names the same principal. A principal can hold
one of each at a time. Amending a grant or entitlement preserves its
ID. Revoking and granting it again allocates a new ID.

| Decision concerning principal 42 | Entitlement ID | Resulting version |
| --- | --- | --- |
| Grant space 7 | 17 | 1 |
| Extend coverage to space 8 | 17 | 2 |
| Revoke the entitlement | 17 | 3, deleted |
| Grant space 7 again | 23 | 1 |

An outstanding request under entitlement 17 cannot be completed under
23. A verifier checks earlier uses of entitlement 17 against the state
at the time.

### 9.3 Anatomy of a control write

The main event log records the entire control sequence as one Core
entity, [`ControlWrite`](#type-ControlWrite). Its single instance is
created at genesis and updated with each subsequent decision.

Each version is itself a write. It records one decision as an ordered
list of mutations to control entities, much like a
[`ProposedWrite`](#proposed-write) in the main log. After genesis,
each decision carries signatures over a [control head](#control-digest)
that links it to its predecessor. Replaying these versions produces
the [materialised control state](#type-ControlState). The control
entities have no separate entries in the main log.

| Layer | Operation | Where the ID is stated |
| --- | --- | --- |
| Exchange that submits the decision | [`Client.SubmitControl`](../datamodel/protocols/client/bootstrap.dm) | Opening of the exchange |
| Write in the main event log | [`System.ApplyControl`](../datamodel/wire/operation_ids.dm) | Write header |
| Decision in the control sequence | [`Control.EntityWrites`](../datamodel/control/write.dm) | `ControlChanges.operation_id` |

A decision can reach the leader without `Client.SubmitControl`.
The two log operations stay the same. `Control.EntityWrites` allows
any valid combination of control mutations that the signers can
authorise together. `System.ApplyControl` commits the decision and its
operational effects in one write. Only the outer write occupies a
position in the main log.

In the first write of block 21, a grantee with `ManageDistributors`
replaces a distributor. The decision registers a new principal, ends
the old appointment and appoints the new principal. The two ordinary
writes that follow in the same block leave control state unchanged.

{{figure od-control-write}}

### 9.4 Control sequence and leadership epoch

The **control sequence number** (`control_seq`) is the version of
`ControlWrite`. It starts at 1 and advances once per accepted decision,
regardless of the number of nested mutations. Ordinary writes leave
it unchanged.

The **leadership epoch** is the version of `LeaderAssignment` within
control. A decision [opens an epoch](#leadership-and-handover) exactly
when it updates `LeaderAssignment`, which happens only when the leader
or the leader's signing key changes. The global
[write sequence](#time-and-ordering) counts every write in the main log.

| Global `write_seq` | Event | `control_seq` after the event | Leadership epoch |
| --- | --- | --- | --- |
| 1 | Found the cluster with A leading and B on standby | 1 | 1 |
| 2–40 | Provision access, establish keys and accept ordinary writes | 1 | 1 |
| 41 | Grant a custodian access to space 7 | 2 | 1 |
| 42–68 | Accept ordinary writes | 2 | 1 |
| 69 | [Replace a distributor](#od-control-write) | 3 | 1 |
| 70–71 | Accept an entity write and a node report in the same block | 3 | 1 |
| 72 | [Promote B and appoint A as a standby](#od-handover) | 4 | 2 |

A seals block 21 at write 71, still in epoch 1. B opens epoch 2
with block 22. Its only write is the promotion at write 72.

A control reader needs only the four versions of `ControlWrite` in
this example. A full verifier also checks their positions, the
surrounding writes and the operational effects of each decision.
Both readers derive the same [control head](#control-digest).

### 9.5 Trust anchor

A verifier starting at genesis obtains the **cluster ID** independently
of the history it checks. This ID is the [control head](#control-digest) at
sequence 1. It stays fixed when leaders, keys or the cluster CA change.
A participant joining later can instead pin a [checkpoint](#control-checkpoints).

The founding decision applies to empty state. It creates the initial
principals, policies, appointments, recovery recipients and cluster
identity. The founder chooses a fresh, immutable 32-byte random nonce for
`ClusterIdentity` so clusters founded with the same keys have distinct
IDs. Genesis has no control signatures. The verifier applies the
decision, checks the laws and rejects the history if the resulting
head differs from the pinned cluster ID.

#### Root bundle and phrase

Before genesis the founder prepares a public [`RootBundleFile`](#type-RootBundleFile).
It lists the root signers, their threshold and the custody and guard
wrapping recipients. Every listed signer [signs the bundle](#control-sequence-commitments).
The installer verifies all signatures and creates the corresponding
control entities at genesis. The bundle itself stays outside the log.

A small installation can [derive](#key-derivation-domains) a single
root signing key and two independent wrapping keys from one 24-word
phrase. An operator can also supply separate keys and multiple signers.
The phrase and private keys stay outside the log. After rotation the
original phrase still derives only the original keys.

### 9.6 Control authorisation

For every successor the verifier checks the entire decision against the
**preceding** control state. It accepts either the root threshold or one
grantee whose permissions cover every change. A newly issued grant cannot
authorise its own creation. A role assignment by itself grants no power
to change control.

The [root signing policy](#type-RootSigning)
names distinct principals and a threshold from 1 to the number of
signers. Count distinct valid `Root` signatures under the preceding
keys. Reject unknown signers, duplicate signatures for the same principal
and role, invalid signatures and unauthorised roles. Each principal uses
its recorded [signature scheme](#signature-schemes).

The root threshold can authorise any valid decision. Only that threshold
can change grants, replace a principal's key, remove a principal, change
root signing or verification policy, manage recovery recipients and
their selection, or replace the cluster CA. No live reference may dangle
in the resulting state.

Changing the root signers, their signing keys or the threshold also
requires `IncomingRoot` signatures reaching the resulting threshold under
the resulting keys. They prove possession. They contribute nothing to
the preceding threshold. A retired root signing key cannot be reinstated.

#### Delegated control permissions

A delegated decision carries a single `Grantee` signature. Its
`ControlGrant` lists a nonempty set of permissions. Grantees cannot
pool permissions or delegate them further.

| Permission | Permitted effect |
| --- | --- |
| `Promote` | Exchange the leader and a standby from the preceding state, preserving membership |
| `ManageStandbys` | Create and delete standby assignments |
| `ManageDistributors` | Create and delete distributor assignments |
| `ManageCustodyEntitlements` | Create, update and delete custody entitlements |

The verifier checks the combined effect. A promotion updates the leader,
deletes the incoming leader's standby assignment and creates one for the
outgoing leader. That exchange needs only `Promote`. Changing membership
as well requires `ManageStandbys`. A grantee may create a fresh principal
alongside a permitted appointment or entitlement for that principal in
the same decision. It cannot replace an existing principal's key.

A customer can give a hosting provider `Promote` and `ManageStandbys`.
The customer root may revoke even the last grant without the provider's
signature. Revocation leaves the provider's appointments and previously
delivered material intact. To move to self-hosting, the customer can
provision a standby, verify that it has caught up, then promote it,
remove provider appointments and revoke the grant in one decision.
Departures require the [corresponding rotations](#rotation-after-a-leader-or-standby-leaves).

### 9.7 Applying a control write

1. **Prepare.** The proposer starts from the verified head and assigns
   the [final IDs](#id-allocation) and versions. Each decision changes
   an entity at most once, by create, update or delete. The
   [ordinary version rules](#identity-versions-and-lifetime) apply.
2. **Sign.** Each signer independently applies the changes, checks the
   resulting state and signs the same [control head](#control-digest).
3. **Submit.** Anyone can relay a signed decision through
   `Client.SubmitControl`, except a [leader replacement](#leader-replacement)
   or [CA rotation](#cluster-ca-rotation). The leader checks the decision
   and signatures against its accepted state. If the control head has
   advanced, the proposer must prepare a fresh decision. Ordinary writes
   can proceed unless they invalidate a precondition.
4. **Commit.** The resulting leader's node authors `System.ApplyControl`
   as the first write of a block. No other control write may follow
   in that block. The first mutation stores the signed `ControlWrite`
   unchanged. The remaining mutations
   apply all [required operational effects](#operational-effects-of-control)
   atomically. The outer write carries no nonce or additional proposal
   signature. Its [event hash](#branch-heads) covers the signed decision.
5. **Apply.** The resulting policy governs the rest of the block and
   its seal. A [leadership change](#leadership-and-handover) requires
   a block of its own. A verifier advances its accepted state only
   after every check succeeds.

### 9.8 Independent verification

A reader can verify the sequence from the pinned [cluster ID](#trust-anchor)
or a trusted checkpoint using only consecutive versions of `ControlWrite`.

#### Control digest

Each decision commits to its predecessor, its sequence number, its
ordered changes and the resulting state. This commitment is the
**control head**. Two readers that derive different versions or
allocation counters will compute different heads.

For each successor the reader checks that the operation is
`Control.EntityWrites`, applies the mutations to a candidate state and
checks its laws and references. It [computes the new head](#control-sequence-commitments)
locally and checks the signatures against the [required authority](#control-authorisation).
The reader rejects gaps, rollbacks, forks conflicting with its accepted
prefix and prohibited reuse of retired keys or CA fingerprints.

A verified sequence establishes continuity and authority from the pin.
It cannot prove that a peer disclosed the latest decision or that no
competing successor exists. Checking a handover against the preceding
block, verifying seals and checking operational effects also require
[operational history](#history-verification).

#### Control checkpoints

An operator can pin the sequence number and [digest](#control-sequence-commitments)
of a [`ControlCheckpoint`](#type-ControlCheckpoint). The participant
checks the digest before trusting any field, including the cluster ID.
The checkpoint identifies the block containing the pinned decision.
The reader then [receives the decisions that follow](#control-sequence-delivery).

| Checkpoint data | Use on resumption |
| --- | --- |
| Cluster ID, `control_seq` and control head | Identify the cluster and the exact predecessor of the next decision |
| Accepted block reference | Locate the corresponding boundary in operational history |
| Materialised entities and their versions | Resolve current authority, the leadership epoch with the block it resumes from, and update preconditions |
| Per-type allocation counters | Prevent reuse of deleted IDs |
| Seen and retired member keys, retired root keys and retired CA fingerprints | Apply restrictions that live state alone cannot reconstruct |

Replay starts at `control_seq + 1`. It must produce the same decisions
and heads as replay from genesis through the same history. A checkpoint
pin entrusts the prefix to whoever established that pin. It supplies
no proof of earlier operational writes.

### 9.9 Leadership and handover

The leader and standbys are distinct principals. A change of leader
or of the leader's signing key requires a new version of
`LeaderAssignment`. Only these changes open a new epoch.

Every update of `LeaderAssignment` must include `resume_from`. It names
the last block of the preceding epoch by its block sequence, final
global write sequence and the hashes of both complete branch heads.
The founding decision omits `resume_from` because the first epoch has
no predecessor. A reader can find the current epoch’s starting point in
the materialised assignment or a [checkpoint](#control-checkpoints).

The incoming leader records the update in the **first block of the new
epoch**. Its only write is the `System.ApplyControl` that carries the
decision and all required operational mutations.
At genesis the founding decision creates `LeaderAssignment`, so other
writes may follow it in block 1.

In the example below, A seals block 21. A grantee with `Promote` at
control sequence 3 then signs the decision to promote B. Its
`resume_from` refers to the already sealed block 21. B records the
decision in block 22 and seals it. Ordinary writes can resume at
write 73 in block 23.

{{figure od-handover}}

The verifier checks all four values of `resume_from` against the
immediately preceding block. It verifies that block's seal and
the decision's signatures under the outgoing policy. The resulting
policy governs the new block and its seal. Block and write sequences
continue across the boundary.

A standby taking over needs the accepted history and the
[control material](#control-material). The handover identifies the
history to extend. Operators must also fence a former writer. A higher
epoch alone cannot prevent another machine from extending an older head.

#### Leader replacement

Replacing a leader's signing key under the same principal requires root
authorisation, a principal update and an explicit `LeaderAssignment`
update, which states `resume_from` as at any other
[change of epoch](#leadership-and-handover). The replacement key must be
fresh. A retired member key cannot return. For a linked node,
replacement from a new [node seed](#node-seed) also updates its TLS
fingerprint and WireGuard public key, and clears stale inventory. Under
TDH2a the same write can replace every live pair with the pairs of the
incoming machine, whose [proofs](#custodian-pairs) cover the control
head before the decision. The incoming leader signs the replacement
block in both trust modes. Key replacement alone removes no member.

A decision that updates both `LeaderAssignment` and the principal
it names must include [`changes.effects`](#control-sequence-commitments).
All other decisions omit it. The full verifier reconstructs the
operational mutations and checks this commitment. A control reader
can verify the signatures covering it without receiving those mutations.

### 9.10 Custody entitlements

A custodian with an authenticated key for space 7 can use control
alone to decide whether another principal may hold it. Releasing a
secret to a workload also requires [operational evidence](#secret-releases)
about that workload and the secret.

Control determines **who may hold** material. Core records **which
material exists**, including epochs, commitments, pairs and recovery
copies. A scope follows the resource across key rotations.

| Material | Eligible holders |
| --- | --- |
| `Space(id)` | Principals entitled to that space or to all spaces |
| `Ingress` | Principals entitled to the single cluster-wide scope for automatically issued ACME keys |
| `Leader` | Leader and standbys by role |
| Guard versions and the leader side of live TDH2a pairs | Leader and standbys by role |

A [custody entitlement](#type-CustodyEntitlement) selects
a nonempty set of non-overlapping scopes. `AllSpaces` covers current and
future spaces and excludes ingress. `ExactScope` selects one space or
ingress. No selector grants the leader scope. Creating a space implicitly
defines its scope and reserves its first key epoch in Core without
changing the control sequence.

Coverage includes **every retained epoch** of each selected scope, even
those established before the grant.
A change of entitlement takes effect on acceptance. Losing coverage
can require [new epochs or retired pairs](#key-epochs) in the same write.
A report of possession can prompt a [transfer](#key-material-transfers)
but cannot authorise one or prove erasure.

### 9.11 Recovery recipients

A principal authenticates actions. A [wrapping recipient](#type-WrappingRecipient)
publishes a public key so a holder can create a recovery copy while the
recipient is offline. A recipient needs no signing identity and acquires
no control permissions. `RecoveryPolicy` selects two recipients.

| Purpose | Scheme | Coverage |
| --- | --- | --- |
| Custody | HPKE with X25519 | Each retained custodial key, including the leader scope |
| Guard | ML-KEM-768 with X25519 | Each retained guard key version |

A recipient starts at version 1. Replacing its wrapping key advances
its entity version. Selecting a different recipient changes the policy.
A recipient can be deleted only if the resulting policy no longer
names it. Each [recovery copy](#recovery-copies) identifies the material,
recipient ID and recipient version.

Root signing, recovery wrapping keys and operational key generations
rotate independently. They can change together when each change has
its required authority. Changing only the root signers leaves the
recovery destinations intact. Changing a recovery destination takes
effect on acceptance, even when existing material still needs new
copies. Neither change by itself creates a new operational key epoch.
The [reconciler](#recovery-copies) tracks outstanding copies. Accepting
a rotation, completing coverage and testing recovery are separate steps.

### 9.12 Verification policy

[`VerificationPolicy`](#type-VerificationPolicy) determines what evidence
the cluster must produce and how much each participant must verify.

#### Trust modes

The write trust mode takes effect in the block that accepts it. Both
modes require control authorisation and the same signatures on new
proposals and releases. `TrustedLeader` relies on the leader's admission
checks for ordinary writes. In `VerifiedWrites` a full verifier also
checks each required author proof against the preceding state, including
reported-only writes. The [evidence table](#evidence-by-trust-mode)
compares the requirements for each kind of write.

#### Participant verification levels

The policy sets separate minimums for workers and custodians. The
levels are `Projection`, `Redacted`, `Entities` and `AuthenticatedReplay`.
Even the first requires verification of the control sequence. A
participant must meet the requirements of all its roles
and any stronger local requirements. If it cannot obtain the evidence,
it must refuse the role. A policy downgrade cannot weaken a local pin.
A distributor assignment identifies a trusted source of projections.
It cannot establish that the recipient has verified the underlying log.

A participant's [history mode](#history-modes) determines what it
receives and [which claims it can check](#guarantees-and-limitations).

#### Changes of trust mode

Only the signers of the preceding root can change the mode, in either
direction. An upgrade to `VerifiedWrites` takes the permanent
credentials and member keys at the accepted parent block as its
starting point. It gives no new evidence about how those keys were
admitted or who made earlier writes.

The upgrading `System.ApplyControl` write must revoke every unrevoked
`UserSigningKey` and `AgentSigningKey` at block time and delete every
`InstanceSession`. The verifier checks the complete set. Read sessions
and permanent credentials survive. New temporary signing authority
requires a fresh delegation.

After a downgrade, the verifier still checks earlier blocks under
their original policies. A later upgrade must establish a new starting point.

### 9.13 Cluster identity and certificates

The cluster ID stays fixed for the life of the cluster. Its internal
certificate authority (CA) can change.

#### Cluster CA and detached verification

`ClusterIdentity.cluster_ca_fingerprint` is the SHA-256 digest of the
internal cluster CA public key encoded as DER `SubjectPublicKeyInfo`.
The leader uses that CA for member and server certificates. Renewing
a certificate leaves the pin unchanged. Even a worker receiving only
projections verifies the control sequence and checks the CA against
the resulting pin before trusting the connection.

Only the root threshold can authorise a [CA rotation](#cluster-ca-rotation).
It changes the fingerprint and replaces the internal credentials in
one write. The founding nonce, cluster ID and leadership epoch stay
fixed. A disconnected member checks the new pin before accepting a
[replacement certificate](#member-certificate-recovery).

## 10. Signing authority

### 10.1 Authors and signing keys

The [write header](#authors) identifies the **author**. The [write
proof](#write-proofs) identifies the **signing key** within the key
type determined by the operation, author and proposed changes.
A key ID alone does not identify its type.

| Author | Signing key | Binding to check |
| --- | --- | --- |
| Root | Signers named by [`RootSigning`](#control-authorisation) | The author ID names the current `control_seq` for a root write |
| User acting directly | `UserKey` | Permanent credential of the active user |
| User with temporary authority | `UserSigningKey` | User and authorising `UserKey` |
| User represented by an agent | `AgentSigningKey` | User and authorising `UserKey` |
| Node | `Node.signing_key` | Recorded member and its active or draining membership |
| Service account | Public key in `InstanceSession` | Instance, node and service account bound by the session |
| User invite, node invite or recovery link | `UserInviteKey`, `NodeInviteKey` or `UserRecoveryKey` | Registered copy key for that specific link |
| Agent invitation | `AgentSessionInviteKey` | Live request for one agent key under an open invitation |

Signing authority establishes which key may represent the author.
[Access rules](#access) separately determine which actions the author
may take, including any limits on an agent's delegation.

#### Node seed

A node keeps one **node seed** of 32 random bytes and
[derives](#key-derivation-domains) its three keys from it. The seed
never leaves the node.

| Key | Use | Recorded in the `Node` |
| --- | --- | --- |
| Signing key, Ed25519 | Signs the node's writes, requests for key material and, for a leader, block seals | `signing_key`, with its scheme |
| TLS key, ECDSA P-256 | Authenticates the node in cluster mutual TLS | `reported.tls_key_fingerprint`, the SHA-256 digest of the public key encoded as DER `SubjectPublicKeyInfo` |
| WireGuard key, X25519 | Carries the cluster network | `reported.wg_public_key` |

A [`NodeSigningKey`](../datamodel/entities/core/node.dm) states a
scheme and a public key. Ed25519 is the only scheme. The certificate
request of a node carries the TLS key fingerprint in lowercase
hexadecimal as its common name.

An operator identifies a node by the fingerprint of its signing key.
The fingerprint is the first 16 bytes of the following digest, shown as
eight groups of four hexadecimal digits joined by `-`.

```text
H("OpenDeploy/node-key-fingerprint/v1", enc(signing_key))
```

### 10.2 Delegation

For every required author proof, the verifier establishes a chain of
valid bindings back to [genesis](#trust-anchor) or the most recent
[upgrade](#changes-of-trust-mode). It checks each admission or delegation
against the state immediately before the write that established it.
A key created by a write cannot authorise its own creation. The verifier
may retain checked bindings as it advances through the history.

An endorsement is checked when the credential is admitted. A delegation
requires the parent credential to remain live.

- **Administrators.** The signers of the root sign the initial user,
  credentials and administrator grant. For recovery they sign replacement
  credentials for an existing administrator.
- **Users.** An administrator approves a pending or recovering user
  with a permanent key. The approval binds the user's existing credentials
  through the [admission digest](#operation-specific-signing-context). An active user may
  endorse another permanent credential of their own.
- **Temporary user keys.** A permanent credential signs the temporary
  public key, user and lifetime. A [login](#user-login) alone
  confers no signing authority.
- **Agents.** A temporary user key approves the agent's public key.
  The agent proves possession on collection. Its later signatures
  represent the approving user within the recorded delegation.
- **Nodes.** The nodes of the leader and the standbys derive their
  initial bindings from the [control sequence](#control-sequence). A worker enrolment
  request supplies a node signing key and proves it with the
  [enrolment signature](#node-enrolment). Approval activates the
  pending member.
- **Workloads.** The workload generates a key pair. Its node signs the
  creation of an [`InstanceSession`](../datamodel/entities/core/instance_session.dm)
  binding the public key to the instance and service account. The
  workload signs subsequent writes. The service account holds no
  separate long-lived signing key.
- **Invitation and recovery links.** The issuer's temporary user key signs [registration](#link-key-registration)
  of a copy key. The holder signs redemption with that copy key.

### 10.3 Expiry and revocation

Key validity depends on block time and the state immediately before
the write, including earlier events in the block. A revoked or expired
key, or one whose required binding no longer holds, is invalid for that
write. Later revocation leaves earlier proofs verifiable.

An ordinary user or agent signature requires an active user, an
`Active` signing key and a live parent `UserKey`. Revoking the parent
immediately invalidates its delegated keys. A recovery link is usable
only while `Active` and unexpired. Redemption changes its status to
`Redeemed`, which is final, as is `Revoked`.

A [registered copy](#link-key-registration) survives sign-out, expiry
and revocation of the temporary key that registered it. That key's
immutable binding identifies the user and permanent `UserKey`. Both must
still be active and the user must still have the required authority.
Revoking the permanent key disables copies registered through it.
Revoking the parent invitation or recovery disables all its copies.

An instance session requires its recorded service account, a live
member node, an instance that has not reached `Finalized` and a
session age below 12 hours.

#### Lifetimes

The lifetime of a session or temporary key runs from the acceptance
time of its first `Active` version. Its duration in milliseconds must
be positive and must not exceed the applicable maximum. The session or
key is unusable at or after `activation_time + lifetime`. Expiry requires
no write. Resuming a connection never extends a lifetime.

| Record | Start | Maximum lifetime |
| --- | --- | --- |
| `UserSession` | Login | 48 hours |
| `UserSigningKey` | Key creation | 12 hours |
| `AgentSession` bearer | Collection | 6 hours |
| `AgentSigningKey` | Key activation | 6 hours |

Each deadline is independent. The leader may return a computed
`expires_at` to a client. A verifier can derive each signing key's
deadline from core history alone.

#### Agent approval and collection

The owner creates an [`AgentSessionInvite`](../datamodel/entities/core/agent_session_invite.dm)
with an expiry and request limit. Each new prompt or link registers an
[`AgentSessionInviteKey`](../datamodel/entities/core/agent_session_invite_key.dm).
The URL fragment is `#invite=ai_` followed by the
[encoded copy](#link-key-registration). A holder may reuse the same
link to request another session.
Each request needs independent approval.

The agent generates a separate Ed25519 key pair for the session.
In [`RequestAgentSession(24)`](../datamodel/protocols/client/agents.dm)
it signs the canonical intent containing the invitation ID, agent public
key, author time, fresh nonce and copy ID with the copy key. The leader
checks that the copy belongs to the invitation and that the
[issuer remains authorised](#expiry-and-revocation). It verifies the
[signature](#signing-inputs) and enforces the [replay window](#replay-protection),
invitation status, expiry and use limit. The signature authenticates the live request. It grants no access.

The leader records an `AgentSession` with status `Pending` in Reported
for the invitation's owner. It counts one use in the same block, even
if the owner subsequently rejects the request. The leader returns the
approval code, pickup secret and a separate bearer. It stores the bearer
hash. The bearer becomes usable only when the session becomes `Active`.

Each row below is one exchange. The key change and its mandatory
[consequence](#consequences) must commit atomically as consecutive
writes in one block. The proposal contains just the key mutation. The
leader authors the session update and preserves the private session fields.

| Exchange | Key change (core-only) | Following session update (reported-only) |
| --- | --- | --- |
| `ApproveAgentKey(69)` | The owner creates an `AgentSigningKey` in `AwaitingCollection` | `System.ApproveAgentSession` sets `signing_key_id` and changes `Pending` to `Approved` |
| `CollectAgentSession(25)` | The agent updates that key to `Active` | `System.ActivateAgentSession` changes `Approved` to `Active` |

Approval requires a unique pending request for the same user and public
key less than ten minutes old. A public key can be approved only once.
In both modes the owner's `UserSigningKey` signs approval and the new
key names its permanent parent.

Collection requires the pickup secret. Polling after approval returns
the pending key, cluster ID and proposal time. The agent checks the
cluster ID, approved public key, owner and permanent parent. In both
modes the pending key must sign its own activation and may sign nothing
else. Collection must occur less than fifteen minutes after approval.

A core subscriber can check the key history and the collection window.
Checking the pending request, the approval window and the session
updates requires reported history. The session's reference to
the key supports collection and display. It confers no signing authority.

#### Independent revocation

Each operation below takes a [proposed write](#proposed-write) with
exactly one `Update`. The author supplies the complete entity at the
next version and a fresh request nonce. Only `status` may change.
A stale version, an invalid transition or any other difference from
the preceding value invalidates the write. This includes changes to
fields in the redacted partition.

| Operation | Permitted transition | Who may request it |
| --- | --- | --- |
| `RevokeSession(9)` | `UserSession` from `Active` to `Revoked` | The owner in person |
| `RevokeAgentSession(27)` | `AgentSession` from `Pending` to `Rejected`, or `Approved` or `Active` to `Revoked` | The owner in person. An agent may revoke only its own active session |
| `RevokeUserSigningKey(61)` | `Active` to `Revoked` | The owner in person |
| `RevokeUserKey(62)` | `Active` to `Revoked` | The owner in person, using a permanent key |
| `RevokeAgentSigningKey(70)` | `AwaitingCollection` or `Active` to `Revoked` | The owner in person or the agent revoking its own active key |
| `RevokeLink(71)` | `UserInvite`, `NodeInvite`, `AgentSessionInvite` or `UserRecovery` from `Active` to `Revoked` | A user in person with the permissions required by the link's access law |

In both modes `RevokeUserKey` must leave the owner at least one
active permanent key. Passkeys and native signing keys both support
sign-in and delegation. The verifier checks this requirement using
only the `UserKey` records.
[Recovery](#signed-recovery) replaces the credential set atomically.

Read-session revocation is a reported-only write. In both modes the leader
checks the authenticated connection. A caller can sign out without a
signing key. The leader verifies any supplied proof over the full
proposal. When the caller closes its own session, the leader returns
only the committed block metadata in the receipt and closes the
connection. Revoking a session leaves signing authority unchanged.
Revoking a key leaves read access unchanged.

For signed credential and link revocations, the verifier checks the
applicable [signing key](#signing-requirements) against the preceding state.
The proof covers the complete proposed mutation, including any link
key and label. A redacted verifier checks that the commitment to the
withheld fields is unchanged. An agent must sign its own key revocation
with the active key it is revoking.
Each revocation takes effect at its write position.

#### Revocation on origin change

Changing or clearing the [public origin](#public-origin) requires cluster
configuration permission. If live passkeys exist, `System.RevokePasskeys`
must occupy the next global write position in the same block. That
write revokes every live WebAuthn credential at block time in ascending
key ID order. The verifier checks the complete set. Restoring the
previous origin does not restore revoked keys.

### 10.4 Signing requirements

The operation, author and proposed changes determine the required
evidence. For example, a node signs an `InstanceStatuses` proposal,
whereas the leader issues a `UserSession` after authenticating a user.
Both writes affect only Reported.

In both modes the leader checks the following evidence at admission.
An ordinary [write proof](#write-proofs) covers the complete proposal.
The [trust mode](#trust-modes) in force at the block governs its replay.
A [full verifier](#full-verification) checks every write. A verifier
of [redacted frames](#redacted-verification) can check only the writes
and evidence it receives.

| Operation or change | Evidence |
| --- | --- |
| `AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery`, `RetireRecoveryCopies` | [Root write proof](#root-write-proofs) |
| Credential maintenance and privileged user actions | [Permanent key proof](#permanent-key-requirements) |
| Ordinary user writes, including agent approval, `RegisterLinkKey` and `RevokeLink` | Temporary user key proof |
| Agent or workload writes | Agent or instance session key proof |
| `AcceptInvite`, `EnrollmentRequest`, `RedeemRecovery` | Proof by the registered copy key |
| Independent cluster writes, including reports, ACME operations and instance session creation | Member node proof |
| `Cluster.AcquireCustody` | Bound node's signature on the [contribution proposal](#signing-inputs), followed by the matching `System.AcquireCustody` without a second proof |
| `Cluster.RewrapCustody` | Member node proof of the holder's node |
| `System.ApplyControl` | [Control signatures](#control-authorisation) inside `ControlWrite` |
| Genesis provisioning | Founding control head, checked against the [cluster ID](#trust-anchor) |
| Leader-generated [consequences](#consequences) | Operation and transition laws, covered by the block seal |
| `System.Prune` and `System.SetManagedRetention` | Separate leader signatures required by the [block laws](../datamodel/block/block.dm) |

One `TrustedLeader` command lets the leader construct a write affecting Core
after checking the human caller's session and permissions. This is
`ResetNixStore`. Every secret is custodial, so no command covers a
secret value. This command cannot substitute for a required proof in
`VerifiedWrites`.

A supplied proof must match the required key type and author. For a
workload the instance session must also be valid. A write is invalid if a required
proof is missing or a supplied proof fails verification. For leader-generated
writes, the verifier checks the permitted operation, its trigger and
the complete set of required effects. A leader's signature on a block
cannot satisfy an independent author's proof requirement.

### 10.5 Permanent key requirements

In both modes the following actions in a user proposal require a live
permanent `UserKey` of the acting user.

- Registering or revoking a permanent credential of that user, including a passkey.
- Authorising a `UserSigningKey` through `EnableWrites`.
- Activating a pending or recovering user through `UserApproval`.
- Creating a `ServiceAccount`.
- Creating, updating or deleting an `AuthzGrant` or `AuthzGrantTemplate`,
  including as part of a deployment move.
- Approving a worker's transition from `EnrollmentRequested` to `MemberActive`.
- Changing or clearing the [public origin](#public-origin).

One qualifying mutation requires that key to sign the common header
and **all proposed mutations**, including any grants in an
approval. Rejecting a pending user or worker and approving an agent
key remain ordinary user actions. Writes of the root and control
decisions follow their [own requirements](#signing-requirements).

## 11. Write proofs

An ordinary write proof binds an author to a proposal. The leader
records the accepted mutations and proof. The verifier reconstructs
the signature input from the event and the preceding state. A write of
the root carries a [root write proof](#root-write-proofs) instead.
[Appendix B](#b-operation-registry) lists operations that use separate
evidence or produce leader-authored writes.

{{figure od-write-proof}}

### 11.1 Proposal digest

The client computes the **proposal digest** `D` before submitting the
write. The leader and verifier compute it independently. The digest
uses `write_header` encoded as [`EventHeader`](../datamodel/block/block.dm) with
the author kind and ID, optional workload session, author time, full operation
ID and [request nonce](#replay-protection).

```text
D = H("OpenDeploy/authored-write/v3", cluster_id,
      BE64(key_id), H(enc(write_header)), A, BE32(n), M...)
```

The operation and preceding state determine the [signing context](#operation-specific-signing-context)
`A`. The digest includes the [mutation hash](#branch-heads) `M` of
**every proposed mutation**, in proposal order. The count `n` must be
positive. There is no partition tag or filter. For example, when an
administrator approves a user and assigns two grants in one proposal, the signature
covers the `User` update followed by both `AuthzGrant` creates in order.
The digest excludes any separate write the leader makes as a consequence.

For an accepted event, the verifier [reconstructs the signed mutations](#from-proposal-to-accepted-write)
before computing `n` and `M...`. The history hash uses the accepted
sequence.

The signature scheme and proof representation do not enter `D`.
[Appendix D](#signing-input) computes `D` for the `PlainValue` update
shown in [Figure 1](#od-block-detail).

### 11.2 Operation-specific signing context

`A` binds facts from the preceding state in addition to the proposed
mutations. Its default value is the two bytes `00 00`.
One operation supplies an additional digest. The operation ID in the
signed header selects it.

The first mutation of every `UserApproval` proposal, including a
rejection, identifies the target user. The digest covers all of that
user's active `UserKey` records immediately before the write, including
changes earlier in the same block. At least one active key must exist.
The keys appear in ascending key ID order.

```text
K[i] = H(enc(UserKey[i]))
admission_digest = H("OpenDeploy/admit-user/v1", K...)
A = 00 01 || admission_digest
```

The administrator signs this context with the complete proposed user
update and any grant creations. The leader and verifier derive `A`
independently. A different set of credentials requires a new signature.
The event has no additional field for `A`.

This rule covers initial approval and approval after recovery.
`AcceptInvite` and `RedeemRecovery` themselves use `00 00`. The link
holder signs the proposed credential changes directly. In both
`RedeemRecovery` and `UserApproval` the proposed `User` update supplies
the complete profile. Only the status may change.

### 11.3 Signature schemes

[§](#signing-requirements) determines the credential. Its scheme
determines the required [key and signature encodings](#signatures).

| Scheme | Use of `D` |
| --- | --- |
| Ed25519 | The signed message is the 32 bytes of `D` |
| Native ECDSA P-256 | `D` is the ECDSA message digest. An API that hashes the message with SHA-256 takes the preimage of `D` |
| WebAuthn ES256 | The challenge in the [verified assertion](#webauthn-assertions) binds `D` |

Temporary signing keys, node keys and link copy keys use Ed25519. A permanent `UserKey` selects the
scheme recorded in its key material. A raw signature required by a
[special operation](#signing-inputs) uses that operation's message.

A control signer uses the scheme of its
[principal](#principals-and-appointments). An Ed25519 signer has a 32-byte
public key. An ECDSA P-256 signer has a 65-byte uncompressed point and
produces a 64-byte signature `r || s`. In both schemes the signed
message is the 32 bytes of the [control head](#control-digest) or of
the [root write digest](#root-write-proofs). ECDSA hashes that message
with SHA-256.

### 11.4 WebAuthn assertions

A [passkey login](#user-login) authenticates a connection. A write
assertion authorises a particular proposal. The verifier must be able
to check the latter using only the history.

#### Public origin

`SystemConfig.settings.auth.public_origin` is the cluster-wide,
externally visible origin, including any non-default port. Its value
must be the canonical ASCII serialisation of an HTTPS origin with a
DNS hostname, or HTTP on `localhost`. Paths, trailing slashes and
trailing dots are prohibited.
The relying party ID is the hostname alone. A reverse proxy must
preserve the browser's public origin. An internal address or a
forwarded host header cannot override the setting.

The applicable origin is the value immediately before the write, including
earlier changes in that block. A change triggers [passkey revocation](#revocation-on-origin-change)
and leaves earlier assertions verifiable under their historical origin.
Without a configured origin, WebAuthn is unavailable. Native signing
keys, including [signing phrases](#signing-phrases), are always allowed.
Changing the origin leaves them valid.

#### Passkey writes

For each WebAuthn write assertion the leader issues 16 fresh random
bytes `R` for the authenticated caller and connection. The client
passes the following 48 bytes to WebAuthn as the challenge.

```text
challenge = R followed by D
```

The leader retains `R` for at most five minutes. It checks the caller
and connection and compares the first 16 bytes of the returned challenge
with `R`. It consumes the challenge on the first attempt, even if
verification fails. A retry can obtain a fresh prefix
without changing `D` or extending the proposal's [acceptance window](#replay-protection).

The leader and verifier recover the signed client data bytes as
specified in [§](#stored-write-proofs). Both must verify the
[WebAuthn assertion](https://www.w3.org/TR/webauthn-3/#sctn-verifying-assertion)
against the selected credential. The assertion requires `webauthn.get`
and the exact [public origin](#public-origin). Cross-origin use and
a top origin are prohibited. The unpadded base64url `challenge` must
decode to 48 bytes. Its final 32 bytes must match the independently
computed `D`.

The authenticator data must contain exactly 37 bytes. The first 32 must
equal `H(UTF8(relying_party_id))`. The next byte holds the flags and
the final four bytes hold the signature counter. User presence and
verification are required. Attested credential data and extensions
are prohibited. The backup state flag requires backup eligibility.

Both the leader and the verifier check the DER-encoded ES256 signature
over the following 69 bytes using SHA-256 and the original JSON bytes.

```text
message = authenticator_data || H(client_data_json)
```

The verifier checks the signed binding to the proposal. Issuing and
consuming the random prefix are live obligations of the leader.

### 11.5 Stored write proofs

An ordinary signed write stores one [`WriteProof`](../datamodel/wire/authority.dm)
in the event's `signature` field. This is the **stored proof**.
The state immediately before the write determines which key `key_id` identifies.
The union must select exactly one alternative compatible with that key.
The [request nonce](#replay-protection) occurs once, in the signed header.

| Stored alternative | Fields |
| --- | --- |
| `Ed25519@1` | `signature@1: [64]u8` |
| `P256@2` | `signature@1: [64]u8` |
| `WebAuthnES256@3` | `signature@1: bytes`, `authenticator_data@2: [37]u8`, `client_data_json@3: bytes` |
| `WebAuthnCompactV1@4` | `signature@1: bytes`, `authenticator_data@2: [37]u8`, `client_data_hash@3: [32]u8`, `random@4: [16]u8`, `suffix@5: bytes` |

Both the stored and canonical records use `key_id@1: u64` and
`signature@2` for the union. The event carries the accepted mutations.
The proof contains neither a second proposal nor an independent copy
of its digest.

The client may choose `WebAuthnCompactV1` only when the
[version 1 template](#compact-webauthn-encoding) reproduces the original
client data bytes exactly. Otherwise it must use `WebAuthnES256` and
retain all original bytes. Both forms must pass the same assertion
checks. For the compact form, the digest of the reconstructed bytes
must also match `client_data_hash`.

### 11.6 Canonical write proof

The [event hash](#branch-heads) uses `P = H(enc(CanonicalWriteProof))`.
The canonical form preserves the key ID and signature bytes. Ed25519 and
native P-256 use their stored alternatives unchanged. Both WebAuthn
alternatives map to `WebAuthnCommitment@3`, containing the DER signature
at tag 1, authenticator data at tag 2 and the 32-byte hash of the
original client data at tag 3.

For a compact proof the calculation of `P` uses the recorded
`client_data_hash`. A reader can compute the history hash without the historical
origin. To authenticate the author, it must also reconstruct and
[verify the assertion](#webauthn-assertions).

Re-encoding the same assertion preserves `P` and the block seal.
A fresh assertion for a retry can change `P` while preserving the
[request identity](#replay-protection). [Appendix D](#canonical-proof-vector)
gives a worked example.

### 11.7 Root write proofs

`AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery` and
`RetireRecoveryCopies` are **writes of the root**. The header
has author kind `Root`, no session and a [request nonce](#replay-protection).
The author ID must equal the current `control_seq` at acceptance. After
any intervening control decision, the signers sign a new proposal.
[Control decisions](#applying-a-control-write) carry their own signatures
inside `ControlWrite` and require no root write proof.

The event's `signature` field holds an encoded
[`RootWriteProof`](../datamodel/entities/core/root_bundle.dm). Each
signer signs the **root write digest**.

```text
root_write_digest = H("OpenDeploy/root-write/v1", cluster_id,
                      control_head,
                      H(enc(write_header)), BE32(n), M...)
```

The digest has no key ID and no signing context. The verifier
[reconstructs the signed mutations](#from-proposal-to-accepted-write)
as for an ordinary proof. The proof lists one `RootSignature` per
signer, with the signer ID and 64 signature bytes, by strictly
increasing signer ID. The leader and verifier must enforce every
condition.

- The stored bytes are the canonical encoding of the proof.
- The number of signatures reaches the current `RootSigning` threshold.
- Every listed signer belongs to `RootSigning` and its signature verifies
  under the signer's [scheme](#signature-schemes).
- `0 ≤ block.time − author_time ≤ 604800000` in milliseconds.

Both trust modes require the proof at admission and at replay. The
[event hash](#branch-heads) uses the hash of the stored proof bytes as `P`.

## 12. History verification

### 12.1 Inputs and trust assumptions

A full verifier needs the independently obtained [cluster ID](#trust-anchor),
the ordered log from block 1 and the rules of the [applicable edition](#historical-interpretation).
A redacted verifier starts from the same ID and receives
[core frames](#redacted-core-frames) in block order. The sender cannot establish the cluster's identity by
supplying both the history and the expected ID.

Both verifiers begin with empty state, no accepted control head and
the initial [branch heads](#branch-heads). Each block's changes remain
provisional until every required check succeeds. On failure the verifier
must reject the block, retain the last verified state and stop
verification of that history.

#### Evidence by trust mode

The [policy](#verification-policy) in force at each block determines
what a verifier can require of its history.

| Requirement | Trusted leader | Verified writes |
| --- | --- | --- |
| Founding control head | Matches the pinned cluster ID. Genesis has no control signatures | Same |
| [Control successor authorisation](#control-authorisation) | Required | Required |
| [Control sequence and cluster CA at enrolment](#cluster-ca-and-detached-verification) | Required | Required |
| [Access rules](#access) and [state transition laws](#laws) | Required | Required |
| Independently authored proposals affecting Core | Leader checks the [author proof](#signing-requirements) at admission | Leader and verifier check the proof |
| [Privileged user actions](#permanent-key-requirements) | Permanent `UserKey` signs the proposal | Same |
| Worker reports, including reported-only status changes | Leader checks the member node's proof at admission | Leader and full verifier check the proof |
| [Block seal](#block-seal) | Both heads required. Leader signature required on replacement | Both heads and leader signature required |
| Read session issuance | Leader records the result of authentication | Leader also signs the block seal covering the session |
| [Secret releases](#secret-releases) | End requester signs each request | Same, with independently verified signing authority |
| [Writes of the root](#root-write-proofs) | Leader and verifier check the root write proof | Same |
| [Custody contributions and material transfers](#signing-inputs) | Proofs required | Proofs required |

### 12.2 Full verification

The verifier processes blocks in sequence. Within each block it completes
steps 3 to 5 for each write in global order before moving to the next.

1. **Structure.** The block must have canonical encoding, a non-empty
   write list, consecutive block and write sequences and nondecreasing
   [block time](#time-and-ordering).
2. **Control.** At genesis compare the founding control head with the
   cluster ID. For each subsequent `System.ApplyControl`, verify the
   [decision](#applying-a-control-write) under the preceding authority,
   including decisions within a leadership epoch. Check the exact
   [handover boundary](#leadership-and-handover) whenever the leader
   assignment advances and reject any other write in that block.
   The block epoch must equal the resulting
   assignment version. Without a control write the head and epoch persist.
3. **Operation.** The verifier checks the operation, permitted mutation
   sequence, value laws, preconditions, versions and ID assignments.
   It enforces the applicable [replay rule](#replay-protection) once per
   submitted proposal, including earlier acceptances in this block.
4. **Signing authority.** The mode, operation and preceding state
   determine the [required evidence](#signing-requirements). Missing
   evidence invalidates the write. For each required or supplied
   signature the verifier establishes the signer's authority under the
   applicable rules and verifies the signature. For an ordinary proof
   it checks each [permitted transformation](#from-proposal-to-accepted-write),
   reconstructs the signed mutation hashes and computes [`D`](#proposal-digest)
   with the [signing context](#operation-specific-signing-context) derived
   from the preceding state.
5. **Access and state changes.** The verifier checks the applicable
   [access laws](#access) against the preceding state, including for
   unsigned writes. It applies mutations atomically, checks the [laws](#laws)
   at each required level and makes the result available to subsequent
   writes. It checks consequences and their required positions.
6. **Block obligations.** The verifier checks that the leader and each
   standby is bound to an active member node, and any required
   revocations or session deletions. Every required companion event must be present.
7. **Commitments.** The verifier recomputes the [event hashes and both
   history hashes](#branch-heads) from the accepted mutations, proof
   commitments and global positions. It recomputes the [state roots](#state-roots).
   Both branch heads and the last write position must match the seal.
8. **Block seal.** The active mode determines whether a signature is
   required. The verifier must check any supplied [block signature](#block-seal)
   with the leader key of this epoch before advancing the verified head.

### 12.3 Redacted verification

Starting at genesis, the verifier checks each subsequent [redacted core
frame](#redacted-core-frames) against the preceding verified frame. Block numbers must
increase. If the block number advances by `d`, the final write position
must advance by at least `d`. Each disclosed write position must be at
least the preceding frame's final position plus `d`, strictly greater
than the preceding disclosed position and at most this frame's final
position. Gaps allow for omitted reported-only writes.

For every disclosed mutation, including mutations of Reported entities
in mixed writes, the verifier checks body presence, the canonical encoding
of `unredacted` and the number and order of commitments. It derives the
[body commitment](#mutation-body-commitments) and recomputes the [core
history hash](#branch-heads) using **complete** events. A mismatch
invalidates the frame. A frame without events must repeat the
previous core head. Times of frames containing events must never decrease.

The verifier replays each disclosed [control decision](#applying-a-control-write).
At a [handover](#leadership-and-handover) it checks the exact predecessor
against the preceding verified frame. The control event’s `write_seq`
must be one greater than the preceding frame’s final position and equal
the new frame’s final position. This rules out even an omitted
reported-only write in the handover block.

The verifier checks the seal under the active policy using the final
global position, core head and supplied reported head digest. It checks
request identities and signing requirements for each included write.
For each ordinary proof and each [root write proof](#root-write-proofs)
it [reconstructs the signature input](#from-proposal-to-accepted-write)
for the complete proposal, including any changes to Reported entities.
A reported-only checkpoint cannot advance the time used to expire
request identities from disclosed writes.

| Available evidence | Required check |
| --- | --- |
| Disclosed fields and complete records | All applicable value, version, reference, uniqueness and transition laws whose inputs are present |
| Access rules, grants and delegation bindings | Each applicable access law whose inputs are disclosed must hold |
| Withheld fields with a preservation requirement | The relevant commitments must match those of the preceding version |
| Subsequently disclosed record | Every commitment derived from the full record must match the corresponding entry in order |

A hidden input leaves a law that depends on it unverified. A consumer
that requires that check must obtain the missing evidence before
relying on it. A commitment alone cannot establish a hidden value's
validity. A redacted verifier cannot independently reproduce the full
state roots, verify the full reported history or detect reuse of a request
identity when one of the writes was omitted.

### 12.4 Guarantees and limitations

Successful full verification establishes that the supplied history
obeys the verifiable rules of this edition. It reproduces the state
after each block and checks that the recorded authors had the required
permissions at the time. Evidence of who caused a change depends on
the mode in force for the relevant block.

| Evidence | What a verifier can establish |
| --- | --- |
| `TrustedLeader` history | Consistency of the supplied changes with the recorded identities. Authentication of ordinary authors depends on the leader |
| `VerifiedWrites` since genesis | Each required author proof traces to a signing key authorised from the founding block |
| Upgrade to `VerifiedWrites` | Subsequent proofs trace to the credentials accepted at the [upgrade boundary](#changes-of-trust-mode) |
| Signed block seal | The named leader committed to both branches, including reported observations and leader-generated consequences |
| Redacted history | The [checks supported by disclosed evidence](#redacted-verification), subject to the same mode and key assumptions |

A valid signature establishes use of a key. Attributing that use to
the signer assumes the private key remained under the signer's control.
For example, an agent signature identifies the agent key that acted for
a user. It cannot establish that the user requested that particular
action. An ordinary proof authenticates the entire proposal, including
changes to Reported entities. The leader's seal covers any
additional effects of acceptance.

Verification cannot establish that the supplied head is current or
unique. The leader may have withheld a newer head or presented different
histories to different readers. The log alone cannot establish whether
workers ran what was assigned, whether observations are true or why
the leader chose one valid consequence over another. [Live obligations](#conformance)
such as consuming a login challenge require evidence outside the log.
A signed seal on a read session establishes which leader issued it.
It cannot prove that the user authenticated.

## 13. Secret custody

### 13.1 Sealed secrets

Every secret is custodial. Its writer seals each new value with a
fresh data encryption key (DEK) and wraps the DEK under the public key
of the secret's **scope**. The stored [`Secret`](../datamodel/entities/core/secret.dm)
has `sealed` present and holds no other form of the value.

| Scope | Secrets | Holders of the key |
| --- | --- | --- |
| A space | Every secret of that space | Principals whose [entitlement](#custody-entitlements) covers the space |
| Ingress scope | The private key of an issued ingress certificate. This is a system secret whose key starts with `internal.acme.cert.` | Principals whose entitlement includes ingress |
| Leader scope | Every other system secret, including the cluster CA and the credentials in the settings | The leader and the standbys |

A system secret has no space. No custody entitlement covers the leader
scope. The leader opens a secret of the leader scope itself for its own
use. No workload receives one as a runtime input.

The writer encrypts the value with the DEK and
wraps the DEK under the custodial public key of the scope. `W` denotes the canonical
encoding of the resulting [`DataKeyWrap`](../datamodel/protocols/client/secrets.dm),
including the encrypted DEK, the writer's proof and the origin.
The [secret guard](#secret-guard) encrypts `W` before the leader
records the write. The seal must name the current established key of
the scope and the newest established guard key version.

The full block stores these four fields in `Secret.sealed.CustodialSealed`
inside the redacted partition.

| Field | Stored value |
| --- | --- |
| `key_id@1` | ID of the custodial key used by the writer |
| `encrypted_value@2` | Value ciphertext with nonce and authentication tag |
| `wrap_hash@3` | `H(W)` |
| `sealed_dek_wrap@4` | [`GuardSeal`](#guard-seal) containing the guard key version, ciphertext of `W` and nonce |

#### Secret guard

The **secret guard** protects the wrapped DEK in stored history. The
leader and its standbys share a symmetric **guard key** distinct from
the custodial keys. Opening a guard seal recovers `W`. The DEK inside
`W` remains encrypted under the custodial public key. Holding a guard
key confers no custody entitlement.

Each version of the guard key is a random 32-byte value with a
[`GuardKey`](../datamodel/entities/core/guard_key.dm) record. The
record states the version and a commitment to the key. A holder checks
received material against the commitment.

```text
commitment = H("OpenDeploy/guard-key/v1", guard_key)
```

A version without a commitment is pending. The highest established
version is current. A version is established once and its record is
never deleted. Genesis creates version 1 as `GuardKey(1)`, established,
with its [recovery copy](#recovery-copies).
[Guard key rotation](#guard-key-rotation) adds later versions.

**Post-quantum protection (informative).** The guard is intended to
protect archived wraps against an adversary who copies a log or backup
today and later uses a quantum computer to defeat the public-key
encryption of the DEK. This protection depends on the guard key and
its recovery material remaining secret. It does not extend to a copy
of `W` obtained before sealing or during a release.

#### Moves and renames

For a [cross-space move](#spaces), the writer supplies fresh encrypted
parts for the destination. The secret guard binds the new seal to the clone's
assigned ID. A rename or directory change within the same space
preserves the entire existing seal, even after key rotation.

#### Custody digests

In the [mutation body commitment](#mutation-body-commitments), the
digests below follow `H(R)` in the order shown.
Each element contributes exactly 32 bytes to the hash input. Other
split records have no additional digests.

| Record | Additional digests |
| --- | --- |
| [`Secret`](../datamodel/entities/core/secret.dm) with `CustodialSealed` | `H(V(key_id))`, `H(encrypted_value)`, `wrap_hash` |
| [`CustodialKeyRecovery`](../datamodel/entities/core/custodial_key_recovery.dm), Standard | `H(enc(wrapped_private_key))` |
| `CustodialKeyRecovery`, TDH2a | `H(enc(wrapped_custodian_share))`, `H(enc(wrapped_leader_share))` |

For a custodial secret, `H(encrypted_value)` covers the raw encrypted
value, including its nonce and authentication tag. The [stored seal](#sealed-secrets)
already contains the digest of the inner wrap, `wrap_hash`, which
enters the commitment unchanged.

Checking the inner wrap against `wrap_hash` also requires opening the
guard seal. [Appendix D](#custodial-secret) gives a worked example.

#### Guard seal

A [`GuardSeal`](../datamodel/entities/core/secret.dm) contains
`guard_key_version@1`, `ciphertext@2` and `nonce@3`. The version
identifies the guard key to use when opening the seal.

`K`, `E` and `D` denote the three [custody digests](#custody-digests)
for the secret, in order. Thus `D = wrap_hash`. The secret guard uses
XChaCha20-Poly1305 with a fresh random 24-byte nonce, plaintext `W`
and the following associated data. Here `||` denotes concatenation
and `size(x)` counts bytes.

```text
S       = "OpenDeploy/custody/ristretto255-xchacha20poly1305/v4"
F(x)    = BE64(size(x)) || x
content = H(S, F("content"), F(K), F(E), F(D))
aad     = "OpenDeploy/keeper/v2" || BE64(secret_id) || content
```

The literal `OpenDeploy/keeper/v2` is part of the associated data for
existing seals and must remain byte-for-byte identical. The seal stores
the authentication tag with the ciphertext and the nonce separately.
When opening the seal, the leader uses the indicated key version,
authenticates the seal with the same associated data, decodes the wrap
and verifies `H(W) = wrap_hash`. Failure at any step precludes release.

#### Author and leader commitments

For a signed custodial value write, the author commits to the three
[custody digests](#custody-digests) before the guard seal exists.
The accepted mutation also commits to `H(R)`, which covers the whole
redacted partition including the guard seal. A verifier reconstructing
the signed proposal omits this first digest and retains the other three.
A redacted reader can therefore check the author's commitment without
access to either ciphertext.

#### Control material

The leader and each standby retain the **control material** needed
after a change of leader. This includes every established guard key
version, the keys of the leader scope and, for TDH2a, the leader's
share of each live key pair. A standby obtains it through
[key material transfers](#key-material-transfers).

### 13.2 Suites

The cluster selects its custody suite at genesis: Standard or TDH2a.

### 13.3 Key epochs

Genesis reserves the first epochs of the ingress scope and the leader
scope. The leader establishes the key of the leader scope in block 1
and seals the cluster CA, the leader's cluster certificate, the
workload CA and their private keys to it. Creating a space
reserves its first epoch in the same block.

Each node, including the leader, states its [key inventory](../datamodel/entities/core/node.dm)
in its own `Cluster.NodeReport`. A `System.PrepareCustody` or
`System.AcquireCustody` write may update only the node that authored
it. A write that updates another node is invalid.

Only the highest epoch of a scope accepts new encrypted values, after
establishment. A new epoch leaves existing secret versions and their
wraps intact. Retained versions, including pins, require their original
keys. When a principal loses [Standard custody](#custody-entitlements),
the control write reserves a new epoch for each affected scope.
In TDH2a the affected pairs retire. Other pairs for
the same custodial key can still serve existing ciphertext.

For example, suppose entitlement 17 loses space 7 but keeps space 8.
Only space 7 is affected. Restoring coverage to entitlement 17 requires
fresh requests and, under TDH2a, fresh [pairs](#custodian-pairs).
The entitlement ID alone cannot revive an earlier request or pair.

#### On-demand custodial rotation

[`RotateCustodialKeys(76)`](../datamodel/protocols/client/writes.dm)
reserves the next epoch for exactly one scope. The author needs
`custody.rotate` on that space. Only a cluster-wide rule covers the
ingress scope and the leader scope. The permission grants no access to
secret values or private keys.

In both trust modes a temporary user key, a delegated agent key or an
instance session key signs the ordinary proposal. Its single mutation
creates a [`CustodialKey`](../datamodel/entities/core/custodial_key.dm)
with ID zero, the target scope, the highest epoch plus one and state
`Pending`. The highest epoch must already be established. Concurrent
proposals for the same successor therefore cannot both succeed.
The leader assigns the ID.

The receipt confirms the reservation. For a space or the ingress
scope, the existing `AcquireCustody` exchange establishes the public key
and creates a [recovery copy](#recovery-copies) for the current custody
[recipient](#recovery-recipients). The leader establishes a key of the leader scope alone
and authors its contribution. The holders of the root keys can remain
offline. Until establishment, new encryption in that scope is unavailable.
Earlier ciphertext remains bound to its original epoch. The writer
and a full verifier check the epoch at each write, including changes
earlier in the same block. A redacted verifier sees the reservation
and establishment but cannot inspect the key ID inside a withheld seal.

#### Guard key rotation

[`RotateGuardKey(81)`](../datamodel/protocols/client/writes.dm)
reserves the next version of the [guard key](#secret-guard). The author
needs `custody.rotate` under a cluster-wide rule. In both trust modes
an ordinary proof covers the single mutation. It creates a `GuardKey`
with ID zero, the version after the highest one and no commitment. The
leader assigns the ID, which equals the version. A pending version
precludes another reservation.

The leader then generates the key and records `System.EstablishGuardKey`
in a write of its own, without a nonce or proof. The write updates the
`GuardKey` with its commitment. It then creates one `GuardKeyRecovery`
for the current guard recipient. The verifier checks the recipient ID
and version against control at commit. A holder checks the material
against its commitment. Only a holder of the recovery private key can
check that its copy opens.

New seals use the newest established version. A placement edit retains
the complete old seal. Existing versions, including pinned ones, remain
readable using the version in each seal. A redacted verifier checks the
reservation and the establishment. Checking the version inside a
withheld seal requires the full record. A standby
[acquires](#key-material-transfers) each new version.

#### Rotation after a leader or standby leaves

A departing leader or standby may retain material it already received.
The leader must reserve a new guard version and leader scope epoch as
part of the departure, unless the corresponding generation is already
pending. A verifier rejects a departure missing a required reservation.
The `System.ApplyControl` write of the departure also evicts the node
bound to the departing principal when that node has no capability.
Establishment proceeds as for an on-demand rotation. A promotion that
preserves membership or a [leader key replacement](#leader-replacement)
alone requires neither rotation.

#### Recovery copies

The key reconciler targets the latest selected recipients. If the
destination changes from A to B to C while a key still has only an A
copy, its holder can seal directly to C. If no holder is available, an
operator can use the old private key in [assisted recovery](#assisted-recovery).

A holder encrypts a **recovery copy** to the public key of the
[recipient](#recovery-recipients) selected for that purpose. The
recipient can remain offline. The [recovery inventory](../datamodel/entities/core/custodial_key_recovery.dm)
is operational state. Each immutable copy is unique by material ID,
recipient ID and recipient version within its type.

| Record | Material | Who seals it |
| --- | --- | --- |
| `GuardKeyRecovery` | One established guard version | Leader at establishment |
| `CustodialKeyRecovery` under Standard | One scope private key | Holder of that key |
| `CustodialKeyRecovery` under TDH2a | Both shares of a matching pair | Each side independently seals its own share to the same recipient version |

Pending material has no copy. Establishment commits the new material
and initial copy together. A TDH2a mint also establishes the first pair.
The [mint offer](../datamodel/entities/core/custodian_contribution.dm) binds the leader
principal, leadership epoch, entitlement or leader group, scope, key
epoch, recipient ID and version and the hash of the recipient public key.
Check the destination again at commit. A stale contribution must be
refreshed. A subsequent rewrap adds a copy for the current destination
without changing the material ID or its operational generation. On the
leader's request a holder seals the copy of a custodial key in
[`Cluster.RewrapCustody`](../datamodel/protocols/cluster/connection.dm).
The leader authors the same write for a key it holds and adds the copy
of a guard version in `System.RewrapGuardKey`.

Both schemes encrypt the material with XChaCha20-Poly1305 under a
32-byte key `k`, a fresh 24-byte nonce and the context as associated
data. Each context binds the material and the complete recipient
reference, including both the ID and the version.

```text
HpkeX25519      k is random. HPKE base mode with X25519, HKDF-SHA256 and
                ChaCha20-Poly1305 wraps k with
                info = "OpenDeploy/sealed-copy/hpke-x25519/v1" and the
                context as associated data.
                encapsulation = enc || wrapped k
MlKem768X25519  k = HKDF-SHA256(salt = "OpenDeploy/sealed-copy/mlkem768-x25519/v1",
                                IKM = shared_secret, info = H(context), L = 32)
```

The guard context binds the cluster ID, guard key version and guard
recipient reference. The custody context binds the cluster, suite,
custodial key ID, scope, epoch, custody recipient reference and role.
The role identifies the private key under Standard. Under TDH2a the
context distinguishes the custodian and leader shares and includes
both public points of the matching pair.

A node derives its keys from its own [node seed](#node-seed). The seed
has no recovery copy. The root can only authorise other keys for the
leader's node through a [leader replacement](#leader-replacement).

`RootRecovery(73)` uses a single-use [challenge](#signing-inputs) bound
to the cluster and exchange. One signer of the root receives the
control sequence, head and seal signature, the custody suite, the
established custodial keys and the guard key records. It also receives
the recovery coverage and the pending work of the key reconciler.
Neither a session, an ordinary administrator grant nor a control grant
authorises this read. This inventory read supplies no recovery copies.

[`ControlStatus(85)`](../datamodel/protocols/client/bootstrap.dm) returns
the control sequence number, head and state with the same coverage and
pending work to a read session with `cluster.view`. That caller relies
on the leader for the answer.

A [change of root signers](#control-authorisation) alone leaves all
recovery destinations and operational keys in place. A historical
copy and its old private key may still disclose material. Containing
a compromise can require separate operational rotations and replacement
of the underlying credentials.

#### Assisted recovery

A new custodian first needs a live [entitlement](#custody-entitlements).
The root threshold or a grantee with `ManageCustodyEntitlements` can
authorise it. The reconciler looks for a holder of each missing key.
If none is available, an operator can initiate an assisted exchange.

A current root signer answers a one-use challenge in
[`RecoveryCopies`](../datamodel/protocols/client/bootstrap.dm) to retrieve
the encrypted copies. The recovery client locates a usable copy and its private
wrapping key. It opens the copy locally and checks the material against
the authenticated commitment. It can seal a fresh copy directly to the
current [recovery recipient](#recovery-recipients) or supply material to
a currently authorised holder. The root submits new copies through
`RewrapRecovery` and retires old ones through `RetireRecoveryCopies`.
The old recovery key grants no authority
to appoint a custodian or choose an alternative recovery destination.

For a custody join through `RestoreCustody`, a root signer authenticates
the recovery request. The recovery client verifies the recipient's
current signed request and seals the transfer to the one-time key. This
assisted transfer carries no ordinary sending principal or sender
signature. The recipient checks its request and the material commitment.
A TDH2a join establishes a [fresh pair](#custodian-pairs) and records it
in `System.AcquireCustody`. A Standard join writes nothing to the log.

A recorded copy proves neither successful recovery nor safe disposal
of an older copy. Preserve the last usable recovery path until the
replacement has been verified. If no holder and no usable recovery
copy remain, affected values may be permanently unavailable.

#### Key material transfers

The current implementation supports custody through the node bound to
each custodian's principal. The leader's key reconciler compares the
retained inventory and [entitlements](#custody-entitlements) with
reported holdings to find missing keys. Each holder decides
independently whether to share.

The receiving principal signs a [`KeyRequest`](../datamodel/protocols/cluster/connection.dm)
naming its principal ID, the current [control head](#control-digest),
the material, the appointment authorising receipt and a fresh X-Wing
recipient key (X25519 and ML-KEM-768). The recipient public key is
1,216 bytes and the encapsulation is 1,120 bytes.

| Material | Appointment in the request | Source |
| --- | --- | --- |
| Space or ingress key or share | `CustodyEntitlement.id` | Another authorised holder or, in an [assisted join](#assisted-recovery), the root, relayed by the leader |
| Guard key version | `StandbyAssignment.id` | Leader |
| Leader share of a live `CustodianPair` | `StandbyAssignment.id` | Leader |
| Leader scope key | `StandbyAssignment.id` | Leader |

The source for Standard identifies the sending entitlement or the leader
and standbys as a group. A TDH2a source identifies a live pair. The
ordinary `KeyTransfer` names the request digest and the sending
principal, who signs the [transfer digest](#signing-inputs).

```text
key = HKDF-SHA256(salt = "OpenDeploy/key-transfer/x-wing/v1",
                  IKM = shared_secret, info = request_hash, L = 32)
ciphertext = nonce || XChaCha20-Poly1305(key, nonce, material, request_hash)
```

The nonce is a fresh 24-byte value. The request digest is associated
data. Under TDH2a the envelope holds the masked share for an additional
pair. The share comes from an existing holder or, in an
[assisted join](#assisted-recovery), from the root that opened a
recovery copy. Only the joining holder receives it. The mask travels to
the leader beside the envelope.

The leader checks a request before supplying or relaying material.
The holder independently verifies the request signature, the current
head and the live appointment of the requesting principal. It checks
the scope against its own authenticated key metadata. An inventory
report cannot relabel a key or grant access. Both parties must recheck
authority before completion. A different control head requires a new
signed request.

The receiver checks the request digest, the sending principal's signature
and authority, and the material against its public key, point or guard
commitment. Only an [assisted join](#assisted-recovery) permits a transfer
without a named sender. A standby requires a transfer signed by the leader.

Standby acquisition through
[`Cluster.AcquirePrimaryMaterial`](../datamodel/protocols/cluster/primary.dm)
writes nothing to Core. A standby asks for each established guard key
version, leader share and key of the leader scope it lacks. Under
Standard it receives the private key of the leader scope. Under TDH2a
it receives the custodian share of the pair of the leader and the
standbys and the leader share by the ID of the pair. A linked node reports its own
holdings in `Cluster.NodeReport`. Promotion requires all of this material.
The node seed never crosses this exchange.

#### Custodian pairs

Under TDH2a a mint creates the first [`CustodianPair`](../datamodel/entities/core/custodian_pair.dm)
of a key, and each join creates another. A pair records the public point
of the custodian share, that of the leader share and a proof of
possession for each. The two points must sum to the public key of the
custodial key.

Each [proof](#share-proofs) covers the cluster, the suite, the
established key, the holder, both points, the role of the share and a
[control head](#control-digest). The holder is an entitlement, or the
leader and standbys as a group.

| Write that records the pair | Control head in both proofs |
| --- | --- |
| `System.AcquireCustody`, for a mint or a join | The head current for that write |
| `System.ApplyControl` of a [leader replacement](#leader-replacement) | The head before the decision. The decision commits to the pairs through `effects`, so its own head cannot be an input to their proofs |

Neither the pair nor the contribution states this head. Each party takes
it from its own verified control state, and the
[signed request](#key-material-transfers) of a join must name the same
one. If a decision is accepted during an exchange, the proofs do not
verify and the holder must repeat the exchange under the new head.

The verifier must check both proofs when the pair is created. For a mint
it checks the proof in the [contribution](../datamodel/entities/core/custodian_contribution.dm)
under the same head. A later decision does not invalidate a live pair.
A Standard mint has no pair. Its proof covers the `attempt` of the
[mint offer](#recovery-copies) and no control head.

A retired pair must never be reinstalled. The proofs show this for every
pair that a decision retired, because the head they cover is no longer
current. They do not show it for a pair that retired with no decision
since its creation, as when its holder joins again. The leader can write
such a pair a second time until the next decision. This disturbs the
holder, who had custody throughout, and gives nobody access.

### 13.4 Secret releases

A release is a transient exchange. It produces no event or receipt in
the log. The end requester constructs a [`ReleaseRequest`](../datamodel/protocols/client/secrets.dm)
directly. For each exact `SecretRef` the requester generates a fresh
recipient key pair and binds its public key to a single request.

`ReleaseContext` names the cluster, requester type and ID, secret ID
and version, expiry in milliseconds, observed block sequence and
purpose. `SessionReveal` selects `Client.RevealSecret`.
`RuntimeInput` selects `Cluster.RuntimeInputs` and carries one request
per pinned secret in reference order. The exchange identifier is

```text
Q = H("OpenDeploy secret release v1", BE32(operation_id),
      H(enc(ReleaseContext)), recipient.public_key)
```

Both modes require a 64-byte Ed25519 signature over the 32 bytes
of `Q` by the named `UserSigningKey`, `AgentSigningKey`, `InstanceSession`
or `Node`. A bearer-only user must first establish a signing key.
The signature is outside `Q`.

The leader authenticates the caller and checks permission to read the
exact version. For node inputs it also checks the assignment. It forwards the
unchanged request with the encrypted material and custody source.
The observed block sequence must be positive. At each check the expiry
must be strictly in the future and at most 60 seconds away.

In both modes the custodian must have history through at least the
observed block. It checks the cluster, signing key, delegation,
lifetime, revocation and signature against its latest state.
In `TrustedLeader` it relies on the leader for that key history.
In `VerifiedWrites` it must have independently verified the history.
It checks the supplied material against the exact version's
commitments and verifies that the requester is entitled to the value.
Each [contribution](../datamodel/protocols/client/secrets.dm) identifies
its author by principal ID and its source separately. Standard names
the live entitlement or leader group. TDH2a names the same live pair
on both sides, including a local runtime release. The contributor seals
to the request's recipient key and signs the result with its author,
source, role and `Q`. The requester checks these bindings before decryption.

The observed block sets a lower bound. It cannot establish that the
leader disclosed all subsequent changes. Independent verification of
the leader's access and scheduling decisions is outside this rule.

A leader that also holds the custodian key can answer locally. For a
secret of the leader scope the leader and the standbys are the custody
source, and the leader contributes as their holder. A worker never contributes
to such a release. `Cluster.RuntimeInputs` refuses a secret of the
leader scope. A system secret whose key starts with `internal.` is
revealed to no author.

## 14. Communication

### 14.1 Connections

Members connect over HTTP/2 with cluster mTLS. Browsers use WebSocket.
Bodies use binary encoding.

#### Cluster CA rotation

In `RotateClusterCa` a root signer signs a [request](#signing-inputs)
binding the cluster ID, current control head, a fresh 32-byte nonce
and signer ID. The leader generates the CA and server credentials and
signs an offer binding the request digest to the new fingerprint.
The private keys remain on the leader.

The root client checks the offer under the current leader key. The root
threshold authorises a `ClusterIdentity` update to that fingerprint,
which restates the [founding nonce](#trust-anchor) unchanged. The leader
checks the offer, certificates and keys against the decision. The same
`System.ApplyControl` write replaces four sealed secrets in order,
`internal.cluster.ca.cert`, `internal.cluster.ca.key`,
`internal.cluster.primary.cert` and `internal.cluster.primary.key`. They
use the [leader scope](#sealed-secrets). The exchange signatures are
transient. The control signatures remain in the log.

On commit the leader switches credentials and trust store, closes
existing member connections and invalidates old handshakes and
resumptions. The cluster ID, public web certificate, workload CA
and node keys stay unchanged. CA rotation alone leaves the leadership
epoch unchanged.

#### Member certificate recovery

A disconnected member can request a replacement through
`EnrollmentStatus(49)` using its existing TLS key. The leader checks
active membership before issuance and again before release. A standby
must still hold its appointment under the signing identity bound to the
connection. The leader issues its own certificate locally. Collection
consumes no invitation and creates no membership or write.

The member verifies the sequence through the current CA rotation,
checks the issuing CA, identity and local TLS key as at
[enrolment](#node-enrolment), then persists the certificate and verified
history together. A standby must reach that control head in its replicated
history before synchronising key material. A member unable to obtain a
valid replacement remains disconnected.

### 14.2 Exchanges

Each exchange runs one operation through the messages and transitions it
declares. A failure reason is stable. Its detail is safe to disclose.

On authentication, [`SessionInfo`](../datamodel/protocols/client/tunnel.dm)
includes the cluster ID, current write trust mode and observed block.
The client advances its observation with later receipts, snapshots and
subscription updates. It checks a known cluster ID against the pinned
value. For a [release](#secret-releases), the leader enforces the mode in force at
the time of the request, even if the session predates a mode change.

*To be written:* framing, termination and version negotiation.

### 14.3 User login

A permanent `UserKey` supports both sign-in and signing. The
[login exchange](../datamodel/protocols/client/authentication.dm)
authenticates a connection. The leader generates a fresh random
32-byte challenge for one exchange, accepts one attempt within five
minutes and discards it on completion or disconnect. Neither the
challenge nor the assertion enters the log.

- **Passkey.** `PasskeyLogin(5)` uses the configured [public origin](#public-origin).
  The leader looks up the active WebAuthn key by credential ID and
  verifies the assertion against the login challenge.
- **Native key.** `KeyLogin(72)` returns the cluster ID and challenge.
  The client signs the [login digest](#signing-inputs) and returns
  its username, public key and signature. The public bytes must match
  an active key of that user exactly. Ed25519 uses a 32-byte public key.
  ES256 uses a 65-byte uncompressed P-256 point and a fixed-width
  64-byte signature.

At commit the leader rechecks the active account, its revision and the credential.
The leader records a `UserSession` in Reported, naming the permanent
key used. Only after commit does it return the bearer and bind the
connection. The session is the leader's statement that it authenticated
the caller. A verifier can check the record and seal without having
evidence of the login ceremony.

`EnableWrites(60)` is a separate core-only write. A permanent `UserKey`
signs creation of a temporary `UserSigningKey` with its own lifetime.
The client may defer this step until the first operation that needs
the key. If it fails, the read session remains usable.

For ordinary user and agent writes and secret releases, the leader
requires a live connection authenticated for the same user and the
same kind of caller. A subsequent login can use an existing valid
key. Independent verification of signing authority never depends on
the read session.

#### Signing phrases

A **signing phrase** is a client-side representation of a native Ed25519
credential. The client generates 16 cryptographically random bytes
locally and encodes them as twelve English BIP39 words, including the
four checksum bits. On input the client requires exactly twelve words
and a valid checksum before decoding the original 16 bytes of entropy.

The client derives a 32-byte Ed25519 seed using HKDF-SHA-256 with that
entropy as input key material, the 32-byte cluster ID as salt and the
UTF-8 bytes of `OpenDeploy/user-signing/v1` as info. BIP39 supplies only
the mnemonic encoding. Its seed derivation does not apply. The client
registers the public key as `ExternalSigningKey`. The words, entropy and
private key must remain on the client. The leader receives the same
messages as for any other Ed25519 key.

For example, with sixteen zero bytes of entropy (eleven occurrences
of `abandon` followed by `about`) and a cluster ID of 32 bytes each
equal to `01`, the public key in hexadecimal is
`d31729a6b30c9782f76fce22a58def84407ce900369b065168cb37d8491c990e`.
This is a public test vector.

### 14.4 Accounts and recovery

The [user](../datamodel/entities/core/user.dm) holds the account's
name, email, immutable WebAuthn handle, status and invitation reference.
An active user in person can rename their own account through
`EntityWrites` in either trust mode. The proposal supplies the complete
next version and changes only the name. The ordinary uniqueness and
access laws apply.
This operation cannot change email, status or credentials.

#### Admission

The signers of the root sign `AdmitAdmin(64)` with a
[root write proof](#root-write-proofs) to create an active
user, a cluster administrator grant and a permanent key. The leader
assigns the IDs and resolves the references in the signed proposal.
The new administrator must sign in separately.

Other users join through a [signed invitation](#link-key-registration).
The copy key signs `AcceptInvite` to create a user in `UnapprovedLocked`
and a permanent key. The recipient chooses a passkey or native key.
A user with approval rights signs `UserApproval` with a permanent
key, binding the complete next user, the [admission digest](#operation-specific-signing-context)
and any permitted new grants. Only then can the recipient sign in.

#### Signed recovery

A [recovery link holder](#link-key-registration) chooses a new
permanent credential. The user's existing WebAuthn handle stays unchanged.
The copy key signs `RedeemRecovery` with the complete user in
`RecoveringLocked` status, the redeemed recovery record, revocations of
all live permanent keys in ascending ID order and the new key. The
previous key set may be empty. The user retains their grants and
requires fresh approval before signing in.

For an administrator, `RootAdmins(15)` uses a fresh, single-use
[challenge](#user-login) and the [signature](#signing-inputs) of one
signer of the root to obtain the current accounts, versions
and active keys. The signers of the root sign
a separate `RecoverRootAdmin(17)` proposal with a
[root write proof](#root-write-proofs). It reactivates a locked administrator
if necessary, revokes the old keys in ascending ID order and creates
the replacement. No further approval is required. The administrator
signs in separately. The keys of the root stay on their holders' devices.

Both recovery paths invalidate delegated signing authority through
the revoked parent keys. Neither accepts a bearer in place of the
required signature.

Immediately afterwards, in the same block, the leader must record
`System.EndSessions` if any of the following changes are required.
The mutations occur in the following order and in ascending ID order
within each type.

1. The leader rejects pending `AgentSession` requests and revokes approved or active sessions.
2. It revokes active, unexpired `UserSession` records.
3. It revokes every active `AgentSessionInvite` that has time and uses remaining.

The author time equals the block time. The event has no nonce or
individual proof. All other fields of updated records remain unchanged.
A full verifier checks the complete set of changes. In `VerifiedWrites`
a verifier of core history checks the replacement of signing authority
and requires all open agent invites to be revoked in the next global write.

When `EndSessions` changes both invitations and sessions, it is mixed
and the core subscriber receives both sets of mutations. If it changes
only sessions, it is reported-only and the leader omits it from the
frame. Checking that session cleanup is complete requires reported history.

## 15. State distribution

### 15.1 Viewer state

A client subscribes to the state [visible to the viewer](#visibility)
and receives a snapshot followed by frames. A connection holds one
subscription. A reconnect starts a fresh view.

An owner in person and a cluster administrator acting in person can
receive the complete `User`. The leader omits the WebAuthn handle for
other viewers.

An owner in person sees their complete user and agent sessions. An
agent sees only its own session among those records. The projection
includes `UserSession.token_hash` and `AgentSession.token.hash` when present
so the caller can propose a [revocation](#independent-revocation).
These are SHA-256 hashes of the complete bearer credentials. The
bearer itself never enters the entity. The `[redact]` annotations
still apply to history distribution.

### 15.2 Node projection

A worker receives a projection snapshot and updates with signed control
evidence. It checks the distributor's current appointment when relying
on a distributor and verifies the [control sequence](#independent-verification)
even when receiving no operational history. The current implementation
serves projections only from the leader.

#### Control sequence delivery

Enrolment, projection snapshots, rebases and root reads carry the
[control sequence](#type-ControlSequence) through the serving control
head. A projection delta carries the decisions in its block.

The participant can send a [`CheckpointPin`](#type-CheckpointPin).
The leader rebuilds the [checkpoint](#control-checkpoints) at that
sequence by replay and sends it with the decisions that follow.
On a digest mismatch it sends the sequence from genesis. The participant
must still check its independently trusted pin.

### 15.3 History modes

A member requests history with its durable cursors. The leader selects
a [subscription mode](../datamodel/protocols/cluster/connection.dm)
subject to its [verification requirements](#verification-policy) and request.
The current implementation selects the mode from the member's roles and
request, and the member checks the policy minimums itself. `Projection`
supplies the node's view without block history. `Full` supplies complete
blocks. Standbys always take `Full`. A cursor on a superseded branch
receives a rebase with signed control history.

#### Redacted core frames

In `Redacted` and `Entities` modes the consumer receives a
[`CoreStreamFrame`](../datamodel/wire/core_stream.dm) for every block
affecting Core. Historical delivery may skip reported-only blocks.
Delivery must include genesis when starting from the beginning, the
exact predecessor of every change of epoch and the final block of
each delivered range.
A reported-only checkpoint carries no events and repeats the core head.
Live delivery paired with projection updates retains every block.

Each frame carries the block number, epoch, time, final global write
position, core head, digest of the reported head and any seal signature.
Each frame includes every write affecting Core in order, with its
original position, header and any signature. It omits reported-only
writes. A mixed write retains **all** mutations in their original order.

Each included `StoredMutation` becomes a `CoreMutation` with the resolved
header. The name `CoreMutation` identifies the delivery format. It can
represent an entity in either partition. Both partitions follow the
same field redaction rules.

{{bunait-block wire/core_stream type CoreMutation}}

Only the frame carries the `commitments` list. The full block and
the frame yield the same [body commitment](#mutation-body-commitments)
`C`. Both readers compute it locally.

In the table, `U` denotes the unredacted bytes or the entire unsplit
record, and `R` denotes the redacted bytes.

| Mutation | Full block body | `unredacted` in the frame | `commitments` in the frame |
| --- | --- | --- | --- |
| Delete | Body absent | Absent | Empty |
| Unsplit record | `U` | `U` | Empty |
| Split record | Both `R` and `U` | `U` | `H(R)` followed by any custody digests |

In `Entities` mode the worker also receives complete versions of
entities in its scope. It can check these against the corresponding
[mutations in the redacted frames](#redacted-verification).

The worker also receives the complete body of every version of its own
`Node`, oldest first. The snapshot carries every version up to the
handoff block and each live update carries the versions of its block.
The worker checks each body against its commitment in core history.
It requires the profile to be the same as in the version before, unless
`Client.EntityWrites` wrote the version. The profile and the key
inventory of a node share one commitment, so a reader of redacted
frames alone cannot make this check. A full reader makes it for every
node.

#### Resumption and live updates

The [replay batch](../datamodel/protocols/cluster/connection.dm) range
`first..=through` describes the blocks scanned. Delivery starts immediately
after the durable cursor, or at block 1 without a cursor. Each batch
starts one block after the preceding `through`. The final record must
match `through`. The subscriber must verify the entire range before
advancing the cursor.
A full subscriber must receive every block in the range.

At the handoff block `H`, a `Redacted` subscriber takes a projection
snapshot and an `Entities` subscriber takes a snapshot of its scoped
records. A `Full` subscriber receives `CaughtUp(H)`. The live sequence
begins at `H + 1` and must be consecutive. The subscriber applies each
live core frame and its corresponding update atomically, even when the
update is empty. Delivery resumes after the last durably applied block
following an interruption.

## 16. Node obligations

These requirements are obligations. A verifier cannot check them from
history.

### 16.1 Execution

A worker runs the instances its projection assigns and reports their
status through `InstanceStatus` in Reported.

### 16.2 Disconnected operation

A worker keeps its last projection and the secrets it depends on, and
keeps running without the leader.

### 16.3 Networking

*To be written:* address derivation, name resolution, network policy
enforcement and ingress. Workers must agree on all four.

## 17. Compatibility and evolution

### 17.1 Editions

Each edition pins a data model version and its test vectors.

### 17.2 Historical interpretation

A verifier decodes a block under the rules of its edition and computes
the commitments from the canonical values defined by that edition.
Changing a built-in definition or rewriting the log in a new encoding
is a migration.

A full history rewrite creates a new chain of hashes from block 1.
An original signature authenticates only its original signing input.
Recomputing branch heads and seals cannot establish that the original
author signed a changed proposal.

Cluster protocol 30 and block log format 5 introduce this edition.
The [offline rewrite](../rust/crates/history-rewrite/README.md) targets
single-epoch format 4 histories in `TrustedLeader` on v0.0.666.
The rewrite rejects histories in which an administrator replaced the
recovery credential while the founding key retained control authority.
Those histories require a separate migration.
The operator must run `dry-run` on an offline copy before building a
separate log and retain the source for rollback.

A format 4 history holds a root key, key slots and a master key, and its
nodes hold independent keys. The current implementation does not
convert such a history to the [control sequence](#control-sequence).
The rewrite stops at the founding record of the earlier form and writes
nothing. A conversion must establish the founding
[control state](#trust-anchor), the node and principal bindings, guard
and custodial material and usable recovery copies. The cluster ID depends
on the founding control head. A rewritten genesis cannot inherit an
earlier pin merely by copying the previous cluster ID. A migration
must establish trust in the resulting history before cutover.

Legacy node invitation copies lose their per-copy fingerprint and must
be reissued.

The rewrite discards historical account password hashes, standalone
password changes, the passkey-only setting and bearer secrets for node,
agent and user invitations and for recovery. It rebuilds versions,
sequence numbers, commitments and seals. It reports users without an
active permanent credential. They need [signed recovery](#signed-recovery)
to sign in again. Links that used the retired bearer format must be
reissued. The [operation registry](../datamodel/wire/operation_ids.dm)
reserves the old exchange IDs for history.

Format 4 preserved order within each of two lists. The rewrite rejoins
a shared write only when its header matches uniquely in both lists and
its signatures agree. Within that write, mutations from the old Core
list precede those from the old Reported list. The rewrite processes
the Core list in order. Before each shared write it inserts any preceding
entries still pending in the Reported list. It appends the remaining
Reported entries at the end. Ambiguous matches and conflicting orders
invalidate the rewrite. The resulting order is deterministic where
the former format left the order unspecified.

A user session's lifetime is the interval from its original issue time
to expiry, capped at 48 hours. For an existing active agent token the
interval runs from activation to expiry, capped at six hours. Historical
`CreateAgentSession(26)` records remain readable. New requests always
require approval. Legacy sessions without signing keys cannot author
writes affecting Core or request secret releases. An uncollected
legacy request has no prepared credential and must be made again.
The format 4 rewrite refuses histories containing temporary user or agent signing keys.

A rewrite must refuse any signed input it cannot preserve, and verify
the new history and materialised state before cutover. Outstanding
links signed for the preceding edition must be reissued.

## 18. Security considerations

*To be written.*

## Appendices

### A. Data model reference

Browse [entities](#a-1-entity-catalogue), [event log types](#a-2-event-log-types),
[control sequence types](#a-3-control-sequence-types) or
[supporting types](#a-4-supporting-types). Each entry expands to its
Bunait declaration and links to the source file.
[Appendix C](#c-law-index) indexes the laws by owner.

#### A.1 Entity catalogue

The main log contains {{coreTypes}} Core and {{reportedTypes}} Reported
entity types. Its [`ControlWrite`](#type-ControlWrite) entity carries
the decisions that govern {{controlTypes}} nested Control types. The
catalogue shows their shared type numbers, [keys](#declarations)
and any [field partitioning](#field-partitions).

{{modelTypes entity}}

#### A.2 Event log types

Proposals, accepted writes, blocks and filtered Core frames.

{{modelTypes event}}

#### A.3 Control sequence types

[`ControlWrite`](#type-ControlWrite) contains the changes and signatures
of one decision. These declarations describe its contents, the
resulting state, bootstrap files, checkpoints and sequence delivery.

{{modelTypes control}}

#### A.4 Supporting types

Shared records, scalar types and enumerations used by the entities.

{{modelTypes supporting}}

### B. Operation registry

The [operation ID](#operation-identifiers) in the write header selects
the row. It can differ from the ID of the exchange carrying the proposal.
For `Control.EntityWrites` it is the ID inside the control decision.
Each name links to its declaration in the data model.

- **Proof** names the signer or alternative evidence. A leader-generated
  write has no caller-proposed mutation list. Where the row says
  *Author key*, the [signing requirements](#signing-requirements)
  determine which key can sign, including whether any mutation
  [requires a permanent key](#permanent-key-requirements). An ordinary
  proof uses [`D`](#proposal-digest) with the default context unless
  the row specifies [admission](#operation-specific-signing-context).
- **Changes** lists the permitted differences from a proposal.
  [ID assignment](#assigned-ids) applies only on an allocated create
  or clone. The [reference](#references-within-a-write) and
  [transformation](#operation-specific-transformations) rules specify
  the exact fields and positions. An unchanged proposal still has to
  satisfy the operation's laws.
- **Effects** describes the write and any companion operations. Each
  named `System` consequence has its own event. An exchange with no
  write under its own ID can carry a proposal or trigger system work.

The registry lists {{operationCount}} operations from the data model.
[Retired client numbers](../datamodel/wire/operation_ids.dm) remain
reserved for historical replay. Internal calls preserve the operation
that produced the write.

{{operationRegistry}}

#### Operational effects of control

`System.ApplyControl` records its operational mutations after the
`ControlWrite` mutation in the order of the [`control_effects` laws](#c-law-index).
Within each law the leader orders mutations by ascending entity ID.
If several effects update one node, it writes the node once at the
first position. A full verifier reconstructs the exact list and rejects
missing, unrelated or inconsistent mutations.

Creating a principal with the key of an active or draining member binds
that node unless its existing principal survives the decision. Appointing
a leader or standby with no node admits one active node with the same
signing key. The submission supplies the node record. Only the leader's
node at genesis can receive capabilities on admission this way.

### C. Law index

The [data model](#relationship-to-the-data-model) defines {{lawCount}}
laws across the modules covered by this specification. Each expandable
entry lists the laws of an entity, operation or other declaration and
links to its source. The index includes the uniqueness and immutability laws implied by
each key, the identity law for each singleton and the instance laws
implied by enum transitions.

Access law numbers carry an `A` prefix here to distinguish them from
[state law numbers](#declarations-and-identifiers) on the same declaration.

{{lawIndex}}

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

The `ProposalHeader` and corresponding `EventHeader` have identical
bytes in this example. The author and operation come from
[§](#anatomy-of-a-log). The value `author_time = −1` illustrates
ZigZag encoding. The six rows concatenate in tag order.

| Field | Value | Expected bytes |
| --- | --- | --- |
| `author_kind@1` | `Agent` | `08 09` |
| `author@2` | 7 | `10 07` |
| `session@3` | Absent | No bytes |
| `author_time@4` | −1 ms | `20 01` |
| `operation_id@5` | `0x0001001c` | `28 9c 80 04` |
| `nonce@6` | `01 02 03 04 05 06 07 08` | `32 08 01 02 03 04 05 06 07 08` |

Both records embed this 20-byte header at field 1, preceded by
`0a 14`. For an all-zero nonce, the fixed array in `ProposalHeader`
uses the default encoding. The corresponding optional nonce in
`EventHeader` is present and encodes all eight bytes. The
[proposal digest](#proposal-digest) always uses `EventHeader`.

#### Split mutation

The [`PlainValue`](../datamodel/entities/core/plain_value.dm) update
in [§](#anatomy-of-a-log) changes entity 18 in space 2 to version 4.
The key is `LOG_LEVEL`, the value is `info` and `directory_id` is
absent. Here `A` denotes the encoded mutation header, `R` the redacted
partition and `U` the unredacted partition.

```text
A       08 05 10 02 18 12 20 04
R       12 09 4c4f475f4c4556454c 22 04 696e666f
U       08 12 18 02
```

The complete entity is 25 bytes, `12 11` followed by `R`, then
`1a 04` followed by `U`. For this update the entity is unchanged
by acceptance. The [encoding of the body](#mutation-body-encoding)
differs as follows, including the outer field key and length.

```text
ProposedMutation.body@2   12 1b 0a 19 12 11 R 1a 04 U
EncodedMutation.full@2    12 19       12 11 R 1a 04 U
```

For the [body commitment](#mutation-body-commitments), the prefix `0a 04`
before `U` gives `B = 0a 04 08 12 18 02`. A redacted reader receives
`U` and the single commitment `H(R)`. Both readers compute the same
`C` and the same [mutation hash](#branch-heads) `M`.

```text
C = H("OpenDeploy/parts/v2", H(B), H(R))
M = H(H(A), C)

H(A)  f1fd644b3511fb736db0e0f71b4fdb86ead442fe5120c93c160b000c721628cd
H(B)  d7b3b4a208e096cdd3947c0405ef7bc77a47cdbf07aefb96fffd49477a835233
H(R)  9709b39b641c5a0e873683707a87ab4000f768ce4c29ea0d38bf11b0d0bb7203
C     966a329bffcea9e949a3dbdc7fc1892affaede20a6519c4c7813147a4f2d67f5
M     b40d19b1c911d8d0a30ddea5e3eb5e0b024b21f11d17ab3e576cadbc9925c05a
```

#### Signing input

The example uses the [write header](#write-header) above, the single
[split mutation](#split-mutation), a cluster ID of 32 bytes each equal to
`11` in hexadecimal and agent signing key ID 5. The update requires
no ID substitution or admission digest. The agent signs the 32 raw
bytes of the [proposal digest](#proposal-digest) `D`.

```text
H(enc(write_header))
812d2c3caabefff6c3b163b5380c64d007ae17041b427064d69bb51bb72d4b64

D
4942534c8f5a01735824505a3b88dd1a85febe41fa1454a94946c6bd8dc0755d
```

The [passkey challenge](#passkey-writes) example uses the prefix
`00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f` and a synthetic
digest of 32 bytes each equal to `ab` in hexadecimal.
The `challenge` string in the client data must be

```text
AAECAwQFBgcICQoLDA0OD6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6ur
```

#### Canonical proof vector

The [version 1 template](#compact-webauthn-encoding) uses the synthetic
challenge above, origin `https://example.org` and an empty suffix.
Here `key_id = 5`. The authenticator data is `H("example.org")` followed
by `05 00 00 00 00`. The synthetic DER pair `30 06 02 01 01 02 01 02`
exercises the encoding without a signing key.

```text
H(client_data_json)
338eac5679d9ec3d9f17e5282b5202939f674d57f9ca039246aa695fbcbdfc89

P = H(enc(CanonicalWriteProof))
ba47fef286c9fff48160ae5259325e58be47069ed80980183110478952fa1551
```

The complete proof occupies 213 bytes and the compact proof 107.
Both produce the same 89 canonical bytes. These sizes apply to this
[encoding vector](../rust/crates/datamodel/src/authority/passkey.rs)
with its eight-byte synthetic signature.

#### Custodial secret

This vector tests encoding and commitment order. It uses synthetic
bytes for ciphertexts and proofs. `xx × n` means `n` copies of the
hexadecimal byte `xx`.

The secret has ID 9, key `sample`, space ID 3 and no directory. Its
`key_id` is 300 and `encrypted_value` is `06 × 72`. The encoded
`DataKeyWrap` has `point = 01 × 32`, `ciphertext = 02 × 72`,
`challenge = 03 × 32`, `response = 04 × 32`, `second` absent and
`origin = 05 × 32`. The resulting `W` is 210 bytes.

The stored `CustodialSealed` record contains `wrap_hash = H(W)`,
guard key version 1, ciphertext `07 × 226` and nonce `08 × 24`.
The unredacted partition `U` is `08 09 12 06 73616d706c65 18 03`.
The four [commitments](#mutation-body-commitments) in the redacted frame are
`H(R)`, `H(ac 02)`, `H(06 × 72)` and `H(W)`, respectively.

```text
H(R)      3cac26cbed1036604234f3c1f305e2b211381f66371a884e7eda9e49dd02cb20
H(ac 02)  6ab5d0d823d6c395820281f3293fd1b68db260f3a861997cb2d3a42a2c9bc16a
H(06×72)  5dc9b30dfe5f29789e8681daf25909bca763fc80195f7c7523ce3452b0c3f215
H(W)      1f98e351c4b72889dc5aae8f6834c96da2cdf20843fb865d5ed77654ed639328
C         c1fc7bfc32a77b2dc33bf756f099edafa02b1879cd83e9cf93d7596c1f13e991
```

Changing only the guard ciphertext changes `H(R)` and `C`. The last
three commitments and the [content hash](#guard-seal)
remain unchanged.

```text
content  b6f222ba7a64455ab9ad5b482b6be5021e144e0a43b330c5cf86169b4a92c44a
```

#### Branch heads and block seal

This example uses the [positions in block 42](#branch-heads) with
synthetic inputs. Here `time = 1234`, `epoch = 3` and `write_seq = 149`.
The previous history hashes each consist of 32 copies of `01`. The
cluster ID and the core and reported state roots follow the same
pattern with `02`, `03` and `04` respectively. Each event hash consists
of 32 copies of its position encoded as a single byte (`92`, `93`,
`94` or `95` in hexadecimal). Both histories use the same event hash
at position 148.

```text
Core history hash
0bd34ae248f3296313567f18adf729622d332eed214698e6da7907be5e1bb27f

Reported history hash
cb2c1dc5a68584f85eaec74931c4a7de25ac6619702d6be24d9f974eaa18a636

H(enc(core_head))
0168bbfaa1df251253fd14ff292ec758d5dbe7e1cb8d6b17477adf99503c9e55

H(enc(reported_head))
32bd806aaab6eb6ee49dcb60a9f55e368bb6e78562b07db100d6beaf420ceed7

Block seal digest
38e074b4db9344e00cadb5bed7aa9e0e212d44b6937db85862207349f8220664
```

#### Control decisions

Three consecutive decisions exercise the
[control digest](#control-digest). The values come from the files
[`genesis.txt`](../rust/crates/control/vectors/genesis.txt),
[`policy.txt`](../rust/crates/control/vectors/policy.txt) and
[`leadership.txt`](../rust/crates/control/vectors/leadership.txt), which
also hold the complete `changes` and resulting `state` of each decision.
The first two `state` values occupy 1,672 bytes each and the third 1,746
bytes. Each `changes` ends with the operation ID as `18 81 80 14`.

The founding decision creates Ed25519 principals 1 to 5. Their private
seeds are `01 × 32`, `02 × 32`, `03 × 32`, `0a × 32` and `0b × 32`.
Principals 1, 2 and 3 sign for the root with threshold 2. Principal 4
leads and principal 5 is the standby. Wrapping recipient 1 has the
custody key `01 × 32` and recipient 2 the guard key `02 × 1216`.
Entitlement 1 gives principal 4 `AllSpaces` and ingress. The policy is
`TrustedLeader` with the minimums `Projection` for workers and
`Entities` for custodians. `ClusterIdentity` holds the CA fingerprint
`07 × 32` and the nonce `09 × 32`. The decision has no signatures and
its `changes` occupy 1,823 bytes. Its head is the cluster ID.

```text
control_seq   1
previous      0000000000000000000000000000000000000000000000000000000000000000
state_hash    916841edc8e3507dff1c5a3e196cb446d770814907562fad3eec33c13f61a943
control_head  92f6be6b130bb3ed00e2ad3a18cc838d847b55412281ded838a1213c81b8847b
```

In decision 2 the root updates `VerificationPolicy` to `VerifiedWrites`
with the minimums `Redacted` and `AuthenticatedReplay`. Principals 1
and 2 sign the head as `Root`.

```text
control_seq   2
previous      92f6be6b130bb3ed00e2ad3a18cc838d847b55412281ded838a1213c81b8847b
changes       0a 17 16 0a 09 08 f3 07 10 02 18 01 20 02 12 09 9a 3f 06 08 02
              10 02 18 04
              18 81 80 14
state_hash    8492556c564bbcb5901d82d617ff43d0ca6c8a1c536c64fd5307a3b787523dab
control_head  b7c016b04949c072ff688cfadc6a2d79d4c6f09ec087ac5f709970719204e22a

Signature of principal 1
f6d7f03485b8b60be2766584c8bc4273b2e945d83e81369a7c4af54b44eda398
a06c5dc2f3a7c239d67f6795c4262cce9f5fe3d8630a2963fe526ea72a8b5800

Signature of principal 2
57fb61598033bb8205919498b171a382ba89a1214c3b6ae4b8f94a259f518848
0556b72b2bedea71d88fa33d4f7640f6630ce303c6a0d1cefa41880cab4b4d0f
```

In decision 3 the root promotes principal 5. The decision updates
`LeaderAssignment`, deletes standby assignment 1 and creates standby
assignment 2 for principal 4. The `resume_from` of the new
`LeaderAssignment` names block 3 with the core head hash `03 × 32`, the
reported head hash `04 × 32` and write 30. Principals 2 and 3 sign the
head as `Root`. The leadership epoch is 2 afterwards.

```text
control_seq   3
previous      b7c016b04949c072ff688cfadc6a2d79d4c6f09ec087ac5f709970719204e22a
changes       0a 7e
              5c 0a 09 08 ed 07 10 02 18 01 20 02
                 12 4f ea 3e 4c 08 05 12 48 08 03 12 20 (03 × 32)
                 1a 20 (04 × 32) 20 1e
              0b 0a 09 08 ee 07 10 03 18 01 20 02
              14 0a 09 08 ee 07 10 01 18 02 20 01 12 07 f2 3e 04 08 02 10 04
              18 81 80 14
state_hash    ff14b9e1d8df55a40e6e6748cfafe9262c57037dcaf8bcbafdeb69d8dc987dd8
control_head  5f4e0d44fd18cf00302987084950e14db793c34056384a6a7c52c6fd0049f6be

Signature of principal 2
511e0ab46b99086e775654473028d063b90b5b0fe721046467dc2e8ea342adf7
32106d6234853ba58ab02d9a9ad1fb4358bbcb539e66c7d9845bd1a0148a5e00

Signature of principal 3
657cadb1bc07032a7dea836395eabf8acf2f7bf7004d468134ef80f9eaba5d47
fc1bec7df3b2bdec61157c1d182a4f73e928f90477b5bf37a1ef908ff03a100f
```

#### Entity patch example

This example illustrates [canonical entity patches](#canonical-entity-patches)
independently of block storage. An [`InstanceStatus`](../datamodel/entities/reported/instance_status.dm)
for instance 9 changes from `Running` to `Stopped`. The node clears
`runner.running_pid` (previously 42) and advances `updated_at` from
10 to 11. The two columns show the partition wrappers and their contents.

```text
           Redacted              Unredacted
Before     12 04 22 02 08 2a     1a 08 08 09 10 14 22 02 18 02
After      12 02 22 00           1a 08 08 09 10 16 22 02 18 03
Patch      12 03 26 01 0c        1a 06 10 16 26 02 18 03
```

Both partitions merge the existing `runner@4` record (`26`). On the
redacted side `0c` clears `running_pid@1`. The record remains present
even though it is now empty (`22 00`). On the unredacted side `10 16`
replaces the timestamp and `18 03` selects `Stopped` inside the runner.
The unchanged instance ID contributes no patch bytes.

Applying the patch to `Before` yields exactly `After`. In this edition
the block carries `12 0e` followed by the 14 bytes of `After`.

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
| `EncodedMutation` | `0a 08 08 08 10 02 18 02 20 03 1a 03 12 01 61` | Reserved patch tag 3 in a block |
| `BoolSetting` | `0a 02 08 02` | Invalid boolean |
| `map<string, u64>` | `01 62 01 01 61 02` | Key `"b"` precedes `"a"` |

### E. Canonical binary encoding

This appendix is normative for OpenDeploy. It defines the encoding
of complete values, including updates, and a separate encoding for
the [difference between two values](#canonical-entity-patches).

For a declared type, `enc(x)` is the canonical byte sequence representing
`x`. The enclosing field or protocol supplies the type and byte length.
A decoder must consume the entire input and reject any encoding that
differs from the rules below. Byte literals are hexadecimal.

#### Integers and lengths

`V(n)` encodes an unsigned 64-bit integer in base 128, least significant
group first. Each byte carries seven bits of the value. Its high bit is
set on every byte except the last. Only the shortest representation is valid.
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

An ordinary field is a non-optional record field. It is omitted exactly
when its value is zero, false, an all-zero fixed byte array or a
length-delimited value with an empty payload. Both floating-point
zeros count as zero. An encoded floating-point value retains all 64
bits. Decoding an omitted field supplies the corresponding default.
An omitted nested record
decodes from the empty byte sequence. An explicitly encoded default in
an ordinary field is invalid.

An optional field (`?T`) is omitted exactly when absent. A present
field encodes as `T` even when its value is the default. For example,
an absent `?bytes` at tag 1 contributes no bytes. A present empty value
contributes `0a 00`.

A union (`oneof`) encodes exactly one field using the selected
alternative's tag. The selected field is always present, including for
false, zero or an empty record. If the alternative itself has optional
type and its value is absent, its key has wire type 3 and no payload.
An empty union is invalid. An enum must likewise select a
declared case.

#### Split records

The following rules determine the field partitions of a
[split entity](#field-partitions) from its declaration.

1. At the entity root all fields start unredacted. A `[redact]`
   annotation moves the field and its descendants into the redacted
   partition. A nested `[unredact]` restores that branch to the
   unredacted partition. The nearest annotation wins.
2. Both partitions retain the original field tags and nesting. A list,
   array or map belongs entirely to one partition.
3. An ancestor spanning both partitions retains its structure in both.
   Optional presence and the selected union alternative must agree.
4. Each partition encodes as a record. The complete split entity is
   `12` followed by `L(R)`, then `1a` followed by `L(U)`, where `R`
   is the redacted partition and `U` the unredacted partition. Both
   fields are present even when empty.

The decoder reconstructs the record by joining corresponding branches.
It must reject misplaced fields and inconsistent shared structure.

#### Mutation body encoding

`E` denotes the complete encoded entity at the corresponding stage of
the [write](#anatomy-of-a-write). A proposal encodes its `ProposedMutation`
directly. Each `StoredMutation` in a block has the following physical
representation.

{{bunait-block block/block type EncodedMutation}}

Both representations begin with `0a` followed by `L(enc(header))`.
A delete ends there. For a create, update or clone, field 2 follows
as `12` and `L(b)`, where `b` is determined by the entity type.

| Field | Unsplit entity | Split entity |
| --- | --- | --- |
| `ProposedMutation.body@2` | `0a` followed by `L(E)` | `0a` followed by `L(E)` |
| `EncodedMutation.full@2` | `0a` followed by `L(E)` | `E` |

For a split entity, the two partition tags 2 and 3 occur **inside**
`full@2`. The other entries in the table use `payload@1`.
[Appendix D](#split-mutation) shows the bytes of a split update.

At the same level as `header@1`, tag 3 is reserved for a future
`patch@3` alternative to `full@2`. Block format 5 rejects tag 3 in
all cases, including when `full@2` is also present.

#### Lists and maps

A list concatenates its items in order. A map concatenates alternating
keys and values. Neither carries an element count. In a field, the
outer length delimits the entire collection.

Each item, key or value uses the value column above without a field key
or default omission. This retains the length prefix of each string,
record or nested collection. An optional item is `00` if absent or
`01` followed by the item encoding if present. A byte list (`[]u8`)
uses one raw byte per item.

Map keys occur in strictly increasing order by value. String ordering
is lexicographic over unsigned UTF-8 bytes, excluding the length prefix.
Duplicate or unordered keys, incomplete pairs and truncated items are
invalid. [Appendix D](#d-test-vectors) gives examples.

#### Canonical entity patches

For a fixed entity type, `diff(A, B)` is the unique patch from complete
canonical bytes `A` to complete canonical bytes `B`. The inverse
operation satisfies `apply(A, diff(A, B)) = B` byte for byte.
These functions describe a representation of a change. They grant no
authority to change state and do not replace the [mutation laws](#laws).
This edition accepts only complete values in proposals and blocks.

A record patch visits field tags in strictly increasing order. The
first matching row determines what it emits for tag `t`. Presence
here means presence in the [canonical encoding](#omission-and-presence).

| Field in the two records | Patch bytes |
| --- | --- |
| Identical, including absent in both | None |
| Present only in `A` | **Clear** with `V(8t + 4)` and no payload |
| Present only in `B` | The complete encoded field from `B`, including its key |
| A record present in both | **Merge** with `V(8t + 6)` followed by `L(p)`, where `p` is the recursive record patch |
| A union selecting the same record alternative in both | Merge the union as described below |
| Any other change | The complete encoded field from `B`, including its key |

Clear restores the omitted default of an ordinary field or removes
an optional field. Setting an optional integer to a present zero
uses its ordinary encoding. Scalars, strings, byte sequences, arrays,
lists and maps are replaced as whole values. A new record is also
carried whole. An existing record always uses merge when its contents
change and it remains encoded, even if replacement would be shorter.

For a union field `t` with a record present in the same alternative
`a` on both sides, the merge is `V(8t + 6)` followed by
`L(V(8a + 6) || L(p))`, where `p` patches the selected record and
`||` denotes concatenation. A change of alternative or a change to
a scalar alternative replaces the whole union field.

An unsplit entity uses the record patch directly. For a split entity
the two records are compared independently. The patch is `12` followed
by `L(pR)`, then `1a` followed by `L(pU)`, with the redacted patch
first. Both fields are required. Equal inputs yield an empty patch for
an unsplit entity and `12 00 1a 00` for a split entity.

Application preserves omitted fields, removes cleared fields, replaces
ordinary fields and recursively applies merges to their existing
records. The input and output must be canonical values of the declared
type, including consistent shared structure across partitions.
A patch `P` is valid only if `diff(A, apply(A, P)) = P`. This excludes
redundant operations, alternative encodings and merges on absent
records. Wire types 4 and 6 are invalid in complete values.
[Appendix D](#entity-patch-example) gives a worked example.

**Informative.** The first intended use of the reserved block tag is
an update in a [Reported-only write](#core-and-reported-state), using
the preceding version of that entity as the base. A reader would
restore the complete entity before verifying the write. Core-only and
mixed writes would continue to carry complete bodies.

### F. Cryptographic constructions

The [byte conventions](#hashes-and-commitments) apply throughout.
Quoted strings are literal UTF-8 bytes, including spaces, case and
punctuation. A message has a prefix only where its formula specifies
one. This appendix distinguishes [signing inputs](#signing-inputs),
[commitments](#commitment-domains), [state roots](#state-root-calculation)
and [key derivation](#key-derivation-domains). The [compact WebAuthn
template](#compact-webauthn-encoding) specifies the bytes needed to
reproduce an assertion.

#### Signing inputs

The table lists the messages signed under this edition. A reference
to a digest means the 32 digest bytes. An unsigned copy of a message
omits the optional `signature` field before encoding. The signature
scheme is Ed25519 unless the row specifies another scheme. A signer of
the root uses the [scheme](#signature-schemes) of its principal.

| Message | Signer | Signing input |
| --- | --- | --- |
| Control decision | [Control signer](#control-authorisation) | [`control_head`](#control-sequence-commitments) |
| Ordinary proposal, including a node report | [Required signing key](#signing-requirements) | [`D`](#proposal-digest) for Ed25519 or native P-256, with the [scheme-specific rules](#signature-schemes) |
| `KeyLogin` | Native user key | `H("OpenDeploy/key-login/v1", cluster_id, challenge, BE64(len(username)), username, public_key)`. The length counts UTF-8 bytes. The key signs the digest with Ed25519 or native P-256 as for a write |
| [Write of the root](#root-write-proofs) | Signers of the root, by threshold | [`root_write_digest`](#root-write-proofs) |
| [Root bundle file](#root-bundle-and-phrase) | Every signer the bundle lists | [`bundle_digest`](#control-sequence-commitments) |
| `RootRecovery` | One signer of the root | `H("OpenDeploy/root-recovery-read/v1", cluster_id, challenge)` |
| `RecoveryCopies` | One signer of the root | `H("OpenDeploy/recovery-copies/v1", cluster_id, challenge)` |
| `RootAdmins` | One signer of the root | `H("OpenDeploy/root-admins/v1", cluster_id, challenge)` |
| WebAuthn assertion | Passkey | ES256 over the 37 authenticator bytes followed by `H(client_data_json)`. The challenge binds the [proposal](#passkey-writes) or [login](#user-login) |
| Block seal or signed resume point | Leader of the sealed block | [Block seal digest](#block-seal), without a prefix. A resume point reuses the signature |
| `CheckSignedLink` | Link copy key | `H("OpenDeploy/check-signed-link/v2", BE32(operation_id), BE64(key_id))` |
| [Agent access request](#agent-approval-and-collection) | Agent invitation copy key | Literal `"OpenDeploy/agent-request/v1"` followed by `cluster_id` and `enc(AgentAccessIntent)`, signed directly |
| [Enrolment signature](#node-enrolment) | Signing key of the enrolling node | `H("OpenDeploy/node-enrolment/v1", cluster_id, BE64(invite_id), BE64(len(enc(signing_key))), enc(signing_key), tls_key_fingerprint, wg_public_key)`. The length counts bytes. The signature is stored in `Node.enrollment_signature` |
| Custody offer | Leader | `H("OpenDeploy/custody-mint/v2", enc(terms))` over the [offer terms](../datamodel/entities/core/custodian_contribution.dm) |
| `Cluster.AcquireCustody` | Node bound to the contributing principal | `H("OpenDeploy/node-write/v1", cluster_id, BE32(operation_id), node_write_v1)` |
| Secret release | Requesting key | [`Q`](#secret-releases), using the literal prefix `"OpenDeploy secret release v1"` |
| [Key request](#key-material-transfers) | Requesting principal | `H("OpenDeploy/key-request/v2", cluster_id, enc(request))` with 64 zero bytes in `signature` |
| [Key transfer](#key-material-transfers) | Sending principal | `H("OpenDeploy/key-transfer/v2", enc(unsigned_transfer))` |
| [Cluster CA request](#cluster-ca-rotation) | One signer of the root | `H("OpenDeploy/cluster-ca-request/v2", cluster_id, control_head, nonce, BE32(signer_id))` |
| [Cluster CA offer](#cluster-ca-rotation) | Leader | `H("OpenDeploy/cluster-ca-offer/v1", request_digest, fingerprint)` |
| [Custody restore](#assisted-recovery) | One signer of the root | `H("OpenDeploy/custody-restore/v2", cluster_id, enc(request))` with 64 zero bytes in `signature` |
| [Durable replica receipt](../rust/crates/engine/src/replica.rs) | Standby | `H("OpenDeploy/replica-durable/v1", BE64(standby_id), block_seal_digest)` |

For `Cluster.AcquireCustody`, the verifier reconstructs one proposed
`CustodianContribution` create with ID zero. The `node_write_v1`
signing input uses fixed field numbers independent of the proposal
envelope. It binds the contributing node, author time, proposed
mutations and nonce. It omits the session and signature. The verifier
checks the raw signature in the event, the leader's signature in the
offer, the holder and the matching recovery material in the
immediately following `System.AcquireCustody`. The leader authors the
contribution for a key of the leader scope, and the verifier checks
its signature against the leader's principal at that decision.
The key request, key transfer, agent access request and
release request are live exchanges. They have no corresponding author
proof in the log.

The data model reserves `System.Prune` and `System.SetManagedRetention`
for [retention](#pruning). Both require leader signatures. The current
[implementation](../rust/crates/engine/src/validation.rs) supports
only indefinite retention.

*To be written:* signing inputs for the two reserved retention operations.

#### Control sequence commitments

Each [control decision](#anatomy-of-a-control-write) commits to the
canonical [changes](#type-ControlChanges) and [resulting state](#type-ControlState).
Each list of live entities is ordered by increasing ID. The state
includes their versions and the allocation counters. It excludes the
head being computed.

```text
changes      = enc(ControlChanges)
state_hash   = H("OpenDeploy/control-state/v1", enc(state))
control_head = H("OpenDeploy/control/v2", previous, BE32(control_seq),
                 changes, state_hash)
```

At genesis `previous` is 32 zero bytes. The first head is the cluster
ID. Each successor takes the previous accepted head. Signers sign
the same 32-byte `control_head`. The outer singleton ID and signatures
are outside the digest. Readers derive the predecessor and state hash
locally. [Appendix D](#control-decisions) gives three test vectors.

`ControlChanges` contains the operation ID, ordered mutations and, only
for a [leader replacement](#leader-replacement), `effects`. The latter
covers the accepted [mutation hashes](#branch-heads) of the `n`
operational mutations following `ControlWrite`, in order.

```text
effects = H("OpenDeploy/control-effects/v1", BE64(n), M₁, …, Mₙ)
```

A [checkpoint pin](#control-checkpoints) uses the complete
[checkpoint](#type-ControlCheckpoint). Each [root bundle](#root-bundle-and-phrase)
signer signs the public bundle without the enclosing file's signatures.

```text
checkpoint_digest = H("OpenDeploy/control-checkpoint/v1", enc(checkpoint))
bundle_digest     = H("OpenDeploy/root-bundle/v2", enc(bundle))
```

#### Commitment domains

The [control domains](#control-sequence-commitments) are defined above.

| Domain | Computation or use |
| --- | --- |
| `OpenDeploy/guard-key/v1` | [Commitment](#secret-guard) to one guard key version in its `GuardKey` record |
| `OpenDeploy/node-key-fingerprint/v1` | [Fingerprint](#node-seed) of a node signing key that an operator compares |
| `OpenDeploy/parts/v2` | [Split mutation body](#mutation-body-commitments) |
| `OpenDeploy/admit-user/v1` | [Admission digest](#operation-specific-signing-context) over the target user's unrevoked credentials |
| `OpenDeploy/custody-origin/v1` | `H("OpenDeploy/custody-origin/v1", H(enc(write_header)), BE64(0), M₀)`, where `M₀` hashes the first proposed secret mutation before adding the encrypted value or guard seal |
| `OpenDeploy/keeper/v2` | [Guard seal associated data](#guard-seal) binding the assigned secret ID to the encrypted content |

`D` uses `OpenDeploy/authored-write/v3` for ordinary proposals,
including [custodial value writes](#author-and-leader-commitments).
The [Rust custody helper](../rust/crates/datamodel/src/signing.rs)
also computes a separate digest with `OpenDeploy/custodial-write/v1`.
That helper supplies no additional signature requirement for a
`WriteProof`.

#### Share proofs

A [`ShareProof`](../datamodel/entities/core/custodian_pair.dm) shows
possession of a private share without disclosing it. The group is
ristretto255 with order `ℓ`, base point `G` and
[second generator](#key-derivation-domains) `J`. The second generator is
the ristretto255 element derived from the SHA-512 digest of its domain
string. A TDH2a share is a pair of scalars `(x, y)` with the public
point `U = x·G + y·J`. `S` and `F` are those of the
[guard seal](#guard-seal), and `a` and `b` are fresh random scalars.

```text
context         = H(S, F("share proof"), F(control_head),
                    F(enc(custody_key)), F(holder), F(leader_point),
                    F(custodian_point), F(BE32(role)))
T               = a·G + b·J
challenge       = SHA-512(H(S, F("possession"), F(context)) || U || T) mod ℓ
response        = a + challenge·x mod ℓ
second_response = b + challenge·y mod ℓ
```

| Input | Value |
| --- | --- |
| `control_head` | The head that [custodian pairs](#custodian-pairs) prescribe for the write |
| `custody_key` | The [`CustodyKeyContext`](../datamodel/protocols/client/secrets.dm): the cluster ID, the suite and the `CustodialKey` with its established public key |
| `holder` | `BE32` of the entitlement ID, or the literal `leader and standbys` |
| `role` | 1 for the leader share, 2 for the custodian share |

Points and scalars use their canonical 32-byte encodings. The 64 bytes of
SHA-512 are read as a little-endian integer. The verifier rejects a
non-canonical encoding and the identity as a public point. It computes
`T = response·G + second_response·J − challenge·U` and compares the
recomputed challenge.

A Standard mint proves possession of the scope private key `x` in the
same way with `y = 0`. Its proof has no `second_response`, and the
`attempt` of the mint offer takes the place of `context`.

#### State root calculation

For each retained version of an entity, `metadata` denotes the
[`WriteMetadata`](../datamodel/materialised/write_metadata.dm) at
acceptance. It includes the block sequence, global write sequence and
block time, then the author kind, author ID, optional session, version
and author time in their declared fields. The original canonical value
bytes form `value`, which is empty for a deletion. `LE32` and `LE64` encode
unsigned integers in four and eight bytes, least significant first.

```text
element = H(LE64(entity_id), LE32(version), H(enc(metadata)), H(value))
series  = H(group, BE64(next_id), BE64(pruned_entities), BE64(pruned_versions))
root    = H((BE32(type_number) || series)...)
```

Retained versions form one group per entity type. Each `element` is a
little-endian integer. For a nonempty group, `group` is the sum of the
elements modulo 2²⁵⁶ encoded in 32 little-endian bytes. An empty group
contributes zero bytes. A nonempty group with sum zero contributes 32
zero bytes.

For each type, `next_id` is one greater than the highest ID recorded
for that type, zero before any allocation. Deletions preserve this
value and both cumulative prune counts. A type is omitted only when its
group is empty, `next_id` is zero and both counts are zero. The remaining
pairs are concatenated in increasing type number order within each partition.
An unchanged partition keeps its previous root. This [draft calculation](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
is provisional.

#### Key derivation domains

The following table records the purpose of each domain. Derivation
of private credentials is informative. A verifier uses the public keys
in the history and never needs a private key or a phrase.

| Domain | Purpose |
| --- | --- |
| `OpenDeploy/user-signing/v1` | HKDF-SHA-256 info for a [signing phrase](#signing-phrases), with the cluster ID as salt |
| `OpenDeploy/root/v1` | HKDF-SHA-256 salt for a [root phrase](#root-bundle-and-phrase) |
| `OpenDeploy/node/v1` | HKDF-SHA-256 salt for a [node seed](#node-seed) |
| `OpenDeploy/sealed-copy/hpke-x25519/v1` | HPKE info of a [recovery copy](#recovery-copies) for a custody recovery key |
| `OpenDeploy/sealed-copy/mlkem768-x25519/v1` | HKDF-SHA-256 salt of a recovery copy for a guard recovery key |
| `OpenDeploy/guard-recovery/v2` | Context of the recovery copy of a guard key version |
| `OpenDeploy/custodial-recovery/v3` | Context of the recovery copy of a custodial key or share |
| `OpenDeploy/key-transfer/x-wing/v1` | HKDF-SHA-256 salt of a [key material transfer](#key-material-transfers) |
| `OpenDeploy/custody/ristretto255-xchacha20poly1305/v4` | [Custody suite](../rust/crates/custody/src/lib.rs) hash prefix, as in [share proofs](#share-proofs), and HKDF-SHA-256 salt |
| `OpenDeploy/TDH2a/ristretto255/second-generator/v1` | [TDH2a second generator](../rust/crates/custody/src/proof.rs) derivation |

A root phrase is 24 words of the BIP39 English list, which encode 32
random bytes. HKDF-SHA-256 takes those bytes as input key material and
expands one 32-byte output per info label.

| Info label | Output |
| --- | --- |
| `signing` | Ed25519 seed of signer 1 |
| `custody recovery` | X25519 private key of the custody recovery key |
| `guard recovery` | Seed of the ML-KEM-768 with X25519 key pair of the guard recovery key |

A node seed is 32 random bytes. HKDF-SHA-256 takes the seed as input
key material.

| Info label | Output |
| --- | --- |
| `signing` | Ed25519 seed of the node signing key |
| `tls` | 256 bytes read as eight 32-byte blocks. The first block that is a nonzero big-endian number below the order of P-256 is the private scalar of the TLS key |
| `wireguard` | X25519 private key of the WireGuard key, clamped |
| `local store` | Key that encrypts the node's local key store. It is no part of the node's identity |

No key derivation label substitutes for a signing input.

#### Compact WebAuthn encoding

For `WebAuthnCompactV1` the reconstructed client data consists of
the following UTF-8 bytes without a trailing newline. The three
angle-bracketed terms denote byte substitutions.

```text
{"type":"webauthn.get","challenge":"<challenge>","origin":"<origin>","crossOrigin":false<suffix>}
```

- `<challenge>` is unpadded base64url of `random || D`, with `random = R`.
- `<origin>` is the public origin at the write.
- `<suffix>` is empty or starts with a comma. Its bytes must remain
  unchanged, including any additional fields before the final brace.

The [stored proof](#stored-write-proofs) is valid only if
`H(reconstructed_bytes) = client_data_hash`. A different template
requires a new tag.
