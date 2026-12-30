---
title: State protocol specification
version: 0.1
status: Draft
date: 29 December 2026
---

## Abstract

OpenDeploy is a system for orchestrating and securing what runs on a
cluster of nodes [machines]. What should be running is declared as
state, and nodes reconcile what they run against it. Every mutation to
the state is recorded in a log of hash-linked
blocks. The first control decision identifies the cluster. A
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
[§](#authorisation-state) describes the target cluster and space model.
The revised declarations precede runtime support. Sections marked
*To be written* identify decisions still needed before interoperability.

[Historical interpretation](#historical-interpretation) describes the
evidence needed to verify a history across editions. Appendix entries
use the same marker for outstanding reference material.

## 1. Introduction

### 1.1 Goals

Given the same history and verification scope, independent implementations
must agree on its validity and the state it produces. A verifier with
access to a cluster's block history must be able to establish the
audit and integrity guarantees described in [§](#guarantees-and-limitations).

### 1.2 Scope

This specification defines how participants represent, change, verify
and exchange cluster state. It covers signing authority, the views
participants may rely on and the meaning of their reports.

Communication rules cover the meaning and ordering of messages,
authentication and the effects of success or failure. Implementations
choose their transport, connection framing and storage layout.

The protocol defines which assignments and network policies are valid
and how workers receive them. Workload execution, local reconciliation
and the network behaviour those policies require are outside its scope.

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
| Node | A member with a stable node ID and separate signing, TLS and networking keys |
| Entity | A versioned record in the cluster's state, identified by its type and ID |
| Partition | The group of entity types whose history and state the log commits to together, either Core or Reported |
| Scope | The cluster or the individual space that [owns an entity](#entity-ownership) |
| Space | A named subdivision of the cluster that forms an administrative and security boundary around workloads and their resources. Each space has its own access grants and controls incoming connections from other spaces |
| Deployment | A versioned specification of a workload and how it should run |
| Instance | A record of one copy of a deployment version, its assigned node and its target state |

#### Participants

A participant can have several responsibilities. A leader can also run a
worker. Leadership, standby and custody each require a control principal
and can operate independently of worker enrolment.

| Participant | Responsibilities |
| --- | --- |
| Leader | Accepts writes, schedules work, adds consequences, builds and seals blocks, and distributes state |
| Standby | Replicates the full log and retains the [control material](#control-material) needed to take over as leader |
| Worker | Reconciles workloads against its node projection and reports their status |
| Verifier | Replays the log and checks that the history conforms to the protocol |
| Distributor | Verifies history and supplies trusted worker projections |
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
| [Root write](#root-write-proofs) | An administrative or recovery write authorised by the root signing threshold. It carries a `RootWriteProof`. Control decisions carry their signatures inside `ControlWrite` |
| Permission | An [enum value](#permissions-and-scope), such as `deployment.write`, whose meaning comes from the access laws that require it |

An agent can sign a write on behalf of a user. The user is the author.
[§](#signing-authority) explains how a verifier links the signing key to the
author.

#### History and change

| Term | Meaning |
| --- | --- |
| Log | The ordered sequence of blocks in the accepted history |
| Block | A group of accepted writes and a block seal |
| Retained state | The entity versions and other facts the protocol requires the cluster to preserve at a block |
| Replica | A local copy of cluster state at a particular block. The leader and each standby maintain full replicas covering both Core and Reported |
| State root | A [commitment](#state-roots) to a partition's retained state after a block |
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

A participant with several roles must meet the requirements of each.
Examples and implementation notes are informative.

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
rule has one definition.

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

The leader appends hash-linked [blocks](#blocks) to the log.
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

The diagram below illustrates how a change to `LOG_LEVEL` appears in
the log, from block 42 through write 146 to the individual mutation.

{{figure od-block-detail}}

### 2.2 State and projections

#### Cluster state

Applying accepted writes in log order produces the state of the cluster
at the end of each block. The protocol defines what the leader must
[retain](#retained-state) to answer queries and continue processing
writes. This includes earlier versions and facts such as the next ID
to allocate, even when every entity of a type has been deleted.

An entity's type determines its **partition**, Core or Reported.
Its [owner](#entity-ownership) determines its **scope**, the cluster
or one space. For an instance in the `prod` space, Core records its
placement on a particular node. Reported records the status observed
by the worker. Both records belong to `prod`.

#### State commitments

A [commitment](#hashes-and-commitments) is a compact way to identify
an exact set of data. A standby restoring a snapshot can recompute
each partition's [state root](#state-roots) and compare it with the
root it trusts for that block.

Smaller commitments let participants check just the part they need.
The Core root groups [authorisation state](#authorisation-state)
by scope. `C` covers the cluster and `S(A)` covers space A. The two
partition roots together determine the **cluster state root**.

{{figure od-state-commitments}}

With a trusted block reference and [evidence linking the set to
Core](#authorisation-commitments), a participant can check that it
has all of `C` without receiving deployments, secrets or space grants.

The structure also helps detect conflicting edits. Alice signs a
grant change in A against the [history she reviewed](#authorisation-dependencies).
An intervening grant in A invalidates that approval even if it changed
a different grant. An edit confined to B leaves it valid. Individual
[entity versions](#identity-versions-and-lifetime) still apply.

#### Projections

A **projection** selects or derives information for a particular purpose. A
[user's projection](#viewer-state) contains what they may see. A
[node's projection](#node-projection) can combine assignments with
routes derived from placements and network policies. It can draw on
several scopes without having a commitment of its own.

For example, the current API deployment is version 10 and a running
instance still pins version 8. The worker needs version 8 to reconcile
that instance. The Core root also covers version 9 while the protocol
[retains](#retained-state) it, even if no worker needs it.

### 2.3 Reconciliation

Each worker compares its node projection with what is running locally
and acts to bring the two into agreement. It repeats this process as
the projection changes or local conditions change.

Workers report their observations to the leader, which may revise
assignments in response.

The protocol defines the [obligations of workers](#node-obligations)
and the rules for reporting their observations. How workers reconcile
their local environment is outside the scope of this specification.
[Verification of the log](#guarantees-and-limitations) does not prove
that workers ran their assigned workloads or reported their observations
truthfully.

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
requirements is modelled as separate entities. For example, a user
can change their name in `UserProfile` without advancing the version
of their `User` record or any permanent credential (`UserKey`).

[Appendix A](#entity-catalogue) lists every entity type, its key
and its declaration.

### 3.1 Identity, versions and lifetime

Within the accepted history of a cluster, the pair
`(entity_type, entity_id)` identifies one entity. Core, Reported and
Control share a single numbering scheme. Control type numbers start at `1001`.

A version number identifies a particular state of an entity.
In the [example block](#anatomy-of-a-log), the update to `PlainValue(18)`
creates version 4. The type number is 5, the entity ID is 18 and the
previous version is 3.

The main log's [mutation header](#type-MutationHeader) carries the type
number as a `u32`, the entity ID as a `u64`, the mutation kind and the
resulting version as a `u32`.

Each entity type defines whether and under what conditions its entities
may be deleted. Once an entity is deleted, its ID cannot be reused
within that entity type in the same history. An ID allocated only in
[superseded history](#superseded-history) may identify a different
entity in the replacement history.

| Kind | Required prior state of the target | Version | Body |
| --- | --- | --- | --- |
| Create | ID never used for this type | 1 | New record |
| Clone | ID never used for this type | 1 | New record derived from the source |
| Update | Live at version `v` | `v + 1` | Complete replacement record |
| Delete | Live at version `v` | `v + 1` | Absent |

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

#### Entity lifecycles

Each entity type defines its own lifecycle. A common pattern is to
represent lifecycle state as a status enum with declared transitions.
Each change of status requires a write, whose position and time are
determined by the [accepting block](#time-and-ordering).

An entity's effective state may also depend on time or related
entities. For example, an active signing key becomes unusable when
its lifetime expires or its parent key is revoked, without requiring
a write to the signing key itself.

### 3.2 Declarations

The [`PlainValue` declaration](../datamodel/entities/core/plain_value.dm)
defines the contents of a configuration value.

{{bunait plain_value space vault_directory scalars:FileName scalars:SpaceNumber scalars:Label}}

`PlainValue@R5` declares a root type with global entity type number 5.
Each field has a name, a stable numeric tag scoped to the record and
a type. In `id@1: u64 [key]`, tag 1 identifies the field and `[key]`
makes its value the entity ID.

A `[singleton]` declaration fixes the entity ID at 1 without an
explicit key field. For example, each update of
[`LeaderAssignment`](#type-LeaderAssignment) advances the version
of the same entity.

In version 4 of `PlainValue(18)`, `value` is `info` and `space_id`
references space 2. Its name, `LOG_LEVEL`, and optional directory
belong to [`PlainValuePlacement(18)`](#type-PlainValuePlacement).
In that record, `?` in `?VaultDirectory.id` means the reference may be absent.

Some consumers receive a partially redacted version of the block log.
OpenDeploy defines two custom Bunait annotations, `[redact]` and
`[unredact]`, to specify which fields are withheld from these consumers.
Here, `value` is redacted. The placement separately redacts `key`. A nested `[unredact]` can keep a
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

#### File placement

A `Secret`, `PlainValue` or `Asset` holds versioned content in a fixed
scope. Its placement gives it a name and, optionally, a directory.
The two records share an ID and scope and advance independently.
[Internal secrets](#sealed-secrets) have no placement.

| Pinned resource | Placement | Namespace |
| --- | --- | --- |
| `Secret` | `SecretPlacement` | Vault in the space, or the system root |
| `PlainValue` | `PlainValuePlacement` | Vault in the space |
| `Asset` | `AssetPlacement` | Asset tree in the space |

Each placement and directory has one private field, `key@3`. Its
commitment lets a redacted verifier check sibling name uniqueness
across types in the same tree. Equal names give equal commitments.
Checking the spelling of a name requires the name itself.

A path resolves to a resource ID and content version when the author
prepares a pin. Renaming a file or moving it between directories uses
an ordinary `EntityWrites` update of its placement. The content version
and all pins stay unchanged, even if another file takes the old name.
The deployment specifies its own environment keys and mount paths.

Create the placement immediately after creating or cloning the resource
in the same write. Delete the placement immediately before deleting
the resource. Each action requires the corresponding resource permission.
A [cross-space move](#spaces) creates a new pair, rewrites the permitted
references and deletes the original pair. It preserves the filename and
may select a different destination directory.

### 3.4 ID allocation

For leader-allocated IDs, each entity type has its own consecutive
sequence. Each sequence starts at 1 unless the
[entity catalogue](#entity-catalogue) specifies a different starting ID.
Deleting an entity leaves the next ID unchanged.
[§](#from-proposal-to-accepted-write) defines proposal placeholders and
their resolution.

Some keys are fixed or derived. `SystemConfig` has ID 1.
`NodeObservedStatus` and `NodeReportedStatus` use the node ID.
`InstanceStatus` uses the instance ID. A [file placement](#file-placement)
uses the ID assigned to its resource.

For allocated [control entities](#control-entities), the proposer
assigns consecutive IDs from 1 per type in mutation order. A reference
to an earlier create uses its final ID before signing. Control state
retains each type's last allocated ID, initially zero, even if all its
entities are deleted. IDs and versions must never wrap.

### 3.5 Entity ownership

A **cluster-owned** entity belongs to the cluster scope. A
**space-owned** entity belongs to the scope of one particular space.
An entity keeps its owner throughout its lifetime.

[Visibility](#visibility) is a separate decision. A cluster-owned
domain allocation can reserve names for space A without being visible
to users of space B. Publishing one of those names creates a
space-owned ingress. The allocation remains cluster-owned.

| How ownership is determined | Examples |
| --- | --- |
| Fixed by type | The cluster owns nodes, the space register, domain allocations and control entities. |
| Stated in the record | A `SpaceGrant` names one space. On a `Source` or `Secret`, an absent `space_id` means the cluster. |
| Derived from a stable relationship | An instance belongs to its pinned deployment's space. An ingress retains its target space even when retargeted. |

Entity IDs remain unique within their type across the cluster. Each
type's laws state the scope in which names must be unique.

### 3.6 Spaces

A [space](../datamodel/entities/core/space.dm) groups related entities
such as deployments, secrets and configuration values. Space 1 is the
default space. A system secret has an absent `space_id`. There is no
space 0.

Creating a space grants no implicit rights over its contents.
The first [administrator appointment](#administration-and-recovery)
is a separate write. Creating the space also reserves the first
custodial key epoch for it.

A [cross-space move](../datamodel/protocols/client/writes.dm) is one write. It clones the source into the destination, rewrites the
required references and deletes the source. Pins to the clone name
its new ID and version 1. The author must have the permissions for
the deletion, creation and each referring edit in the affected scopes.
No grant moves implicitly with a resource. A surviving connectivity
reference to the old ID does not follow the clone.

[§](#sealed-secrets) specifies how a move affects a secret's seal.

### 3.7 Dependencies between scopes

The owner of a shared resource decides where it may be used. The
consuming space controls which of its authors may use it. Each check
uses the applicable [access law](#access-laws). A change to one side
can alter the other's view without a write in the other space.

#### Shared inputs

A deployment can pin files or mount a volume from its own space or
the default space. The same boundary applies to an ingress certificate.
Each reference requires the applicable permission in the space that
owns the input. A grant in production alone cannot authorise a pin
to a secret in the default space.

#### Domain allocation and ingress

A cluster [`DomainAllocation`](#type-DomainAllocation) reserves one or
more names for a single space. An exact name matches itself. A leading
`*.` matches one or more labels before the suffix, excluding the suffix
itself. Allocations to different spaces must never overlap.

| Allocated to A | Proposed for B | Result |
| --- | --- | --- |
| `alice.example.com` | `ben.example.com` | Allowed |
| `*.alice.example.com` | `alice.example.com` | Allowed |
| `*.example.com` | `ben.example.com` | Overlap |
| `*.example.com` | `*.dev.example.com` | Overlap |

A space publishes a hostname through [`Ingress`](#type-Ingress).
Publication requires an allocation and the appropriate permissions
on the target deployments. The hostname must be unique in the cluster.
Removing an allocation must leave every surviving publication covered.
A cluster administrator who also withdraws a publication must have the
corresponding space permissions.

#### Source definitions

A [`Source`](#type-Source) defines one repository or image origin,
its verification policy and an optional credential reference. A local
source serves its space alone. A cluster source serves exactly the
spaces its owner lists. An empty list shares it with none.

A deployment pins a source definition and identifies the executable
input. The author needs `source.use` in the consuming space as well as
the required deployment permissions. The origin must match the pin.
An approved source does not authorise changes to the command, mounts,
environment or other deployment fields.

A worker checks the pinned input before execution. A definition can
require an immutable input alone or also require a signature. A signed input
requires evidence under a key allowed by the pinned definition.
A repository signature alone cannot attest to a build output. An
image tag alone cannot identify the bytes to execute.

Availability and [credential release](#secret-releases) use current
state. Removing staging from a shared source stops new staging starts
and fetches once observed, including starts from cache. It leaves
production's pins and historical approvals intact. A running instance
need not stop solely because the source was withdrawn. Rotate a
credential by updating the source without rewriting deployments.

A runnable Nix input names the exact repository, build parameters
and a 40-digit hexadecimal commit. Its evidence covers the build
input. A runnable image names the exact image, version and SHA-256
artifact digest. Fetch and use it by digest. A stopped draft can
omit execution evidence until it is made runnable.

`PinnedInput` carries no input signature. For `SignedInput`, verify an
Ed25519 signature under a key in the pinned source version before
running. A change to that key list affects new pins. An offline worker
checks its last accepted view, including on cache hits. It cannot
detect a withdrawal that it has yet to receive.

Compute `input_digest = H(enc(ContainerSource))`. The signed message
is the following 32-byte digest. For a repository, `artifact` is one
zero byte. For an image it is byte 1 followed by the 32 digest bytes.

```text
H("OpenDeploy/source-input/v1", cluster_id, H(enc(SourceRef)),
  input_digest, artifact)
```

#### Declared connectivity

A virtual deployment version lists its outbound dependencies in
`connects_to`. An empty list permits no connections to other deployments.
An exact deployment ID follows changes of placement. `OwnSpace` includes
future deployments in the same space. Declaring a dependency within a
space suffices. A cross-space connection also requires a matching live
[`NetworkPolicy`](#type-NetworkPolicy) owned by the destination space.

An instance uses the declaration of its pinned version. During rollout
two versions on the same worker can have different permissions. Withdrawing
the last matching inbound policy removes permission for new connections
from both versions once reconciled. The source declaration stays unchanged.
A deleted target leaves an unresolved dependency. A new deployment with
the same name does not take its place.

Derive the relevant peers from actual instance placements. Eligibility
to host a deployment conveys no traffic rights. An instance may use
only its own permitted paths even if it shares a peer with another
instance. Reconcile placement and policy changes independently of
deployment restarts. The networking specification governs how a worker
enforces these paths.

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
ID `18` and space ID `2`. The **redacted partition** contains the value
`info`. A separate placement records the name `LOG_LEVEL`.

[Appendix E](#canonical-binary-encoding) specifies the encoding rules,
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
byte for byte. [Appendix D](#test-vectors) gives a worked example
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

The [`PlainValuePlacement` declaration](#type-PlainValuePlacement)
contains four `laws` blocks. Its `key` field also carries the value laws of the
[`FileName` scalar](../datamodel/entities/core/scalars.dm).

| Level | Reads | Example for `PlainValuePlacement` |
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

A refused write changes nothing. The [wire model](../datamodel/wire/write.dm)
defines the classes of refusal and their meaning.

If a write violates several rules, the leader may report any applicable
violation. The order of evaluation and the amount of diagnostic detail
are implementation-defined. The leader may disclose only information
the caller is authorised to see.

A leader may also refuse an otherwise valid write for operational
reasons, such as insufficient capacity. Local admission limits have
no bearing on the validity of a recorded write.

`LawViolations` can identify the laws violated and paths to affected
values in the proposed mutations. `truncated` indicates an incomplete
report. `LawIdentity` identifies the module, level, owner kind and
number, and law kind. Its final number is the law tag for a written law,
the field tag for an existence law and zero for key and transition laws.

See [failure and disconnection](#failure-and-disconnection) for retries.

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

[Appendix C](#law-index) indexes the laws declared in the data model.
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

Each permission belongs to exactly one level. A rule applies only
within its grant's scope. No cluster grant allows or denies a space
permission. No space grant affects a different space.

| Level | Permission families |
| --- | --- |
| Cluster | `cluster`, `user`, `node`, `space`, `cluster_access`, `space_administration`, `domain_allocation`, `node_access_policy`, `cluster_source`, `cluster_service_account`, `cluster_custody` |
| Space | `deployment`, `secret`, `plain_value`, `asset`, `network_policy`, `service_account`, `space_access`, `space_source`, `source`, `custody` |

For example, `space.manage` governs entries in the cluster's space
register. `space_access.manage` governs grants inside one space.
`cluster_source.manage` governs shared definitions. `source.use`
is always evaluated in the consuming space.

Use the stored target for an update or deletion and the proposed
owner for a create. A rule may narrow its targets to named deployments,
service accounts or sources. A list of existing entities cannot cover
creation. An unrestricted rule covers current and future applicable
targets within that scope.

### 6.4 Grants

Both [`ClusterGrant`](#type-ClusterGrant) and [`SpaceGrant`](#type-SpaceGrant)
can select named approved users, all approved users with optional
exclusions, or named cluster service accounts. A space grant can also
select service accounts owned by that space. A user selector never
includes service accounts. Only active users can exercise their
permissions. Account recovery preserves the grants.

Only users can hold `cluster_access.manage`, `space_access.manage` or
`space_administration.recover`. Check this restriction when binding a
template and when editing one that already has bindings.

Each space grant names exactly one space. Granting Alice the same
permissions in production and staging takes two grants. They may be
created together in one write and revoked independently. Neither
covers spaces created later. A policy selecting several spaces, such
as [`NodeAccessPolicy`](#type-NodeAccessPolicy), remains a cluster
resource and grants no user permissions.

Grant names are unique within their owning scope. An invitation
can suggest grants. Only approval with authorised grant creates
confers the suggested permissions.

#### Service accounts

A [`SpaceServiceAccount`](#type-SpaceServiceAccount) runs and receives
grants only in its own space. A [`ClusterServiceAccount`](#type-ClusterServiceAccount)
can run in any space. It needs a separate space grant for each space
where it exercises space permissions. For example, a CI runner in tools
can deploy to staging without receiving any access to production.

Attaching a workload identity requires `service_account.run_as` for a
space account or `cluster_service_account.run_as` for a cluster account,
in addition to deployment permissions. Check both the stored and proposed
accounts on update, including removal or replacement. Deleting a deployment
that uses a cluster account also requires permission to run as that account.

### 6.5 Grant templates

A grant supplies rules directly or binds a template of the same kind.
[`ClusterGrantTemplate`](#type-ClusterGrantTemplate) contains cluster
rules. [`SpaceGrantTemplate`](#type-SpaceGrantTemplate) contains space
rules. A shared space template is administered by the cluster. A local
template is administered and bound only in its own space. A shared
definition cannot name individual resources in a binding space.
A [binding](#type-SpaceTemplateBinding) can narrow the corresponding
rules to named deployments, service accounts or sources. It cannot
expand a rule or change the grant's space.

The built-in `cluster_admin` template grants cluster permissions,
including the power to appoint a space administrator. The shared
`space_admin` template grants administration of ordinary space
resources, including ingress and network policy. Neither template
delegates these powers to an agent. The declarations in
[Appendix A](#entity-catalogue) specify their contents.

A binding follows the current template by ID. Editing a shared template
changes `C` and takes effect for every binding at the same position.
The grants and local histories of the affected spaces stay unchanged.
A historical check uses the version in force at the write.

### 6.6 Access evaluation

Evaluate every permission against the state immediately before the
write, including earlier writes in its block. An action requiring
permissions on several targets must satisfy each check separately.
A grant created by the write cannot authorise any part of that write.

1. Select enabled grants of the applicable scope that include the author.
2. Expand template bindings and select matching permissions and targets.
3. For an agent acting on a user's behalf, consider only allows with
   `delegation_allowed` and apply all matching denies. For the user
   acting directly, ignore denies marked `delegated_only`.
4. A matching deny takes precedence within that scope. Otherwise an
   allow or an explicit entitlement in the access law suffices.

#### Example — Resolving Alice's permissions

Alice acts directly. Two enabled grants select her. The stored
`PlainValue(18)` belongs to space 2.

| Required permission | Grant rule | Result |
| --- | --- | --- |
| `plain_value.view` | Allow viewing plain values in space 2 | Matches space 2 |
| `plain_value.write` | Allow writing plain values in space 2 | Matches space 2 |

Both requirements for the update are satisfied. An additional rule
denying `plain_value.view` in space 2 would prevent the update even
though Alice would still hold `plain_value.write`.

### 6.7 Administration and recovery

A cluster administrator is a user holding `cluster_access.manage`.
The cluster must retain an approved administrator once it has one.
A user's ability to grant permissions is distinct from an agent's
ability to exercise delegated permissions. Treat grant management as
authority to confer permissions within the managed scope, including
on oneself. The initial contents of an administrator template do
not limit what the administrator can grant later.

A user acting in person with `space_administration.recover` can
appoint one approved user, including themselves, by creating an enabled
`SpaceGrant` bound to the built-in `space_admin` template. This is a
narrow exception to the normal grant creation law. It conveys no right
to edit other grants or inspect workloads before the appointment.

For example, Alice recovers administration of production. Her
[permanent key](#permanent-key-requirements) signs the appointment.
A subsequent write can use the new grant. Adding an otherwise
unauthorised production edit to the appointment write would cause
the entire write to fail. The appointment appears in production's
[authorisation history](#authorisation-history).

### 6.8 Visibility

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

### 6.9 Authentication boundary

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
covers the header, the [signing context](#signing-context) and every
proposed mutation in order. The optional `signing_context_hint` travels
with the submission and stays out of the log.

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
determines which mutations are permitted. [Appendix B](#operation-registry) lists the evidence,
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
acting for that user, including in `TrustedLeader`. For [root writes](#root-write-proofs)
the author kind is `Root` and the ID is the current `control_seq`.
The [founding writes](#genesis) use `Root` with ID 0.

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
   proof over the signed header, `Q` and any [signing context](#signing-context).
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
or previously known derived keys, such as the instance ID in `InstanceStatus`,
remain unchanged.

A [file placement](#file-placement) create proposes zero in both fields.
The leader copies the ID of the immediately preceding resource create
or clone into both. The verifier checks the pair, including the common
scope, then restores both zeros. A `UserProfile` create follows the
same rule, taking its ID from the immediately preceding `User` create.
Neither pair uses a reference placeholder for the derived key.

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
| `DeploymentMove` | Explicitly retargeted address, connectivity and volume references and network policy peers refer to the cloned deployment |
| `PlainValueMove`, `AssetMove` | Deployment dependencies pin the cloned value or asset |
| `SecretMove` | Deployment dependencies and ingress certificate pins refer to the cloned secret |
| `Cluster.AcmeAttemptCertificate` | The issuance attempt pins the new certificate secret when it is created |

The author of a [move](#spaces) supplies the clone, every required
referring edit and the source deletion. The verifier checks the complete
set of edits and the proposed pins to version 1. An optional connectivity
reference left on the old ID becomes unresolved. Retargeting requires
the authorisation of the referring resource's owner. If two grant changes
precede a deployment clone, references to it use `2^52 + 2`.
`EntityWrites` cannot use placeholders.

#### 7.5.4 Operation-specific transformations

The full operation ID selects the permitted transformation. It applies
only to the specified mutation kinds, entity types and positions.
[Appendix B](#operation-registry) lists the rules that apply together.
For example, deleting a secret through `EntityWrites` uses the default
rule. Moving a secret requires ID assignment, reference resolution where
applicable and a fresh guard seal.

**Custodial sealing.** In `SecretValue` (create or update),
`SecretMove` (clone) and `Cluster.AcmeAttemptCertificate` (create or
update), the first mutation is the `Secret`. For a custodial value, the
author omits the value and seal from the entity and supplies encrypted
material separately. The author commits to the secret, its initial
placement where present, all referring edits and the
[three custody digests](#custody-digests). The leader constructs the sealed
value, binding the guard seal to the accepted secret ID. The verifier
reconstructs the [author's commitments](#author-and-leader-commitments)
by omitting only the digest of the complete redacted partition. All other proposed
mutations remain covered, including any changes to pins. A system
secret follows the same rule. Its writer seals it to the key of the
[ingress scope or the leader scope](#sealed-secrets).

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
  For a [root write](#root-write-proofs) the upper bound is
  `604800000`, seven days. Root signers may be offline and
  sign at different times.
- No earlier accepted write may have the same request identity, including
  earlier writes in the same block. A mixed write counts once.

A refusal adds no entry to the set of accepted request identities.
After a restart or a change of leader, the same checks apply against
the accepted history.
An implementation may discard a request identity once its proposal can
no longer pass the time check. Recover the unexpired identities before
resuming normal admission. With incomplete history, refuse proposals
authored at or before the last unverified boundary. Blocks may share
the same timestamp.

If a receipt is lost, the client can resend the original proposal.
A new [passkey assertion](#passkey-writes) over the unchanged proposal
preserves its request identity. The leader must never apply the same
request twice in one history, even with a different proof. It rejects
a duplicate without returning the original receipt. A refusal alone
does not establish the outcome of the first attempt.

After learning that a handover superseded the original write, the
caller must refresh its view and check the intended targets before
retrying. Neither a receipt nor a request identity from the discarded
suffix establishes that the write appears in the accepted history.

A fresh nonce identifies a new proposal even if the mutations are
identical. Uniqueness laws constrain the resulting state. For example,
two deployments cannot claim the same DNS label in one space.

#### Authorisation dependencies

Evaluate every permission against the state immediately before the
write. An appointment in a proposal cannot authorise another mutation
of that proposal. Check read dependencies again at acceptance.

When a user, agent, root or service account signs a proposal that changes
[authorisation state](#authorisation-state), the signature binds the exact
preceding history hash of **each changed set**. These hashes enter the
[signing context](#signing-context) implicitly. Neither header carries
them or their sequence numbers.

For example, approving Alice and granting access in A and B binds
`C`, `S(A)` and `S(B)`. Editing a deployment under those permissions
binds none of them. An intervening change to a bound set requires
fresh approval. An unrelated change leaves the signature valid.

The leader and verifier derive the changed sets from the complete
effects of the write, including assigned IDs. Link redemption and
leader consequences have their own proof rules. Every accepted change
advances the affected histories. A rejected write advances none.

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
| `n` | User invitation | `Client.AcceptInvite` | Creation of the locked user, profile and initial key |
| `n + 1` | Leader | `System.ConsumeUserInvite` | Increment of the invitation's use count |

The user ID, matching profile ID and key’s user reference belong to write
`n`. The increment belongs to write `n + 1`. A missing or misplaced
mandatory consequence invalidates the block even when the invitation
proof verifies.

[Appendix B](#operation-registry) identifies companion writes. Each
must satisfy its trigger's conditions and ordering rules. Where the
protocol permits a choice, such as which instances to schedule, the
verifier checks the result against the laws without repeating the
leader's decision process.

### 7.8 Acknowledgement

The leader may acknowledge a write only after committing the block
that contains it. Readers must never observe a partial batch of changes.
A [refused write](#refusals) has no effect. If the caller receives no
response, the outcome is unknown. The caller follows the
[replay rules](#replay-protection) before retrying.

An acknowledgement confirms acceptance into the current leader's
history. It does not guarantee that the write will survive a later
[handover](#leadership-and-handover). Durability and replication
guarantees are outside the scope of this specification.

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

Each mutation belongs to the [partition of its entity type](#entity-catalogue).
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
is `H(R)`, which covers `info`. [Appendix D](#split-mutation)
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
| [`RootWriteProof`](#root-write-proofs) | Hash of the stored bytes of the encoded proof |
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

A **state root** commits to the retained state of one partition after
a block. The [history hash](#branch-heads) commits to the writes that
led there.

#### Retained state

A full replica must preserve the following information for each
partition.

| Retained information | Why it survives |
| --- | --- |
| Current and earlier versions, including deletion records | Resolve pins, answer historical reads and apply [retention rules](#pruning) |
| Identity, value and [write metadata](../datamodel/materialised/write_metadata.dm) of each retained version | Reconstruct the version and its acceptance context |
| Next ID and cumulative prune counts per entity type | Preserve allocation and removal history even when a type has no remaining records |

Each version belongs to its type's partition, including versions
produced by a mixed write. A replica retains every required version
whether or not a participant currently uses it.

The [minimum materialised state](../datamodel/materialised/min_materialised_state.dm)
is the information needed at a block to reproduce the retained state
and continue applying the protocol. A replica must be able to rebuild
its commitments from this information after discarding cached digests,
indexes and projections. The protocol imposes no storage layout.

#### Derived commitments

[Format 5](#state-root-calculation) groups retained versions by type.
A full verifier recomputes both roots. A redacted reader can check a
signed head without being able to reproduce the roots.

As shown in [Figure 2](#od-state-commitments), a full
verifier derives the cluster and space authorisation sets from retained
Core state and checks their commitments as part of the Core root.
For example, Core retains the complete node record. Its identity and
public keys also contribute to [cluster authorisation](#cluster-authorisation-state).

A reader can derive the cluster state root from the two partition
roots in the seal. An instance status update alone changes the
Reported and cluster roots while preserving the Core root.

A [scope](#entity-ownership) can guide delivery without a separate
commitment to its operational state. The need for such commitments
remains open.

#### Recovery checkpoints

A full replica restored at a block must behave like a replica that
replayed the accepted history through that block. Given the same
subsequent writes and block context, both must reach the same
validity decisions, allocate the same IDs and versions, return the
same retained records and compute the same roots. A subsequent
prune must remove the same versions.

A recovery checkpoint identifies the block, its time, epoch and seal.
It must supply the minimum materialised state of both partitions
or enough authenticated history to reconstruct it. For example, a
replica must recover the accepted request identities still covered
by [replay protection](#replay-protection). The event headers carry the
request nonces. Format 5's version metadata omits them, so the two
state roots alone cannot authenticate this part of recovery.

The replica checks the reconstructed state against independently
trusted evidence for that block. A matching root alone cannot
establish the validity of earlier writes. Auditing those writes
requires the log and its proofs.

This edition permits local recovery of a previously verified prefix.
[Independent verification of the operational log](#history-verification)
still starts from genesis. A [control checkpoint](#control-checkpoints) establishes
trust only in the control sequence.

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

[BootstrapCluster](#operation-System.BootstrapCluster) installs the
default space, the built-in grant templates, the user visibility grant
and the initial node placement policy. This policy permits ordinary
placements in every space. It grants no privileged host features.
Bootstrap allocates no hostname.
[Admitting an administrator](#admission) grants cluster access. Space
access requires an explicit appointment.

### 8.7 Pruning

This edition retains all versions and the full log indefinitely.
`System.Prune` and `System.SetManagedRetention` are reserved for finite
retention. Every control decision and its signatures remain available
for replay from genesis.

Under the [finite retention rules](../datamodel/materialised/retention.dm),
only an explicit `System.Prune` write removes versions from retained
state. Eligibility alone changes nothing. A verifier applies the
preceding policy at the prune block's time and preserves required
dependencies across both partitions. For example, a retained status
can keep its instance and the pinned deployment version alive.

The resulting roots cover the surviving versions and updated counts.
Pruning leaves the history hashes of earlier blocks intact. Physical
compaction and the lifetimes of archived objects are separate concerns.

## 9. Control sequence

The **control sequence** is a small, independently verifiable log nested
within the main event log, with its own entity model. It defines the
foundations of trust within the cluster, including who leads it, who may
hold secret material and who has the authority to change these
arrangements. Every participant receives the full control sequence
from its [trust anchor](#trust-anchor) and can verify it independently
without receiving the wider event log.

Control follows the main log's conventions for [entities and versions](#identity-versions-and-lifetime),
[mutations](#mutations) and [operations](#operations). It has its own
rules for who can authorise a decision and how they sign it.

### 9.1 Control entities

The **control state** describes the cluster's current trust
relationships. Each participant reconstructs it by replaying decisions
that create, update or delete the following entities.

| Responsibility | Entity | What it records |
| --- | --- | --- |
| Identity | [`ControlPrincipal`](#type-ControlPrincipal) | A signing key and, where needed, a TLS key fingerprint |
| Authority | [`RootSigning`](#type-RootSigning) | Root signers and the threshold they must meet |
| Authority | [`ControlGrant`](#type-ControlGrant) | Changes a principal may authorise |
| Leadership | [`LeaderAssignment`](#type-LeaderAssignment) | The leader and the block from which its epoch resumes |
| Leadership | [`StandbyAssignment`](#type-StandbyAssignment) | A principal serving as a standby |
| Distribution | [`DistributorAssignment`](#type-DistributorAssignment) | A trusted source of projections |
| Custody | [`CustodyEntitlement`](#type-CustodyEntitlement) | Scopes whose keys a principal may hold |
| Recovery | [`WrappingRecipient`](#type-WrappingRecipient) | A public key and scheme for offline recovery |
| Recovery | [`RecoveryPolicy`](#type-RecoveryPolicy) | The selected custody and guard recipients |
| Verification | [`VerificationPolicy`](#type-VerificationPolicy) | Write trust mode and worker minimum |
| Cluster identity | [`ClusterIdentity`](#type-ClusterIdentity) | The immutable founding nonce |

Genesis establishes a single leader assignment, root signing policy,
recovery policy, verification policy and cluster identity. Later
decisions cannot remove these singletons or change the founding nonce.

### 9.2 Principals and appointments

The control sequence has its own identity and authorisation model.
A **principal** is an identity represented by a public signing key.
A participant can verify a principal's authority from control alone,
without knowing whether a person, machine or service holds the private key.

Each principal has a stable ID and a signing key unique among live
principals. Appointments, entitlements and grants refer to the ID,
so they survive a change of signing key. A leader, standby or
distributor must also have a unique transport key. An administrator
who only signs decisions needs no transport key.

Control identities are independent of operational identities. An active
or draining `Node` corresponds to a `ControlPrincipal` when their signing
keys match. This link is derived. Creating or retiring the principal
alone leaves the node version unchanged. The records must agree on any
transport pin the principal declares. A change to a shared key updates
both records in one outer write.

A leader, standby or custodian can operate without a `Node`. Enrolment
grants no control role. A participant that also runs workloads uses
its node identity for worker actions and its principal identity for
control and custody.

An appointment gives a principal a responsibility. A grant lets the
principal authorise specific changes. For example, a standby can take
over as leader, but its appointment alone gives it no authority to
approve that promotion. A [recovery recipient](#recovery-recipients)
needs only a wrapping key and can remain offline.

A principal may hold several roles simultaneously, with each
appointment, grant or entitlement represented by a separate entity.
Amending a grant or entitlement preserves its ID. Revoking it deletes
the entity.

Reappointing a former standby creates a new
[`StandbyAssignment`](#type-StandbyAssignment) with a
[fresh ID](#identity-versions-and-lifetime) for the same principal.
A [key request](#key-material-transfers) naming the old appointment
remains invalid.

{{figure od-principal}}

### 9.3 Anatomy of a control write

The main event log records the entire control sequence as one Core
entity, [`ControlWrite`](#type-ControlWrite). Its single instance is
created at genesis and updated with each subsequent decision.

Each version is itself a write, structured like a
[`ProposedWrite`](#proposed-write) whose mutations target control
entities. After genesis, each decision carries signatures over the
[control head](#control-digest) linking it to its predecessor. Replaying
these versions in order produces the [control state](#type-ControlState).

Every decision uses [`Control.EntityWrites`](#type-ControlChanges).
It can combine any valid set of mutations its signers can authorise
together. In the main log, `System.ApplyControl` records the decision
and its operational effects in one write.

In the first write of block 21, a grantee with `ManageDistributors`
replaces a distributor. The decision registers a new principal, ends
the old appointment and appoints the new principal. The two ordinary
writes that follow in the same block leave control state unchanged.

{{figure od-control-write}}

### 9.4 Control sequence and leadership epoch

The global [write sequence](#time-and-ordering) counts every write.
Control tracks two versions, both starting at 1.

- The **control sequence number** (`control_seq`) is the version of
  `ControlWrite`. It advances once per decision, however many mutations
  that decision contains.
- The **leadership epoch** is the version of `LeaderAssignment`. It advances
  only when the leader or its signing key [changes](#leadership-and-handover).

| Global `write_seq` | Event | `control_seq` | Epoch |
| --- | --- | --- | --- |
| 1 | Found the cluster with A leading and B on standby | 1 | 1 |
| 2–40 | Ordinary writes | 1 | 1 |
| 41 | Grant a custodian access to space 7 | 2 | 1 |
| 42–68 | Ordinary writes | 2 | 1 |
| 69 | [Replace a distributor](#od-control-write) | 3 | 1 |
| 70–71 | Accept an entity write and a node report | 3 | 1 |
| 72 | [Promote B and appoint A as a standby](#od-handover) | 4 | 2 |

A reader needs just four decisions to derive the same
[control head](#control-digest) as a verifier of all 72 writes.

### 9.5 Trust anchor

The **cluster ID** is the [control head](#control-digest) at sequence 1.
A participant pins this ID or a later [checkpoint](#control-checkpoints)
independently of the history it receives.

Genesis has no control signatures. The verifier applies the founding
decision to empty state, checks the laws and rejects any mismatch
between the resulting head and the pinned cluster ID. A fresh,
immutable 32-byte random nonce in `ClusterIdentity` gives clusters
founded with the same keys distinct IDs.

#### Root bundle and phrase

The public [root bundle](#type-RootBundleFile) lists the root signers,
their threshold and the custody and guard wrapping recipients. The
installer verifies [each signer's signature](#control-sequence-commitments)
and creates the corresponding entities at genesis.

An operator can supply independent keys or [derive](#key-derivation-domains)
one signing key and two wrapping keys from a single 24-word phrase.
The bundle, phrase and private keys stay outside the log. The phrase
recovers only the original keys.

### 9.6 Control authorisation

The **preceding control state** determines who can authorise the
entire decision. The root threshold may authorise any valid successor.
A single grantee may authorise changes within its grant. A principal
may also sign a decision that only sets or replaces its own TLS pin,
using its existing signing key and the `Grantee` signature role.
All references must resolve in the resulting state.

Only the root can change grants, replace a principal's signing key,
remove a principal, change signing or verification policy, or manage
recovery recipients.

The verifier counts distinct `Root` signers using their preceding
keys and [signature schemes](#signature-schemes). It rejects unknown
signers, invalid signatures, unauthorised roles and duplicate signatures
for the same principal and role.

Changing root signers, keys or threshold requires both the preceding
and resulting thresholds. `IncomingRoot` signatures prove possession
of the resulting keys and count only towards the new threshold.
Retired root signing keys cannot return.

#### Delegated control permissions

A delegated decision carries one `Grantee` signature. Grantees cannot
pool or delegate their [permissions](#type-ControlGrant).

| Permission | Permitted effect |
| --- | --- |
| `Promote` | Swap the leader and an existing standby |
| `ManageStandbys` | Create and delete standby assignments |
| `ManageDistributors` | Create and delete distributor assignments |
| `ManageCustodyEntitlements` | Create, update and delete custody entitlements |

A promotion that also changes membership requires `ManageStandbys`
as well as `Promote`. A grantee may create a principal in the same
decision as a permitted appointment or entitlement for that principal.

For example, a customer can delegate promotions and standby appointments
to a hosting provider. The customer root can revoke the last grant
without the provider's consent. Revocation leaves appointments and
previously delivered keys intact. Moving to self-hosting can combine
promotion of a synchronised standby, removal of provider appointments
and grant revocation in one decision, with the
[required rotations](#rotation-after-a-leader-or-standby-leaves).

### 9.7 Applying a control write

1. **Prepare.** Starting from the verified head, the proposer assigns
   [final IDs](#id-allocation) and versions. Each entity may change
   at most once per decision.
2. **Sign.** Each signer independently applies the changes, checks the
   resulting state and signs the same [control head](#control-digest).
3. **Submit.** Anyone can relay an ordinary decision through
   [`Client.SubmitControl`](#operation-Client.SubmitControl).
   [Promotion](#leadership-and-handover) and
   [leader replacement](#leader-replacement) use their own
   procedures. The leader verifies the decision
   against its accepted state. A new control head requires a fresh
   decision. Ordinary writes can proceed unless they invalidate a precondition.
4. **Commit.** The resulting leader opens the block with
   `System.ApplyControl`. Its first mutation stores the signed
   `ControlWrite` unchanged. The same write commits all [required effects](#operational-effects-of-control)
   atomically. The outer [event hash](#branch-heads) covers the decision
   and signatures. The event carries no nonce or proposal signature.

No further control write may appear in that block. The resulting policy
governs any subsequent writes and the seal. A verifier accepts the new
state only after all checks pass.

### 9.8 Independent verification

A reader needs a [trust anchor](#trust-anchor) and consecutive versions
of `ControlWrite`. This establishes continuity and authority. A peer
could still withhold later decisions or present a competing history.

#### Control digest

The **control head** commits to the previous head, sequence number,
ordered changes and resulting state. For each successor the reader
requires `Control.EntityWrites`, applies the mutations, checks the laws
and references, [recomputes the head](#control-sequence-commitments)
and verifies [authorisation](#control-authorisation).

The reader rejects any sequence that omits or changes a control
decision it has accepted, even after a restart or change of leader.
It also rejects gaps and prohibited reuse of retired signing keys or TLS
fingerprints. Verifying block seals, handover boundaries and
operational effects also requires
[operational history](#history-verification).

#### Control checkpoints

A participant can pin the sequence number and [digest](#control-sequence-commitments)
of a [checkpoint](#type-ControlCheckpoint). It verifies the digest
before trusting any field, including the cluster ID.

| Checkpoint contents | Purpose |
| --- | --- |
| Cluster ID, `control_seq` and head | Identify the starting decision |
| Block reference | Locate that decision in the main log |
| Live entities and versions | Resolve authority and check updates |
| Allocation counters | Retain the last allocated ID per type, even after its last entity is deleted |
| [Key history](#type-ControlHistory) | Enforce retirement rules after deletion |

The checkpoint must match both the pinned sequence number and digest.
[Replay](#control-sequence-delivery) starts at `control_seq + 1`, even
when the suffix is empty, and produces the same heads as replay from genesis. The pin establishes
trust in the control prefix but supplies no proof of earlier operational writes.

### 9.9 Leadership and handover

The leader and standbys must be distinct principals. Changing the
leader or its signing key requires an update to `LeaderAssignment`.
The incoming leader records that update as the **only write in the
first block of the new epoch**. The write includes all required
operational effects.

The assignment's `resume_from` must match the immediately preceding
block's number, final global write position and both branch head
hashes. At genesis the assignment is created without `resume_from`
and other writes may follow in block 1.

In the [example](#control-sequence-and-leadership-epoch), A seals
block 21 before the grantee signs B's promotion. B records the
promotion in block 22. Ordinary writes can resume at write 73 in
block 23.

{{figure od-handover}}

The verifier checks `resume_from`, the preceding seal and the decision
signatures under the outgoing policy. The incoming policy governs the
new block and its seal. Block and write numbers continue from `resume_from`.

If `resume_from` precedes a member's local head, the member may
[rebuild](#resumption-and-live-updates) from that block after verifying
the handover. This may supersede [acknowledged](#acknowledgement)
operational writes. The member must reject any handover that would
discard an accepted control decision.

A standby needs the accepted history and [control material](#control-material)
to take over. A promotion can include other authorised changes in the
same decision. How operators choose the handover block and prevent
competing writers is outside the scope of this specification.

#### Superseded history

A participant whose view includes superseded writes must rebuild the
affected state from accepted history or a fresh projection, according
to its [verification obligations](#participant-verification-levels).
It must discard derived state it cannot associate with that history.
Matching IDs and versions alone cannot establish that an assignment
or a cached input is the same.

The usual rules for requests, sessions and credentials apply against
the accepted history. A discarded grant or revocation has no effect
there. Rebuilding state cannot retract a disclosed secret or undo
external actions already taken by a workload.

#### Leader replacement

Replacing the leader's signing key under the same principal requires
the root threshold to approve a fresh key and update both the principal
and `LeaderAssignment`. Retired member keys cannot return. The incoming
leader signs the replacement block in both trust modes. Membership
stays unchanged by key replacement alone.

Replacing the leader's signing key invalidates its inventory. If the
leader also has a node, a full [key replacement](#node-keys) changes that
node's TLS fingerprint and WireGuard public key. Under
TDH2a the write may replace all live pairs with the incoming machine's
pairs. Their [proofs](#custodian-pairs) cover the preceding control head.

When [restoring a lost leader](#restoring-a-lost-leader), the replacement
keeps the same principal and cannot include member departures or losses
of entitlement. It retires every TDH2a pair and reserves a guard version
and a leader scope epoch. It then reserves epochs for live spaces in ID
order, followed by ingress. Under Standard only spaces and ingress
covered by the leader's entitlement are affected. An existing pending
reservation suffices in each case.

A decision that updates both `LeaderAssignment` and the principal it
names must include [`changes.effects`](#control-sequence-commitments).
All others omit it. A control reader verifies the signatures covering
this commitment. A full verifier also checks it against the operational
mutations it reconstructs.

### 9.10 Custody entitlements

Control determines **who may hold a key**. Core records **which keys
exist**. A custodian can check eligibility from control and the key's
authenticated scope alone. [Releasing a secret](#secret-releases) to
a workload also requires operational evidence.

| Material | Eligible holders |
| --- | --- |
| `Space(id)` | Principals entitled to that space or all spaces |
| `Ingress` | Principals entitled to the cluster-wide scope for automatically issued ACME keys |
| `Leader`, guard versions and leader shares of live TDH2a pairs | Leader and standbys by role |

An [entitlement](#type-CustodyEntitlement) selects one or more
non-overlapping scopes. `ExactScope` selects a space or ingress.
`AllSpaces` covers current and future spaces, excluding ingress.
Neither grants the leader scope. Creating a space reserves its first
key epoch in Core without a control decision. Its scope survives rotation.

Changes take effect on acceptance and cover **every retained epoch**.
Loss of coverage can require [rotation or pair retirement](#key-epochs-and-rotation)
in the same write. A report can prompt a [transfer](#key-material-transfers)
but cannot authorise it or prove erasure.

### 9.11 Recovery recipients

`RecoveryPolicy` selects two [wrapping recipients](#type-WrappingRecipient).
A holder can create a [recovery copy](#recovery-copies) using the
recipient's public key while the recipient is offline.
Recipients need no signing identity and gain no control permissions.

| Purpose | Scheme | Coverage |
| --- | --- | --- |
| Custody | HPKE with X25519 | Every retained custodial key, including the leader scope |
| Guard | ML-KEM-768 with X25519 | Every retained guard version |

Each copy identifies the material, recipient ID and recipient version.
Replacing a wrapping key advances that version. Selecting another
recipient changes the policy. A decision may delete a recipient only
if the resulting policy no longer names it.

Root signing, recovery and operational keys can rotate independently
or together with the required authority. Changing the recovery destination
takes effect immediately without rotating operational keys or rewriting
copies. The reconciler tracks missing copies while holders rewrap
existing material. Complete coverage alone cannot prove that
[recovery](#assisted-recovery) will succeed.

### 9.12 Verification policy

[`VerificationPolicy`](#type-VerificationPolicy) sets the evidence the
cluster must produce and the minimum each participant must verify.

#### Trust modes

Both modes require control authorisation and the same signatures on
new proposals and releases. `TrustedLeader` relies on the leader's
admission checks for ordinary writes. In `VerifiedWrites` a full verifier
also checks [required author proofs](#evidence-by-trust-mode) against
the preceding state, including reported-only writes.

#### Participant verification levels

Every participant verifies the control sequence. The worker minimum is
`Projection` or `Entities`. A worker may require `Entities` locally even
when the cluster permits `Projection`. A remote worker with a custody
entitlement must use `Entities` unless it already verifies full blocks.
The leader's local worker may use its own engine.

A worker accepting a supplied projection trusts its supplier for the
correctness and completeness of that view. The root sets
`leader_projections` to permit or prohibit the leader from supplying
projections. This applies even if the leader holds a distributor
appointment. Every other [appointed distributor](#delegated-projections)
is trusted cluster-wide. A worker that requires `Entities` or `Full`
always derives its own view.

Every participant replaying operational history starts from the pinned
cluster ID and verifies the history from genesis, including the proofs
required by each block's [trust mode](#trust-modes) on the evidence
it receives. A control checkpoint alone qualifies only for `Projection`.
See [history modes](#history-modes) for what each participant receives.

#### Changes of trust mode

Only the preceding root threshold can change the mode. The new mode
applies from the accepting block. Earlier blocks retain their original
policies.

Each upgrade to `VerifiedWrites` trusts the permanent credentials and
member keys at the parent block. It supplies no evidence of earlier
admissions or writes. At block time `System.ApplyControl` revokes every
unrevoked `UserSigningKey` and `AgentSigningKey` and deletes every
`InstanceSession`. The verifier checks the complete set. Read sessions
and permanent credentials survive. Temporary authority requires fresh
delegation.

### 9.13 Participant transport keys

A participant proves possession of the TLS key whose pin is the SHA-256
digest of its DER `SubjectPublicKeyInfo`. Certificates can be issued
locally. Both ends authenticate the transport. The leader checks the
connecting key against active membership or an eligible control
principal. A participant with both identities uses the same key for both.

When connecting to the leader, a member accepts a candidate key from
the leader or standbys in its verified control state. It then
[catches up](#control-sequence-delivery)
and checks that the authenticated key belongs to the resulting leader
before accepting requests or subscribing. A standby can therefore
serve a member after promotion even if the member missed that decision.

On a [distributor connection](#delegated-projections) the worker pins
the appointed principal's transport key. The distributor checks the
worker's pin against verified active or draining membership.

A key change takes effect on commit. Connections using the old key
close and cannot resume. A retired principal pin cannot return in the
cluster. Reissuing a certificate for the same key needs no decision.
A TLS change alone preserves the leadership epoch, signing key,
WireGuard key, public web certificate and workload CA.

## 10. Authorisation state

The authorisation state records who may act and which permissions
they hold. The cluster has one shared set of identities and cluster
grants. Each space has its own grants. A worker checking permission
to update a deployment in production needs no grants from staging.

Ordinary writes maintain these records. They use the same entity
versions, operations, proofs and global write order as other Core
entities. Only the [control sequence](#control-sequence) has a nested
write model.

### 10.1 Cluster authorisation state

[`ClusterAuthorisation`](#type-ClusterAuthorisation), written `C`,
contains approved user identities, credential bindings and revocations,
the public origin, active and draining member identities, cluster service
accounts, cluster grants, cluster templates and shared space templates.
Pending admissions and `UserProfile` are outside this state. A rename
leaves the head of `C` unchanged. A verifier checking admission
also needs the [admission evidence](#signing-context).

The [cluster scope](#state-and-projections) also contains operational
state, including domain allocations, node placement policies and shared
sources. For example, the grant allowing Alice to allocate domains
belongs to `C`. The allocation she creates belongs to operational state.

### 10.2 Space authorisation state

[`SpaceAuthorisation`](#type-SpaceAuthorisation), written `S(A)` for
space A, contains A's service accounts, grants and local templates.
For a permission in A, use the authenticated identity and any shared
definitions in `C`, the rules in `S(A)` and the relevant target facts.
Learning the grants of B can never change this answer.

A cross-space action can require separate checks. For example, moving
a resource requires authority in both the old and the new space.
A worker that checks only one side cannot attest to the entire move.

### 10.3 Authorisation history

Apply each accepted write once at its global position. Derive the
changes to every affected scope from the same result. A reader that
follows several scopes must apply their changes atomically.

Each set has a sequence number, a history hash and a state digest.
Advance its sequence once per write that changes its derived contents,
even for successive changes in one block. Renaming a user or reporting
a node's capacity leaves these three values unchanged. Two branches
can reach the same state at the same sequence through different changes.

| Write | Decision | Authorisation state changed |
| --- | --- | --- |
| 41 | Approve Alice and her initial key | `C` |
| 42 | Give Alice deployment access in production and staging | `S(production)`, `S(staging)` |
| 43 | Update the production API | None |
| 44 | Withdraw the staging grant | `S(staging)` |
| 45 | Revoke Alice's credential | `C` |

Write 45 can end the credential's use in every space without changing
a single space grant. A historical verifier checks write 43 against
the authority in force before that write.

### 10.4 Commitments and continuity

Each [commitment](#derived-commitments) identifies its scope
and covers the complete authorisation state there, even when the set
of grants is empty. Revoking a shared credential changes `C` alone.
Withdrawing a grant in A changes `S(A)` alone. Both writes also
change retained Core state.

A commitment at the end of a block cannot by itself establish which
rules applied before an earlier write in that block. A reader needs
the preceding state and evidence of every relevant change through the
write's position.

Check a complete snapshot or the result of applying a delta against
an [authenticated block reference](#authorisation-commitments).
After handover, discard superseded histories along with the operational
branch. Control retains its separate continuity rule. A valid snapshot
cannot establish that the supplier has disclosed the latest block.

### 10.5 Independent authorisation checks

A verifier checks the [author's proof](#write-proofs), including
delegation, expiry and revocation, and evaluates the required
[permissions](#access-evaluation) at the write's position. A service
account also requires its assignment and instance session evidence.
A signature naming a past head cannot by itself prove that the write
preceded a later revocation.

Checking supplied records alone cannot establish that the supplier
included every withdrawal. A worker authenticating a placement still
depends on the scheduler for compliance with placement policy unless
it verifies the applicable scheduling laws. Global hostname uniqueness
and the absence of incoming references are other examples requiring
broader state. [§](#history-verification) defines the available checks.
The [subscription modes](#history-modes) are unchanged.

### 10.6 Changes of authority

A credential change, grant withdrawal or administrative appointment
takes effect at its accepted position. Re-evaluate affected views
even when no workload changes. Retain the earlier authority evidence
for historical verification.

On [handover](#superseded-history) rebuild authorisation state from
the retained prefix before applying replacement writes. The ordinary
history rule applies to grants and revocations. Only control decisions
have the separate continuity guarantee of the control sequence.

## 11. Signing authority

### 11.1 Authors and signing keys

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
| Control principal | `ControlPrincipal.keys.signing_key` | The current appointment or entitlement for the operation |
| Node | `Node.signing_key` | Recorded member and its active or draining membership |
| Service account | Public key in `InstanceSession` | Instance, node and service account bound by the session |
| User invite, node invite or recovery link | `UserInviteKey`, `NodeInviteKey` or `UserRecoveryKey` | Registered copy key for that specific link |
| Agent invitation | `AgentSessionInviteKey` | Live request for one agent key under an open invitation |

Signing authority establishes which key may represent the author.
[Access rules](#access) separately determine which actions the author
may take, including any limits on an agent's delegation.

Leader-generated writes use author kind `ControlPrincipal` and the
ID of the leader in force, including the incoming leader on handover.
Genesis retains its [founding rules](#trust-anchor). An appointment
does not authorise a participant to submit arbitrary system writes.

#### Node keys

A node generates independent signing, transport and network keys.
Their private parts stay on the machine. A separate local key protects
stored material and has no role in the protocol.

| Key | Use | Recorded in the `Node` |
| --- | --- | --- |
| Signing key, Ed25519 | Signs the node's writes, requests for key material and, for a leader, block seals | `signing_key`, with its scheme |
| TLS key, ECDSA P-256 | Authenticates the node in cluster mutual TLS | `reported.tls_key_fingerprint`, the SHA-256 digest of the public key encoded as DER `SubjectPublicKeyInfo` |
| WireGuard key, X25519 | Carries the cluster network | `reported.wg_public_key` |

A [`NodeSigningKey`](../datamodel/entities/core/node.dm) states a
scheme and a public key. Ed25519 is the only scheme.

An operator identifies a node by the fingerprint of its signing key.
The fingerprint is the first 16 bytes of the following digest, shown as
eight groups of four hexadecimal digits joined by `-`.

```text
H("OpenDeploy/node-key-fingerprint/v1", enc(signing_key))
```

### 11.2 Delegation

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
  through the [admission digest](#signing-context). An active user may
  endorse another permanent credential of their own.
- **Temporary user keys.** A permanent credential signs the temporary
  public key, user and lifetime. A [login](#user-login) alone
  confers no signing authority.
- **Agents.** A temporary user key approves the agent's public key.
  The agent proves possession on collection. Its later signatures
  represent the approving user within the recorded delegation.
- **Control principals.** Participants verify signing keys and role
  assignments from the [control sequence](#control-sequence).
- **Nodes.** A worker enrolment
  request supplies a node signing key and proves it with the
  [enrolment signature](#node-enrolment). Approval activates the
  pending member.
- **Workloads.** The workload generates a key pair. Its node signs the
  creation of an [`InstanceSession`](../datamodel/entities/core/instance_session.dm)
  binding the public key to the instance and the account in its pinned
  deployment version. The account type and ID together identify the author.
  The two types allocate IDs independently. The workload signs subsequent writes. The service account holds no
  separate long-lived signing key.
- **Invitation and recovery links.** The issuer's temporary user key signs [registration](#link-key-registration)
  of a copy key. The holder signs redemption with that copy key.

### 11.3 Expiry and revocation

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

Revoking a session ends read access through that session. Revoking a
signing key ends the authority derived from that key. Each takes effect
at its write position. For example, a user who has lost a device may
need to revoke both its session and its [temporary signing key](#operation-Client.RevokeUserSigningKey).

Each independent revocation proposes one `Update` with a fresh nonce.
Only `status` may change in the complete next version, including its
redacted fields. The [operation registry](#operation-registry) gives
the permitted callers and transitions.

The leader checks the authenticated connection for session revocations
in both trust modes. These writes affect only Reported and require no
signing key. For signed revocations the verifier checks the full proposal
against the preceding authority. A redacted verifier checks that the
commitment to withheld fields is unchanged.

[Revoking a permanent key](#operation-Client.RevokeUserKey) must leave
at least one active permanent key. [Recovery](#signed-recovery) replaces
the credential set atomically.

#### Revocation on origin change

Changing or clearing the [public origin](#public-origin) requires cluster
configuration permission. If live passkeys exist, `System.RevokePasskeys`
must occupy the next global write position in the same block. That
write revokes every live WebAuthn credential at block time in ascending
key ID order. The verifier checks the complete set. Restoring the
previous origin does not restore revoked keys.

### 11.4 Signing requirements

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
| Worker reports, worker ACME operations and instance session creation | Member node proof |
| `Cluster.AcquireCustody` | Contributing principal's signature on the [contribution proposal](#signing-inputs), followed by the matching `System.AcquireCustody` without a second proof |
| `Cluster.ReportInventory`, `Cluster.RewrapCustody` | Holder’s principal signature |
| `Cluster.AcmeAttemptFailure` | Leader principal signature |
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

### 11.5 Permanent key requirements

In both modes the following actions in a user proposal require a live
permanent `UserKey` of the acting user.

- Registering or revoking a permanent credential of that user, including a passkey.
- Authorising a `UserSigningKey` through `EnableWrites`.
- Activating a pending or recovering user through `UserApproval`.
- Creating a `SpaceServiceAccount` or `ClusterServiceAccount`.
- Creating, updating or deleting a `ClusterGrant`, `SpaceGrant`,
  `ClusterGrantTemplate` or `SpaceGrantTemplate`, including an
  administrative appointment or a change during a deployment move.
- Approving a worker's transition from `EnrollmentRequested` to `MemberActive`.
- Changing or clearing the [public origin](#public-origin).

One qualifying mutation requires that key to sign the common header
and **all proposed mutations**, including any grants in an
approval. Rejecting a pending user or worker and approving an agent
key remain ordinary user actions. Root writes and control
decisions follow their [own requirements](#signing-requirements).

### 11.6 Invitations and enrolment

#### Link key registration

An invitation or recovery record defines a shared policy. Each new URL
has an independent Ed25519 key pair. Before sharing the URL, the issuer
must register its public key with [`Client.RegisterLinkKey`](#operation-Client.RegisterLinkKey). The issuer's live `UserSigningKey` signs exactly one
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
target `User`, its version, live permanent keys and an optional name
for display. The user ID identifies the recovery target. The recipient
must check the cluster ID, operation, copy ID and public key against
the link. The check consumes no use and may be repeated while the link
is valid. The signed check must remain private. Redemption requires a
fresh proposal signed by this copy key.

#### Node enrolment

In both trust modes, a node invitation authorises a request for
membership. The registered `NodeInviteKey` binds the copy public key,
parent invitation and issuer. The installer receives a trusted
[cluster ID or checkpoint](#trust-anchor) independently. The worker
checks the cluster ID in the link and the response to `CheckSignedLink`
against the trusted cluster identity and checks the invitation ID
before signing. The public web endpoint has separate trust settings.

The worker generates its [node keys](#node-keys) locally. The proposed `Node` states the signing key with
its scheme, the fingerprint of the TLS key, the WireGuard public key and
an [enrolment signature](#signing-inputs) by the signing key over the
cluster, the invitation and all three keys. The copy key signs the
complete `EnrollmentRequest` proposal. The leader must verify both
signatures and the certificate request, whose key must have the stated
TLS key fingerprint. The copy key proof and the enrolment signature
both enter the log, and a verifier checks them at replay.
The enrolment evidence describes the original keys. A later change
to a bound [principal's signing key](#principals-and-appointments)
updates the node in the same write. [Leader replacement](#leader-replacement)
can replace all three keys.

The leader records one use of the invitation in the immediately
following `ConsumeNodeInvite` write. A separate approval admits the
pending node. The worker displays the
[fingerprint of its signing key](#node-keys), which the approver can
compare with the pending node.

[Collection](#operation-Client.EnrollmentStatus) returns the member
identity, current routes and control evidence. The member verifies the
sequence from its trust anchor and persists it before connecting.
The signed certificate request proves possession of the local TLS key.
Collecting the result again consumes no invitation and creates no write.
A standby must reach the verified head in its replica before
synchronising key material.

### 11.7 Accounts and recovery

[`User`](../datamodel/entities/core/user.dm) holds the account status,
invitation reference and immutable WebAuthn handle.
[`UserProfile`](../datamodel/entities/core/user_profile.dm) holds the
name and email. Every account starts with a `User` create immediately
followed by a `UserProfile` create in the same write. They share a user
ID and advance independently from version 1.

An active user acting in person may rename their account through
`EntityWrites`. They supply the next `UserProfile` with a nonempty,
trimmed name and the original email. Each name and email, when present,
must be unique among users who have not been rejected. Rejection
releases both claims and preserves both records.

#### Admission

The signers of the root sign `AdmitAdmin(64)` with a
[root write proof](#root-write-proofs) to create an active
user, its profile, a `ClusterGrant` binding `cluster_admin` and a permanent key. The leader
assigns the IDs and resolves the references in the signed proposal.
The new administrator must sign in separately.

Other users join through a [signed invitation](#link-key-registration).
The copy key signs `AcceptInvite` to create a user in `UnapprovedLocked`,
their profile and a permanent key. The recipient chooses a passkey or native key.
A user with approval rights signs `UserApproval` with a permanent
key, binding the complete next user, the [admission digest](#signing-context)
and any permitted new grants. Only then can the recipient sign in.

#### Signed recovery

Both recovery paths replace the permanent keys and invalidate the
authority delegated through them. The user keeps their grants and
WebAuthn handle and must sign in separately.

- A [recovery link holder](#operation-Client.RedeemRecovery) signs
  with the registered copy key. The account is locked until a fresh
  approval binds the new credential.
- The [root threshold](#root-write-proofs) can [recover an administrator](#operation-Client.RecoverRootAdmin)
  directly. One root signer can [read the accounts and keys](#operation-Client.RootAdmins)
  needed to prepare the proposal. Recovery requires no further approval.

The leader immediately follows recovery with [`System.EndSessions`](#operation-System.EndSessions)
in the same block if sessions or invitations remain open. A verifier
of Core can check replacement of signing authority and closure of
agent invitations. Checking all session revocations requires Reported
history.

## 12. Write proofs

An ordinary write proof binds an author to a proposal. The leader
records the accepted mutations and proof. The verifier reconstructs
the signature input from the event and the preceding state.
[Root writes](#root-write-proofs) carry proof that the required
number of root signers approved the proposal.
[Appendix B](#operation-registry) lists operations that use separate
evidence or produce leader-authored writes.

{{figure od-write-proof}}

### 12.1 Proposal digest

The client computes the **proposal digest** `D` before submitting the
write. The leader and verifier compute it independently. The digest
uses `write_header` encoded as [`EventHeader`](../datamodel/block/block.dm) with
the author kind and ID, optional workload session, author time, full operation
ID and [request nonce](#replay-protection).

```text
D = H("OpenDeploy/authored-write/v3", cluster_id,
      BE64(key_id), H(enc(write_header)), A, BE32(n), M...)
```

The operation and preceding state determine the [signing context](#signing-context)
`A`. The digest includes the [mutation hash](#branch-heads) `M` of
**every proposed mutation**, in proposal order. The count `n` must be
positive. There is no partition tag or filter. For example, when an
administrator approves a user and assigns two grants in one proposal, the signature
covers the `User` update followed by both `SpaceGrant` creates in order.
The digest excludes any separate write the leader makes as a consequence.

For an accepted event, the verifier [reconstructs the signed mutations](#from-proposal-to-accepted-write)
before computing `n` and `M...`. The history hash uses the accepted
sequence.

The signature scheme and proof representation do not enter `D`.
[Appendix D](#signing-input) computes `D` for the `PlainValue` update
shown in [Figure 1](#od-block-detail).

### 12.2 Signing context

The signing context `A` binds the proposal to facts the signer relied
on. The leader and verifier derive it independently at the write's
position, including earlier writes in the same block. It has two
possible inputs.

- **Predecessor digest** `P` is the [digest](#authorisation-commitments)
  of the exact preceding histories required by the
  [authorisation dependency rule](#authorisation-dependencies). It is
  absent when the rule binds no set.
- **Admission digest** `K` applies to every `UserApproval`, including a
  rejection. The first mutation identifies the user. Take all of that
  user's active `UserKey` records in ascending key ID order. At least
  one must exist.

```text
K = H("OpenDeploy/admit-user/v1", H(enc(UserKey[0])), ...)

Inputs        Context digest X
Neither       absent
P only        P
K only        K
Both          H("OpenDeploy/signing-context/v1", P, K)

A = 00 00         when X is absent
A = 00 01 || X    otherwise
```

For example, approving a new user binds both the previous history
of `C` and the credentials being approved. Rejecting a pending user
without changing any set binds only the credentials. `AcceptInvite`
and `RedeemRecovery` use `00 00`. The link holder signs the proposed
credential changes directly. In both `RedeemRecovery` and `UserApproval`
only the status may change in the proposed `User` update. A redacted
verifier checks that the WebAuthn handle commitment is unchanged.
Neither operation writes `UserProfile`.

A submitter may send `X` as `ProposedWrite.signing_context_hint@4`.
If supplied, the hint must match the derived digest. The leader may
report a mismatch as stale. Even when the hint matches, the leader
must check the proof using its own derivation. An omitted
hint leaves the proof rules unchanged. With no hint, a stale signature
may be indistinguishable from any other invalid signature.

### 12.3 Signature schemes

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

### 12.4 WebAuthn assertions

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

### 12.5 Stored write proofs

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

### 12.6 Canonical write proof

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

### 12.7 Root write proofs

A **root write** requires signatures from enough distinct root signers
to meet the current [`RootSigning` threshold](#control-authorisation).
Only `AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery` and
`RetireRecoveryCopies` use this proof.

[Control decisions](#applying-a-control-write) carry their signatures
inside `ControlWrite`, even when the root signers approve them.

The header of a root write has author kind `Root`, no session and
a [request nonce](#replay-protection).
The author ID must equal the current `control_seq` at acceptance. After
any intervening control decision, the signers sign a new proposal.

The event's `signature` field holds an encoded
[`RootWriteProof`](../datamodel/entities/core/root_bundle.dm). Each
signer signs the **root write digest**.

```text
root_write_digest = H("OpenDeploy/root-write/v2", cluster_id,
                      control_head,
                      H(enc(write_header)), A, BE32(n), M...)
```

The signers share one digest without a key ID. The [signing context](#signing-context)
binds the preceding history of `C` for `AdmitAdmin` and `RecoverRootAdmin`.
It is `00 00` for recovery copy operations. An offline signing file
carries the context digest when present so each signer can reproduce
the same input. The verifier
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

## 13. History verification

### 13.1 Inputs and trust assumptions

A full verifier needs the independently obtained [cluster ID](#trust-anchor),
the ordered log from block 1 and the rules of the [applicable edition](#historical-interpretation).
A redacted verifier starts from the same ID and receives
[core frames](#redacted-core-frames) in block order. The sender cannot establish the cluster's identity by
supplying both the history and the expected ID.

A [recovery checkpoint](#recovery-checkpoints) can resume work already
verified locally. For independent verification of the entire history,
both verifiers begin with empty state, no accepted control head and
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
| [Control sequence and transport pins at enrolment](#participant-transport-keys) | Required | Required |
| [Access rules](#access) and [state transition laws](#laws) | Required | Required |
| Independently authored proposals affecting Core | Leader checks the [author proof](#signing-requirements) at admission | Leader and verifier check the proof |
| [Privileged user actions](#permanent-key-requirements) | Permanent `UserKey` signs the proposal | Same |
| Worker reports, including reported-only status changes | Leader checks the member node's proof at admission | Leader and full verifier check the proof |
| [Block seal](#block-seal) | Both heads required. Leader signature required on replacement | Both heads and leader signature required |
| Read session issuance | Leader records the result of authentication | Leader also signs the block seal covering the session |
| [Secret releases](#secret-releases) | End requester signs each request | Same, with independently verified signing authority |
| [Root writes](#root-write-proofs) | Leader and verifier check the root write proof | Same |
| [Custody contributions and material transfers](#signing-inputs) | Proofs required | Proofs required |

### 13.2 Full verification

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
   with the [signing context](#signing-context) derived
   from the preceding state.
5. **Access and state changes.** The verifier checks the applicable
   [access laws](#access) against the preceding state, including for
   unsigned writes. It applies mutations atomically, checks the [laws](#laws)
   at each required level and makes the result available to subsequent
   writes. It checks consequences and their required positions.
6. **Block obligations.** The verifier checks the keys and membership
   of any linked nodes, required revocations and session deletions.
   Every required companion event must be present.
7. **Commitments.** The verifier recomputes the [event hashes and both
   history hashes](#branch-heads) from the accepted mutations, proof
   commitments and global positions. It recomputes the [state roots](#state-roots).
   Both branch heads and the last write position must match the seal.
8. **Block seal.** The active mode determines whether a signature is
   required. The verifier must check any supplied [block signature](#block-seal)
   with the leader key of this epoch before advancing the verified head.

### 13.3 Redacted verification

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
After genesis the verifier needs the immediately preceding block’s seal
to check that the control event’s `write_seq` follows its final position
by one. At a [handover](#leadership-and-handover) the verifier also checks
`resume_from` against that seal and requires the control event to be the
last write in the new block.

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

### 13.4 Guarantees and limitations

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

## 14. Secret custody

### 14.1 Custody scopes and holders

A secret's **scope** determines which key protects it and which
principals may hold the material needed to open it. Control defines
the appointments and entitlements. The operational log records the
keys, their epochs and the holdings reported by nodes.

| Scope | Secrets | Eligible holders |
| --- | --- | --- |
| A space | Every secret of that space | Principals whose [entitlement](#custody-entitlements) covers the space |
| Ingress scope | An issued certificate and key with purpose `IngressCertificate` and the corresponding hostname | Principals whose entitlement includes ingress |
| Leader scope | Every other system secret, including the workload CA and the credentials in the settings | The leader and the standbys |

A system secret has no space and has an immutable purpose.
An `Administrator` secret may supply a credential to `SystemConfig`.
A `SourceCredential` may serve a cluster source. These secrets have
names in the system root. The workload CA certificate and key occupy
two internal slots, `WorkloadCaCertificate` and `WorkloadCaKey`.
They and the per-hostname ingress certificates have no filename.
Renaming a file never changes its purpose or scope.

No custody entitlement covers the leader
scope. The leader opens a secret of the leader scope itself for its own
use. No workload receives one as a runtime input.

#### Control material

The leader and each standby retain the **control material** needed
after a change of leader. This includes every established guard key
version, the keys of the leader scope and, for TDH2a, the leader's
share of each live key pair. A standby obtains it through
[key material transfers](#key-material-transfers). After a
[restore](#restoring-a-lost-leader), earlier keys may be unavailable
until recovered.

### 14.2 Custody suites

The cluster selects one custody suite at genesis.

| Suite | Material needed to unwrap a data encryption key |
| --- | --- |
| Standard | One holder's complete scope private key |
| TDH2a | Contributions from both shares of a live [custodian pair](#custodian-pairs), one held by the custodian and one by the leader |

For the leader scope the leader and standbys hold both sides of a
TDH2a pair. Both suites use a separate [secret guard](#secret-guard)
to protect wraps in stored history.

### 14.3 Sealed secrets

Every secret is custodial. For each new value the writer generates a
fresh data encryption key (DEK), encrypts the value and wraps the DEK
under the scope's public key. The stored [`Secret`](../datamodel/entities/core/secret.dm)
contains only the sealed form of the value.

`W` denotes the canonical encoding of the resulting
[`DataKeyWrap`](../datamodel/protocols/client/secrets.dm),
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

The [guard seal construction](#guard-seal) defines the commitment and
the authenticated inputs.

A version without a commitment is pending. The highest established
version is current. A version is established once and its record is
never deleted. Genesis creates version 1 as `GuardKey(1)`, established,
with its [recovery copy](#recovery-copies).
[Guard key rotation](#guard-key-rotation) adds later versions.

#### Moves and renames

For a [cross-space move](#spaces), the writer supplies fresh encrypted
parts for the destination. The secret guard binds the new seal to the clone's
assigned ID. A [placement update](#file-placement) within a space
leaves the secret untouched, even during key rotation.

#### Author and leader commitments

For a signed custodial value write, the author commits to the three
[custody digests](#custody-digests) before the guard seal exists.
The accepted mutation also commits to `H(R)`, which covers the whole
redacted partition including the guard seal. A verifier reconstructing
the signed proposal omits this first digest and retains the other three.
A redacted reader can therefore check the author's commitment without
access to either ciphertext.

### 14.4 Key epochs and rotation

Genesis reserves the first epochs of the ingress scope and the leader
scope. The leader establishes the key of the leader scope in block 1
and seals the workload CA certificate and its private key to it. Creating a space
reserves its first epoch in the same block.

Only the highest epoch of a scope accepts new encrypted values, after
establishment. A new epoch leaves existing secret versions and their
wraps intact. Retained versions, including pins, require their original
keys. When a principal loses [custody coverage](#custody-entitlements),
the same control write reserves a new Standard epoch for each affected
live scope unless its latest epoch is already pending. Under TDH2a the
affected pairs retire. Other live pairs can still serve the key.

For example, suppose entitlement 17 loses space 7 but keeps space 8.
Only space 7 is affected. Restoring coverage to entitlement 17 requires
fresh requests and, under TDH2a, fresh [pairs](#custodian-pairs).
The entitlement ID alone cannot revive an earlier request or pair.

#### On-demand custodial rotation

[A rotation](#operation-Client.RotateCustodialKeys) reserves the next
epoch of one scope. It requires `custody.rotate` in the space or
`cluster_custody.rotate` for the ingress or leader scope. The permission grants no
access to secret values or keys. A pending epoch blocks both further
rotation and new encryption in that scope until [establishment](#key-establishment-and-transfer).

The writer and a full verifier check the epoch at the write's position,
including earlier changes in the same block. A redacted verifier can
check reservation and establishment but cannot see which key a withheld
seal uses.

#### Guard key rotation

[Guard rotation](#operation-Client.RotateGuardKey) requires
`cluster_custody.rotate`. Only one version can be pending. The leader generates
the new key and [establishes it](#operation-System.EstablishGuardKey)
with its commitment and recovery copy. Until then, new seals continue
to use the highest established version. Existing seals keep their
original version. Each standby acquires the new key.

#### Rotation after a leader or standby leaves

A departing leader or standby may retain material it already received.
The leader must reserve a new guard version and leader scope epoch as
part of the departure, unless the corresponding generation is already
pending. A verifier rejects a departure missing a required reservation.
The `System.ApplyControl` write of the departure also evicts the node
bound to the departing principal when that node has no capability.
Establishment proceeds as for an on-demand rotation. A promotion that
preserves membership or a planned change of the leader's keys requires
neither rotation. [Replacing a lost machine](#leader-replacement)
requires both.

### 14.5 Key establishment and transfer

Establishment commits the public key or commitment and the first
[recovery copy](#recovery-copies) together. Pending material has no
copy. For space and ingress keys, a custodian contributes through
[`Cluster.AcquireCustody`](#operation-Cluster.AcquireCustody). The
leader establishes leader scope keys itself. A TDH2a mint also
establishes the first pair.

The [mint offer](../datamodel/entities/core/custodian_contribution.dm)
binds the leader principal, leadership epoch, entitlement or leader
group, scope, key epoch, recipient ID and version, and the hash of the
recipient public key. At commit the leader rechecks the destination.
A stale contribution requires a new offer.

A leader, standby or custodian signs a complete
[`PrincipalInventory`](../datamodel/entities/core/principal_inventory.dm)
through `Cluster.ReportInventory`. The first report creates the record.
Later reports update that principal's record. The principal and its
current signing key are visible in Core. The lists of key and share
IDs are redacted. A change of signing key invalidates the previous
report until the holder reports again.

Under TDH2a, `System.AcquireCustody` can also update the leader's
own inventory when it establishes a pair. A report never grants
authority to hold a key.

#### Key material transfers

The leader's reconciler compares reported holdings with the keys
required by current appointments, entitlements and retained inventory.
Each holder independently decides whether to share. Deleting a space
ends acquisition and transfer of its keys.

The receiving principal signs a [`KeyRequest`](../datamodel/protocols/cluster/connection.dm)
naming its principal ID, the current [control head](#control-digest),
the material, the appointment authorising receipt and a fresh X-Wing recipient key.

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

The [encrypted transfer](#transfer-encryption) binds the material to
the request. Under TDH2a the envelope holds the masked share for an additional
pair. The share comes from an existing holder or, in an
[assisted join](#assisted-recovery), from the root that opened a
recovery copy. Only the joining holder receives it. The mask travels to
the leader beside the envelope.

The leader checks a request before supplying or relaying material.
The holder independently verifies the request signature, the current
head and the live appointment of the requesting principal. It checks
that the scope is live and matches its authenticated key metadata. An inventory
report cannot relabel a key or grant access. Both parties must recheck
authority before completion. A different control head requires a new
signed request.

The receiver checks the request digest, the sending principal's signature
and authority, and the material against its public key, point or guard
commitment. Only an [assisted join](#assisted-recovery) permits a transfer
without a named sender. A standby requires a transfer signed by the leader.

Standby acquisition through
[`Cluster.AcquirePrimaryMaterial`](#operation-Cluster.AcquirePrimaryMaterial)
writes nothing to Core. A standby asks for each established guard key
version, leader share and key of the leader scope it lacks. Under
Standard it receives the private key of the leader scope. Under TDH2a
it receives the custodian share of the pair of the leader and the
standbys and the leader share by the ID of the pair. A standby reports its own
holdings in `Cluster.ReportInventory`. Promotion requires all of this material.
The node keeps its private keys throughout this exchange.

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
[mint offer](#key-establishment-and-transfer) and no control head.

For each custodial key, a custodian point can appear in only one pair
in the accepted history. Verifiers retain this fact after deletion.
Rejoining requires fresh shares even under the same control head,
where the old proofs would still verify.

### 14.6 Recovery and reconciliation

#### Recovery copies

The reconciler targets the latest selected recipients for every
retained, established key, including keys of deleted spaces. Rewrapping
adds a [recovery copy](#recovery-copy-encryption) without changing the
key or its epoch. An authorised holder can rewrap directly to the
current recipient even if several recipient versions have passed.
If no holder is available, an operator can use [assisted recovery](#assisted-recovery).
For example, if A is replaced by B and then C while the holder is
offline, a copy for A and its private key suffice to rewrap directly
to C. An outstanding rewrap to B can no longer commit.

A holder encrypts a **recovery copy** to the public key of the
[recipient](#recovery-recipients) selected for that purpose. The
recipient can remain offline. The [recovery inventory](../datamodel/entities/core/custodial_key_recovery.dm)
is operational state. Each immutable copy is unique by material ID,
recipient ID and recipient version within its type.

| Record | Material | Who seals it |
| --- | --- | --- |
| `GuardKeyRecovery` | One established guard version | Leader |
| `CustodialKeyRecovery` under Standard | One scope private key | Holder of that key |
| `CustodialKeyRecovery` under TDH2a | Both shares of a matching pair | Each side independently seals its own share to the same recipient version |

For custodial keys the leader requests a copy from a holder reporting
the key through [`Cluster.RewrapCustody`](#operation-Cluster.RewrapCustody)
or supplies one itself. It adds a guard copy through
[`System.RewrapGuardKey`](#operation-System.RewrapGuardKey). Only the
recipient can check that an encrypted copy opens.

The root phrase cannot recover a machine’s [private keys](#node-keys).
The root can authorise [replacement](#leader-replacement) of a leader’s keys.

[`RootRecovery`](#operation-Client.RootRecovery) lets a current root
signer inspect recovery coverage and pending work independently of a
user session. [`ControlStatus`](#operation-Client.ControlStatus) gives
a session with `cluster.view` the leader's account of that work.
Neither read discloses encrypted copies.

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

Retirement is explicit. The root threshold must authorise deletion
and a copy for the current recipient of the same material must exist.
A verifier can check both facts. Only the recipient can test the copy.
Operators should open and check the replacement before retiring an
older copy. Without a holder or a usable copy the key may be lost.

#### Restoring a lost leader

A replacement must extend a verified history containing all accepted
control decisions. Operators must isolate the previous writer and
choose the history to extend. Verification alone cannot establish
that a backup is current or that the previous writer has stopped.

The root threshold authorises the [replacement](#leader-replacement).
After it commits, the incoming leader establishes the new guard version
and leader scope epoch with their recovery copies through ordinary writes.
Other scopes follow [normal establishment](#key-establishment-and-transfer).

The leader can publish state and accept writes while earlier keys
remain unavailable. Each operation still requires its usual authority
and material. A release needs the guard version and custody material
for that value. Issuance under an existing workload CA needs access to
its sealed key. Recovery can restore these independently, subject to
current holding rights. No cluster-wide unlock is required.

### 14.7 Secret releases

A release is a transient exchange. It produces no event or receipt in
the log. The end requester constructs a [`ReleaseRequest`](../datamodel/protocols/client/secrets.dm)
directly. For each exact `SecretRef` the requester generates a fresh
recipient key pair and binds its public key to a single request.

`ReleaseContext` names the cluster, requester type and ID, secret ID
and version, expiry in milliseconds, verified control head, observed block sequence and
purpose. `SessionReveal` selects `Client.RevealSecret`.
`RuntimeInput` selects `Cluster.RuntimeInputs` and carries one request
per pinned secret in reference order. `SourceFetch` selects
[Cluster.SourceCredential](#operation-Cluster.SourceCredential).
Only a source fetch includes the assigned instance ID in the signed
context. The exchange identifier is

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

The leader and each custodian require an exact match with their own
verified control head and history through at least the observed block.
A requester behind on ordinary blocks can still succeed. A custodian
behind the requester must catch up before serving a retry.

The custodian independently checks the signature, delegation, lifetime,
revocation and effective authority in its latest state. A reveal requires
access to that version in its space. A runtime request must refer to
material pinned by the assignment or needed for an authorised certificate
publication. A source fetch requires a member assigned that instance,
its pinned deployment and source, current availability in its space
and the exact credential version on the current source. Check the
request against each of these facts before releasing material. The
supplied material must match the version's commitments.

Each [contribution](../datamodel/protocols/client/secrets.dm) identifies
its author by principal ID and its source separately. Standard names
the live entitlement or leader group. TDH2a names the same live pair
on both sides, including a local runtime release. The contributor seals
to the request's recipient key and signs the result with its author,
source, role and `Q`. The requester checks each signature and the contributor's authority
at the signed control head before decryption. For a pair, a requester
without the pair record checks the matching source IDs and scope
entitlement. It cannot independently verify the pair assignment.

Neither check proves global freshness. A leader can withhold newer
decisions from both parties. The observed block number alone cannot
distinguish two operational histories at the same height.

A leader that also holds the custodian key can answer locally. For a
secret of the leader scope the leader and the standbys are the custody
source, and the leader contributes as their holder. A worker never contributes
to such a release. `Cluster.RuntimeInputs` refuses a secret of the
leader scope. A source fetch can release a leader-scope credential
only with purpose `SourceCredential` for the assigned origin.
No author can reveal an internal secret.

## 15. Communication

Participants communicate through **exchanges**. Each exchange is one
instance of an operation. Its declaration specifies which participant
can send each message and what can happen next. A connection can carry
several exchanges at once.

### 15.1 Connections

Members authenticate using [participant transport keys](#participant-transport-keys).
A browser authenticates the public origin using web TLS. Its certificate
may belong to a routing service and can survive changes of leader.
The browser origin also determines the relying party for passkeys.
A member route must preserve end-to-end participant authentication.

#### Discovery and reconnection

`ClusterConnectivity` lists public and member endpoints separately.
A cluster can route either listener externally through a stable DNS name
or load balancer. Otherwise members try the leader and standby
addresses. Distributor member routes remain available independently
of external routing to the leader. Self-hosted members can use a
node's underlay address and the configured member port when it has no
advertisement. The configured public origin remains a public candidate.

The leader, each standby and each distributor can
[publish](#operation-Cluster.PublishConnectivity) their own addresses.
Each principal signs an ordinary write to its `ParticipantConnectivity`
record. Empty lists withdraw its routes. External routing choices belong
to cluster settings. Neither an address nor a principal ID attached to
a route grants authority.

Enrolment and the member greeting supply current routes. Subscribers
receive replacements as routes change. A member tries the installed
or saved addresses using the same authentication rules for direct
connections and externally routed connections.

If no known key answers, a member can use [ReadControl](#operation-Client.ReadControl)
at a trusted public origin to verify a control extension before retrying.
The public response omits member addresses. A direct-only member that
missed every candidate key change needs an operator to supply signed
control evidence. The member verifies it against the same trust anchor
and accepted prefix. If every address is stale it also needs a new route.

Discovery cannot elect a leader or prove that a peer has disclosed
the latest decision. Pending work and recovery coverage in
[ControlStatus](#operation-Client.ControlStatus) remain leader reports.

### 15.2 Exchanges

The initiator chooses an exchange ID unique among live exchanges on
the connection. The opening message selects the operation. Subsequent
messages keep that operation and ID. A message tag has meaning only
within its operation.

Both parties follow the [declared transitions](#operation-registry)
in order. They must reject a message from the wrong sender, a change
of operation or a message with no transition from the current state.
Exchanges advance independently. Reaching `end` closes that exchange.

Cancellation follows the operation's own transitions. For example, a
[subscriber](#operation-Client.Subscribe) that sends `Stop` still accepts
commits in flight until `Stopped`. A `Stop` crossing `Stopped` has no
further effect.

### 15.3 Authentication

A client can bind an unbound connection by signing in or
[resuming a valid session](#operation-Client.ResumeSession). Only one
binding attempt can be pending. [Logout](#operation-Client.Logout)
clears the binding and subscription. The session can be resumed until
it expires or is [revoked](#independent-revocation).

On authentication, [`SessionInfo`](../datamodel/protocols/client/tunnel.dm)
includes the cluster ID, current write trust mode and observed block.
The client advances its observation with later receipts, snapshots and
subscription updates. It checks a known cluster ID against the pinned
value. For a [release](#secret-releases), the leader enforces the mode in force at
the time of the request, even if the session predates a mode change.

#### User login

A permanent `UserKey` supports both sign-in and signing. The
[login exchange](../datamodel/protocols/client/authentication.dm)
authenticates a connection. The leader generates a fresh random
32-byte challenge for one exchange, accepts one attempt within five
minutes and discards it on completion or disconnect. Neither the
challenge nor the assertion enters the log.

For a [passkey](#operation-Client.PasskeyLogin) the leader verifies a
WebAuthn assertion for the configured [public origin](#public-origin). For a
[native key](#operation-Client.KeyLogin) the client signs the
[login digest](#signing-inputs). In either case the leader checks
the response against a live credential of the user. If the account,
profile or credential changes between lookup and session issuance,
the client must restart the login.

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

### 15.4 Failure and disconnection

An exchange can return a [`Failure`](../datamodel/protocols/common.dm)
with a stable reason and a detail safe for the caller to see. A
[write refusal](#refusals) (`wire.OperationError`) can identify the affected mutations and
laws. Callers act on the reason, independently of the wording of the
detail.

| Outcome | What the caller can infer |
| --- | --- |
| `Busy` | Nothing was applied. The caller can retry the same request while it remains valid. |
| `Stale` | Nothing was applied. Refresh the relevant state or offer, prepare the request again and obtain fresh signatures. |
| Connection lost before a result | The outcome is unknown. Check committed state and follow the [replay rules](#replay-protection). |

Disconnection ends all live exchanges on the connection. It cannot
undo a commit. On reconnect a [viewer](#viewer-state) starts a fresh
view. A node receiving history [resumes](#resumption-and-live-updates)
from its last durably applied position.

### 15.5 Protocol versions

The [member greeting](#operation-Cluster.Connect) states the cluster
protocol version. The server accepts only a matching version. This
edition uses version 30. The software release and the
[block format](#editions) are separate identifiers.

## 16. State distribution

### 16.1 Viewer state

A client can follow [committed positions](#operation-Client.Subscribe)
or the [state visible to the viewer](#operation-Client.SubscribeState).
A connection permits one subscription at a time, including while it
opens or stops. A second request leaves the first subscription intact.

A state subscription begins with a snapshot. The leader checks
[visibility](#visibility) at each block. The viewer drops records and
associated data when access ends. A reconnect starts a fresh view.
Before reapplying a pending edit, the viewer must check its targets
against the [new view](#superseded-history).

A viewer receives `UserProfile` whenever it can see the corresponding
`User`. Only the owner and cluster administrators acting in person
receive the WebAuthn handle in the viewer. Redacted history hides the
handle, name and email. Checking that a rename preserved the email
requires the full profile versions.

An owner in person sees their complete user and agent sessions. An
agent sees only its own session among those records. The projection
includes `UserSession.token_hash` and `AgentSession.token.hash` when present
so the caller can propose a [revocation](#independent-revocation).
These are SHA-256 hashes of the complete bearer credentials. The
bearer itself never enters the entity. The `[redact]` annotations
still apply to history distribution.

### 16.2 Node projection

A worker verifies the [control sequence](#independent-verification)
even when it delegates operational verification. Its projection starts
with a snapshot. Each subsequent update advances one block, including
blocks with no changes to that worker.

A snapshot replaces the previous view within its scope. A delta changes
only the entries it names. An empty delta advances the worker's position
without changing those entries. An explicitly empty replacement list
clears all previous entries in that list.

#### Operational dependencies

Each local assignment carries its pinned deployment and source
definition and current source availability. Include the current credential
reference only where the source is available and requires a credential.
Credential contents travel only through a release. For remote workloads,
supply the identity, placement, serving state, relevant declarations and
peer facts needed by [permitted dependencies](#declared-connectivity).
Include a return path. Preparing a standby and retaining a draining
placement can require both hosts at once. Placement eligibility alone
creates no path. A shared peer cannot expand a workload's permissions.

A projection may change when another space withdraws a policy, a source
owner changes availability or a scheduler moves a workload. Remove
unneeded facts after accounting for all remaining dependencies. These
changes require no write in the consuming space. The `Entities` mode
still carries the complete redacted Core history.

#### Control sequence delivery

The first exchange on a leader connection is [Connect](#operation-Cluster.Connect).
The member supplies its verified `control_seq` and head digest. The
server returns only the decisions after that exact position. A reader
starting from a pinned [checkpoint](#control-checkpoints) supplies the
pin instead. Without either, delivery begins at genesis.

[ReadControl](#operation-Client.ReadControl) follows the same rules.
The server refuses conflicting or unknown positions. The reader verifies
each page against its trust anchor and accepted history. While `more`
is set it repeats the request from the resulting position. A page with
`more` must advance the sequence.

After verifying the serving leader, the member can subscribe from its
own operational cursors. A direct projection snapshot adds any decisions since
the greeting. Each delta carries the decisions in its block. An earlier
operational cursor never rolls back verified control. A member that
learns its peer has lost authority stops using that connection.

#### Delegated projections

A distributor independently verifies history under the cluster's
[verification policy](#verification-policy) and derives each worker's
view. The appointment grants no write, leadership or custody authority.
It requires no worker enrolment.

The worker keeps its connection to the leader for control, connectivity,
writes, reports and other requests. With `delegated` set in
[Subscribe](#operation-Cluster.Subscribe), the leader sends no projection
frames. The worker chooses a supplier from the appointments in its
verified control state. Routes are hints. Both peers authenticate each
other using their current transport keys.

The worker opens [Distribute](#operation-Cluster.Distribute) with the
verified control head and the leader's opening block as a minimum.
The distributor requires the same head, identifies the active or
draining worker from verified membership and supplies only that worker's
view. It waits until it has verified at least the requested block before
sending a snapshot. These frames carry no control decisions.

A control change ends the delegated session. Discard outstanding frames,
refresh control with the leader and check authority again. After any
interruption or supplier change, start with a fresh snapshot. If no
authorised supplier is reachable, wait and retry. A supplier can
withhold updates or misrepresent a view. The worker cannot independently
detect omissions or establish freshness.

### 16.3 History modes

The leader selects a [mode](#operation-Cluster.Subscribe) from the
member's committed roles and request. The member checks that the mode
meets its [verification requirements](#participant-verification-levels)
before acting on the data.

| Mode | Participant | Evidence and state delivered |
| --- | --- | --- |
| `Projection` | Worker permitted to trust a supplied view | Current view and subsequent changes |
| `Core` | Standalone custodian | Redacted core history without a worker view |
| `Entities` | Verifying worker or distributor | Redacted core history and complete versions of scoped records |
| `Full` | Standby, including one with custody or workloads | Every block, including reported writes, to build a full replica |

A standby always uses `Full`, including when it distributes projections.
Other distributors use `Entities` with the union of all active and
draining workers' scopes. They receive those workers' node histories,
applicable profiles and pinned deployment versions, including fields
normally hidden in redacted history. Admission adds the earlier node
versions needed to check the new member's profile. A distributor checks
each worker's evidence independently and shares common versions across
views.

An `Entities` subscriber derives its scope from the verified history.
It rejects missing or extra versions and checks each body against its
commitment. These checks cannot establish that the supplied history
[reaches the latest head](#guarantees-and-limitations).

Members check their roles and the applicable minimum before acting at
handoff and after each control decision. A change of mode requires a new
connection. A member lacking evidence suspends the affected role and
retains the keys it remains entitled to hold.

#### Redacted core frames

In `Core` and `Entities` modes the consumer receives a
[`CoreStreamFrame`](../datamodel/wire/core_stream.dm) for every block
affecting Core. Historical delivery may skip reported-only blocks.
Delivery must include genesis when starting from the beginning, the
block immediately before each subsequent control decision and the final
block of each delivered range.
A reported-only checkpoint carries no events and repeats the core head.
Live delivery includes every block, even one with no core changes.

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

In `Entities` mode the worker also receives the complete body of every
version of its own `Node`, oldest first. The snapshot carries every
version up to the handoff block and each live update carries the
versions of its block.
The worker checks each body against its commitment in core history.
It requires the profile to be the same as in the version before, unless
`Client.EntityWrites` wrote the version. A redacted reader checks the
profile commitment. It cannot inspect the contents of an inline profile.

#### Resumption and live updates

A `Full` cursor is a block reference. `Core` and `Entities` use a
block number and the control head in force there. The leader checks
the cursor against accepted history. A cursor confers no access.

If the cursor lies outside the accepted prefix, the leader returns
the control sequence in `Rebase`. The member checks that the sequence
preserves every [control decision](#control-digest) it has accepted.
Before replacing any operational history, it must also verify the
[handover](#leadership-and-handover) at the point of divergence.
The signed `resume_from` must identify the last common block and the
next block must record that handover. The member then rebuilds from
the common prefix.

A `Projection` subscriber checks control continuity and takes a fresh
snapshot on reconnect. If the first handover since its previous view
resumes before that view's block, the view has been
[superseded](#superseded-history). This comparison requires no
operational replay.

The [replay batch](../datamodel/protocols/cluster/connection.dm) range
`first..=through` describes the blocks scanned. Delivery starts immediately
after the durable cursor, or at block 1 without a cursor. Each batch
starts one block after the preceding `through`. The final record must
match `through`. The subscriber must verify the entire range before
advancing the cursor.
A full subscriber must receive every block in the range.

At handoff, `Core` and `Full` subscribers receive `CaughtUp(H)`.
An `Entities` worker takes a snapshot of its scoped records at the same
block `H`. The handoff must match the verified cursor. Live delivery
starts at `H + 1` and is consecutive. A `Core` subscriber receives one
core frame per block. An `Entities` worker applies each frame atomically
with the corresponding scope changes, even when the delta is empty.
After interruption, replay resumes after the last durably applied block.

## 17. Node obligations

A node must verify the [control sequence](#independent-verification)
and obtain the evidence required for each role before exercising it.
These obligations concern local behaviour that a verifier cannot
establish from the log alone.

### 17.1 Assignments and pinned inputs

The leader records scheduling decisions through
[`ScheduleInstances`](#operation-System.ScheduleInstances). Each decision
must satisfy the [instance laws](../datamodel/entities/core/instance.dm).
Dedicated placement fixes the host. For dynamic placement the scheduler
chooses an eligible worker when it creates the assignment. This edition
limits dynamic placement to stateless workloads. A move to another
node creates a new assignment while preserving the deployment ID.
A worker checks the assignment separately from the deployment author's
approval of the specification.

On creation and before starting a pending assignment, check current
node eligibility, listener and host port conflicts, capacity and
source availability. An assignment waiting for capacity must be
`Pending` and identify the limiting resource. It cannot run until
the transition is accepted. The choice among eligible nodes belongs
to the scheduler.

For example, a space administrator can grant an author permission to
request a host mount. The cluster must also make that capability
available on the selected worker through a [node access policy](#type-NodeAccessPolicy).
Neither decision suffices alone. A change to placement policy must
leave dedicated targets and live assignments eligible.

A worker reconciles against its latest accepted [view](#node-projection).
It must use the exact deployment and input versions [pinned](#references-and-version-pins)
by each assignment. Those pins do not freeze the rest of the view.
For example, the worker can lose its last ingress publication while
the assigned deployment version stays the same.

The worker must protect cached inputs and use them only for the
authorised workload and version. To obtain a missing secret it must
request an authorised [release](#secret-releases) of the pinned version.

Before starting an instance the worker checks the availability and
[pinned definition](#source-definitions) of its source. It may use a
released credential only to fetch from that origin. The deployment
author's access to a definition conveys no right to read its token.

### 17.2 Disconnected operation

A worker cannot infer withdrawal of an assignment or policy from
silence. It may rely on its last accepted view only while it meets the
[verification requirements](#participant-verification-levels). It may
remain unaware of changes made while disconnected.

On [reconnection](#resumption-and-live-updates), the worker resumes
reconciliation from the view at handoff. It must not act on intermediate
assignments encountered during replay.

If the worker's view was [superseded](#superseded-history), it must
discard queued reports from that view, reconcile against the replacement
assignments and report fresh observations.

### 17.3 Eviction

Only the authenticated leader can notify a worker of eviction.
Eviction ends membership. The worker stops its
workloads and removes cached state, secret inputs and local membership
keys. Re-enrolment requires fresh node keys.

A disconnect or ordinary access refusal gives no authority to erase
keys. If eviction contradicts a verified leadership, standby or distributor
appointment or a custody entitlement, the node ends the session and preserves its
material until the conflict is resolved.

### 17.4 Observations and progress

A worker reports observed node and instance status in Reported.
An assignment alone is no evidence that the worker has applied it.
On reconnect, the next version of each status follows the leader's
[opening version](../datamodel/wire/node_write_stream.dm), starting at
1 if absent. A version used only in discarded history may occur again.

Receiving a view, persisting it and applying it locally are distinct.
In [`NetworkStatus`](#operation-Cluster.NetworkStatus), `persisted_seq`
identifies the view saved locally. The worker may report success at
`applied_seq` only after applying the corresponding network state.
If `reconciliation_error` is set, the leader must not treat the report
as confirmation of successful application.

## 18. Compatibility and evolution

### 18.1 Editions

This edition pairs cluster protocol 30 with block log format 5.
The data model, [operation IDs](#operation-identifiers) and
[test vectors](#test-vectors) define the representations for this
edition. Retired operation numbers remain reserved.

### 18.2 Historical interpretation

A verifier decodes a block under the rules of its edition and computes
the commitments from the canonical values defined by that edition.
Changing a built-in definition or rewriting the log in a new encoding
is a migration.

A full history rewrite creates a new chain of hashes from block 1.
An original signature authenticates only its original signing input.
Recomputing branch heads and seals cannot establish that the original
author signed a changed proposal.

A migration must preserve the evidence for each claim it carries
forward and verify the resulting history and materialised state.
It must reject any signed input it cannot preserve. A conversion from
a history without a control sequence must establish the founding
control state, node and principal bindings, custody and guard material
and usable recovery copies. Changing the founding control head changes
the cluster ID. Participants must independently trust the resulting
[anchor](#trust-anchor) before accepting that history.

## 19. Security considerations

### 19.1 Trust and freshness

A valid chain proves continuity from the participant's [pin](#trust-anchor).
It cannot show that the sender disclosed the latest decision or every
competing branch. A withheld revocation can leave a disconnected
participant with stale authority. Checkpoints also place trust in the
state of the omitted prefix.

A [trust mode](#trust-modes) determines what evidence exists for a
write. A later increase in verification requirements cannot supply
missing author proofs for earlier writes. A sealed report establishes
what the cluster recorded. It cannot prove that a machine ran a
workload or erased a key.

### 19.2 Compromise and recovery

Revocation ends future authority. It cannot recall a secret already
released, a copied private key or an earlier recovery copy. After a
compromise, assess signing keys, recovery recipients, operational
keys and underlying credentials independently. Verify a replacement
recovery path before retiring the last usable one.

**Post-quantum protection (informative).** The guard is intended to
protect archived wraps against an adversary who copies a log or backup
today and later uses a quantum computer to defeat the public-key
encryption of the DEK. This protection depends on the guard key and
its recovery material remaining secret. It does not extend to a copy
of `W` obtained before sealing or during a release.

## A. Data model reference

Browse [entities](#entity-catalogue), [event log types](#event-log-types),
[control sequence types](#control-sequence-types) or
[supporting types](#supporting-types). Each entry expands to its
Bunait declaration and links to the source file.
[Appendix C](#law-index) indexes the laws by owner.

### A.1 Entity catalogue

The main log contains {{coreTypes}} Core and {{reportedTypes}} Reported
entity types. Its [`ControlWrite`](#type-ControlWrite) entity carries
the decisions that govern {{controlTypes}} nested Control types. The
catalogue shows their shared type numbers, [keys](#declarations)
and any [field partitioning](#field-partitions).

[`Deployment`](#type-Deployment) and [`Instance`](#type-Instance) each
reserve ID 1 for the node proxy. Allocation starts at 2 for both types.
Each node manages its proxy locally. Genesis creates no deployment or
instance with ID 1.

{{modelTypes entity}}

### A.2 Event log types

Proposals, accepted writes, blocks and filtered Core frames.

{{modelTypes event}}

### A.3 Control sequence types

[`ControlWrite`](#type-ControlWrite) contains the changes and signatures
of one decision. These declarations describe its contents, the
resulting state, bootstrap files, checkpoints and sequence delivery.

{{modelTypes control}}

### A.4 Supporting types

Shared records, scalar types, enumerations and the logical
[authorisation state](#authorisation-state) derived from them.

{{modelTypes supporting}}

## B. Operation registry

Each entry describes one operation's effects and links to its data
model declaration. Expand an exchange to see its messages, permitted
senders, transitions and declared laws. An exchange can carry a write
under a different ID. For example,
[`Client.SubmitControl`](#operation-Client.SubmitControl) carries a
[`Control.EntityWrites`](#operation-Control.EntityWrites) decision
recorded by [`System.ApplyControl`](#operation-System.ApplyControl).

- **Proof** names the signer or alternative evidence. A leader-generated
  write has no caller-proposed mutation list. Where the entry says
  *Author key*, the [signing requirements](#signing-requirements)
  determine which key can sign, including whether any mutation
  [requires a permanent key](#permanent-key-requirements). An ordinary
  proof uses [`D`](#proposal-digest) with the [signing context](#signing-context)
  derived from the operation and its effects.
- **Changes** lists the permitted differences from a proposal.
  [ID assignment](#assigned-ids) applies only on an allocated create
  or clone. The [reference](#references-within-a-write) and
  [transformation](#operation-specific-transformations) rules specify
  the exact fields and positions. An unchanged proposal still has to
  satisfy the operation's laws.

### B.1 Operations by ID

The registry lists {{operationCount}} operations from the data model.
Each entry shows its number within the partition and its complete
[operation ID](#operation-identifiers) in hexadecimal. *No direct write*
means that no event carries this ID. Any companion writes have their
own entries.
[Retired client and cluster numbers](../datamodel/wire/operation_ids.dm) remain
reserved for historical replay. Internal calls preserve the operation
that produced the write.

{{operationRegistry}}

### B.2 Operational effects of control

`System.ApplyControl` records its operational mutations after the
`ControlWrite` mutation in the order of the [`control_effects` laws](#law-index).
Within each law the leader orders mutations by ascending entity ID.
If several effects update one node, it writes the node once at the
first position. A full verifier reconstructs the exact list and rejects
missing, unrelated or inconsistent mutations.

A linked member follows its principal through a signing key change.
A leadership or standby appointment requires no node mutation by
itself. A decision may also admit a matching node. Only the founding
leader can acquire worker capabilities this way.

## C. Law index

The [data model](#relationship-to-the-data-model) defines {{lawCount}}
laws across the modules covered by this specification. Each expandable
entry lists the laws of an entity, operation or other declaration and
links to its source. The index includes the uniqueness and immutability laws implied by
each key, the identity law for each singleton and the instance laws
implied by enum transitions.

Access law numbers carry an `A` prefix here to distinguish them from
[state law numbers](#declarations-and-identifiers) on the same declaration.

{{lawIndex}}

## D. Test vectors

These examples are informative. Hexadecimal pairs denote bytes in
transmission order. Spaces separate groups for readability.

### D.1 Signing phrase vector

With sixteen zero bytes of entropy (eleven occurrences
of `abandon` followed by `about`) and a cluster ID of 32 bytes each
equal to `01`, the public key in hexadecimal is
`d31729a6b30c9782f76fce22a58def84407ce900369b065168cb37d8491c990e`.

### D.2 Canonical values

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

### D.3 Write header

The `ProposalHeader` and corresponding `EventHeader` have identical
bytes in this example. The author and operation come from
[§](#anatomy-of-a-log). The value `author_time = −1` illustrates
ZigZag encoding. The fields concatenate in tag order.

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

### D.4 Split mutation

The [`PlainValue`](../datamodel/entities/core/plain_value.dm) update
in [§](#anatomy-of-a-log) changes entity 18 in space 2 to version 4.
The value is `info`. The name `LOG_LEVEL` belongs to its placement. Here `A` denotes the encoded mutation header, `R` the redacted
partition and `U` the unredacted partition.

```text
A       08 05 10 02 18 12 20 04
R       22 04 696e666f
U       08 12 18 02
```

The complete entity is 14 bytes, `12 06` followed by `R`, then
`1a 04` followed by `U`. For this update the entity is unchanged
by acceptance. The [encoding of the body](#mutation-body-encoding)
differs as follows, including the outer field key and length.

```text
ProposedMutation.body@2   12 10 0a 0e 12 06 R 1a 04 U
EncodedMutation.full@2    12 0e       12 06 R 1a 04 U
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
H(R)  7e275ab9b0a1b7de5dc124ff7c78ca9207b590bff24edf494a283242b5f523bc
C     511800dd3dbba4ea83b251a59deb109473b86dd2aaa607f8dd1905795cc106fe
M     3b5f80162265aeff686b57e3627a7983ea502e90f5328e5b6b97555147ca7676
```

### D.5 Signing input

The example uses the [write header](#write-header) above, the single
[split mutation](#split-mutation), a cluster ID of 32 bytes each equal to
`11` in hexadecimal and agent signing key ID 5. The update requires
no ID substitution or admission digest. The agent signs the 32 raw
bytes of the [proposal digest](#proposal-digest) `D`.

```text
H(enc(write_header))
812d2c3caabefff6c3b163b5380c64d007ae17041b427064d69bb51bb72d4b64

D
6acf70e345ffc79e9afb10538f8743385bd5906c181fa6456d973bbfe8837db1
```

The [passkey challenge](#passkey-writes) example uses the prefix
`00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f` and a synthetic
digest of 32 bytes each equal to `ab` in hexadecimal.
The `challenge` string in the client data must be

```text
AAECAwQFBgcICQoLDA0OD6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6ur
```

### D.6 Canonical proof vector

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

### D.7 Custodial secret

This vector tests encoding and commitment order. It uses synthetic
bytes for ciphertexts and proofs. `xx × n` means `n` copies of the
hexadecimal byte `xx`.

The secret has ID 9 and space ID 3. Its
`key_id` is 300 and `encrypted_value` is `06 × 72`. The encoded
`DataKeyWrap` has `point = 01 × 32`, `ciphertext = 02 × 72`,
`challenge = 03 × 32`, `response = 04 × 32`, `second` absent and
`origin = 05 × 32`. The resulting `W` is 210 bytes.

The stored `CustodialSealed` record contains `wrap_hash = H(W)`,
guard key version 1, ciphertext `07 × 226` and nonce `08 × 24`.
The unredacted partition `U` is `08 09 18 03`.
The four [commitments](#mutation-body-commitments) in the redacted frame are
`H(R)`, `H(ac 02)`, `H(06 × 72)` and `H(W)`, respectively.

```text
H(R)      3cac26cbed1036604234f3c1f305e2b211381f66371a884e7eda9e49dd02cb20
H(ac 02)  6ab5d0d823d6c395820281f3293fd1b68db260f3a861997cb2d3a42a2c9bc16a
H(06×72)  5dc9b30dfe5f29789e8681daf25909bca763fc80195f7c7523ce3452b0c3f215
H(W)      1f98e351c4b72889dc5aae8f6834c96da2cdf20843fb865d5ed77654ed639328
C         1c5e8589627ec33e969ad4490acc8602b2f2f1b09662dfcf6d2f82c67c8ca310
```

Changing only the guard ciphertext changes `H(R)` and `C`. The last
three commitments and the [content hash](#guard-seal)
remain unchanged.

```text
content  b6f222ba7a64455ab9ad5b482b6be5021e144e0a43b330c5cf86169b4a92c44a
```

### D.8 Branch heads and block seal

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

### D.9 Control decisions

Three consecutive decisions exercise the
[control digest](#control-digest). The values come from the files
[`genesis.txt`](../rust/crates/control/vectors/genesis.txt),
[`policy.txt`](../rust/crates/control/vectors/policy.txt) and
[`leadership.txt`](../rust/crates/control/vectors/leadership.txt), which
also hold the complete `changes` and resulting `state` of each decision.
The first two `state` values occupy 1,716 bytes each and the third 1,790
bytes. Each `changes` ends with the operation ID as `18 81 80 14`.

The founding decision creates Ed25519 principals 1 to 5. Their private
seeds are `01 × 32`, `02 × 32`, `03 × 32`, `0a × 32` and `0b × 32`.
Principals 1, 2 and 3 sign for the root with threshold 2. Principal 4
leads and principal 5 is the standby. Wrapping recipient 1 has the
custody key `01 × 32` and recipient 2 the guard key `02 × 1216`.
Entitlement 1 gives principal 4 `AllSpaces` and ingress. The policy is
`TrustedLeader` with a worker minimum of `Projection` and direct leader projections enabled. The TLS fingerprints of principals 4 and 5 are
`0a × 32` and `0b × 32`. `ClusterIdentity` holds the nonce `09 × 32`.
The decision has no signatures and its `changes` occupy 1,867 bytes. Its head is the cluster ID.

```text
control_seq   1
previous      0000000000000000000000000000000000000000000000000000000000000000
state_hash    b31a657db83b159bba7f289200f1e04f17d6d921b0b31de1216619d75b3ed4f9
control_head  b45c116c154fa5d336d5c2f52331004d6417df2d2b2b54515620b75d4f761943
```

In decision 2 the root updates `VerificationPolicy` to `VerifiedWrites`
with a worker minimum of `Entities`. Principals 1
and 2 sign the head as `Root`.

```text
control_seq   2
previous      b45c116c154fa5d336d5c2f52331004d6417df2d2b2b54515620b75d4f761943
changes       0a 17 16 0a 09 08 f3 07 10 02 18 01 20 02 12 09 9a 3f 06 08
              02 10 03 18 01 18 81 80 14
state_hash    dceee385a0803ae3d41160879319490b182699b19cc5639d9ee98d5df94246de
control_head  3675775b5548e65306944355538d9bbeca462d3cd5d01f2ec07d1f49faa8be77

Signature of principal 1
efa5f9db4ecd50026a34d5e83d5d5a234d59d5e2f36d58cde90a0629da8485e7
ed9194625a0fa11667c360c2aac9be8337edbe18609e59d3a9c0d5ea24fe5d07

Signature of principal 2
9e13e03909a15d756ffa26a10c637523f5e9d3c425ddc5dea4e8f316e2ef237b
dc8a123418b6f2fe63241f62ba942449d143fdd1466063218a19d09cab5ab504
```

In decision 3 the root promotes principal 5. The decision updates
`LeaderAssignment`, deletes standby assignment 1 and creates standby
assignment 2 for principal 4. The `resume_from` of the new
`LeaderAssignment` names block 3 with the core head hash `03 × 32`, the
reported head hash `04 × 32` and write 30. Principals 2 and 3 sign the
head as `Root`. The leadership epoch is 2 afterwards.

```text
control_seq   3
previous      3675775b5548e65306944355538d9bbeca462d3cd5d01f2ec07d1f49faa8be77
changes       0a 7e
              5c 0a 09 08 ed 07 10 02 18 01 20 02
                 12 4f ea 3e 4c 08 05 12 48 08 03 12 20 (03 × 32)
                 1a 20 (04 × 32) 20 1e
              0b 0a 09 08 ee 07 10 03 18 01 20 02
              14 0a 09 08 ee 07 10 01 18 02 20 01 12 07 f2 3e 04 08 02 10 04
              18 81 80 14
state_hash    bd6833c54269db62c6e8f5c67f682cb6279794b4dcd693248ab060ce48b15fa8
control_head  7b3183190b85ca55206962a116f1c0aec2c7acb2fd538c0279d687b748df7976

Signature of principal 2
11875980fba982a07568bc445737f38d171c55771f3ba386f6ffcd6a808cef55
c8aa25aecc25952a3adab1a8e837da1971ec0591a3c1665b8801f76617afe403

Signature of principal 3
79ed59348d4e38d1e7e7e0f991d3354d4937180052f31a3ec10a068fb8bea048
3eed941b2cd9edb872ce425ab36ac045982549cc10a1d7e71b1862858aa25509
```

### D.10 Entity patch example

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

### D.11 Invalid encodings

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

## E. Canonical binary encoding

This appendix is normative for OpenDeploy. It defines the encoding
of complete values, including updates, and a separate encoding for
the [difference between two values](#canonical-entity-patches).

For a declared type, `enc(x)` is the canonical byte sequence representing
`x`. The enclosing field or protocol supplies the type and byte length.
A decoder must consume the entire input and reject any encoding that
differs from the rules below. Byte literals are hexadecimal.

### E.1 Integers and lengths

`V(n)` encodes an unsigned 64-bit integer in base 128, least significant
group first. Each byte carries seven bits of the value. Its high bit is
set on every byte except the last. Only the shortest representation is valid.
Zero encodes as `00`. A tenth byte, if present, must be `01`.

`L(b)` is `V(length(b))` followed by the bytes `b`. Lengths count bytes.
An empty sequence has length prefix `00`. A decoder must reject lengths
that exceed the remaining input.

### E.2 Fields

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

### E.3 Omission and presence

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

### E.4 Split records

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

### E.5 Mutation body encoding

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

### E.6 Lists and maps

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
invalid. [Appendix D](#test-vectors) gives examples.

### E.7 Canonical entity patches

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

## F. Cryptographic constructions

The [byte conventions](#hashes-and-commitments) apply throughout.
Quoted strings are literal UTF-8 bytes, including spaces, case and
punctuation. A message has a prefix only where its formula specifies
one. This appendix distinguishes [signing inputs](#signing-inputs),
[commitments](#commitment-domains), [state roots](#state-root-calculation)
and [key derivation](#key-derivation-domains). The [compact WebAuthn
template](#compact-webauthn-encoding) specifies the bytes needed to
reproduce an assertion.

### F.1 Signing inputs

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
| [Root write](#root-write-proofs) | Root signers meeting the current threshold | [`root_write_digest`](#root-write-proofs) |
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
| `Cluster.AcquireCustody` | Contributing principal | `H("OpenDeploy/node-write/v1", cluster_id, BE32(operation_id), node_write_v1)` |
| Secret release | Requesting key | [`Q`](#secret-releases), using the literal prefix `"OpenDeploy secret release v1"` |
| [Key request](#key-material-transfers) | Requesting principal | `H("OpenDeploy/key-request/v2", cluster_id, enc(request))` with 64 zero bytes in `signature` |
| [Key transfer](#key-material-transfers) | Sending principal | `H("OpenDeploy/key-transfer/v2", enc(unsigned_transfer))` |
| [Custody restore](#assisted-recovery) | One signer of the root | `H("OpenDeploy/custody-restore/v2", cluster_id, enc(request))` with 64 zero bytes in `signature` |

For `Cluster.AcquireCustody`, the verifier reconstructs one proposed
`CustodianContribution` create with ID zero. The `node_write_v1`
signing input uses fixed field numbers independent of the proposal
envelope. It binds the contributing principal, author time, proposed
mutations and nonce. It omits the session and signature. The verifier
checks the raw signature in the event, the leader's signature in the
offer, the holder and the matching recovery material in the
immediately following `System.AcquireCustody`. The leader authors the
contribution for a key of the leader scope, and the verifier checks
its signature against the leader's principal at that decision.
The key request, key transfer, agent access request and
release request are live exchanges. They have no corresponding author
proof in the log.

*To be written:* the signing inputs, field ordering and authorisation
checks for the reserved [retention operations](#pruning) `System.Prune`
and `System.SetManagedRetention`.

### F.2 Control sequence commitments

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

### F.3 Commitment domains

The [control domains](#control-sequence-commitments) are defined above.

| Domain | Computation or use |
| --- | --- |
| `OpenDeploy/guard-key/v1` | [Commitment](#secret-guard) to one guard key version in its `GuardKey` record |
| `OpenDeploy/node-key-fingerprint/v1` | [Fingerprint](#node-keys) of a node signing key that an operator compares |
| `OpenDeploy/parts/v2` | [Split mutation body](#mutation-body-commitments) |
| `OpenDeploy/admit-user/v1` | [Admission digest](#signing-context) over the target user's unrevoked credentials |
| `OpenDeploy/signing-context/v1` | [Combined context](#signing-context) for a write with both authorisation and admission inputs |
| `OpenDeploy/root-write/v2` | [Root write digest](#root-write-proofs) |
| `OpenDeploy/custody-origin/v1` | `H("OpenDeploy/custody-origin/v1", H(enc(write_header)), BE64(0), M₀)`, where `M₀` hashes the proposed secret before assignment and sealing. When the write creates its placement, append `BE64(1), M₁` inside the hash. `M₁` hashes the proposed placement with ID zero |
| `OpenDeploy/keeper/v2` | [Guard seal associated data](#guard-seal) binding the assigned secret ID to the encrypted content |

`D` uses `OpenDeploy/authored-write/v3` for ordinary proposals,
including [custodial value writes](#author-and-leader-commitments).
A `WriteProof` for a custodial value requires no additional signature.

### F.4 Custody digests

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

### F.5 Guard seal

The guard key commitment is

```text
commitment = H("OpenDeploy/guard-key/v1", guard_key)
```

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

### F.6 Transfer encryption

The [key transfer](#key-material-transfers) uses X-Wing (X25519 and
ML-KEM-768). The recipient public key is 1,216 bytes, the encapsulation
is 1,120 bytes and the nonce is a fresh 24-byte value. The request
digest is associated data.

```text
key = HKDF-SHA256(salt = "OpenDeploy/key-transfer/x-wing/v1",
                  IKM = shared_secret, info = request_hash, L = 32)
ciphertext = nonce || XChaCha20-Poly1305(key, nonce, material, request_hash)
```

### F.7 Recovery copy encryption

Both [recovery copy](#recovery-copies) schemes encrypt the material with XChaCha20-Poly1305 under a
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

### F.8 Share proofs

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

### F.9 State root calculation

#### Format 5

Compute the retained digest separately for Core and Reported. The
[authorisation directory](#authorisation-commitments) also contributes
to Core. The seal carries both partition heads. Derive the cluster
root from the pair.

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
retained = H((BE32(type_number) || series)...)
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
An unchanged partition keeps its previous root, initially 32 zero bytes.

#### Recovery and retention inputs

Reconstruct the authorisation histories in original write order from
retained versions and their acceptance metadata. Check the resulting
partition heads against the trusted [checkpoint](#recovery-checkpoints).
Restore unexpired request identities from the authenticated log suffix
through the checkpoint. Include the seven-day window for root writes.
Check the history links and the time of the boundary block before
discarding earlier requests. An unauthenticated nonce cache cannot
supply this evidence.

Before enabling finite retention, specify how the root covers
[`superseded_at`](../datamodel/storage/state_content.dm) when a retained
version's immediate successor has been pruned. The next surviving
version can have a different acceptance time. Include a test where
the restored replica must make the same decision at the next prune.

#### Authorisation commitments

Use scope 0 for `C` and the positive space ID for `S`. Include `C`
and every live space, even when empty. Initialise each set with
sequence 0, a 32-byte zero history and the digest of its empty state.
Create the empty set on space creation, apply that write's changes,
and remove a retired space from the final directory.

Each current fact has one entity type number, ID and 32-byte digest.
Use the following inputs. Omit deletions and identities outside the
specified statuses. Include disabled grants and revoked credentials.

| Fact | Scope | Digest |
| --- | --- | --- |
| Active or recovering locked user | C | `H(BE32(status))` |
| Permanent key of an included user | C | `H(BE32(version), enc(value))` |
| Active or draining member | C | `H(BE32(status), enc(signing_key), wg_public_key, tls_key_fingerprint)` |
| Configured public origin | C | `H(UTF8(public_origin))` |
| Cluster service account, cluster grant, cluster template, shared space template | C | `H(BE32(version), enc(value))` |
| Space grant, local template, space service account | Owning space | `H(BE32(version), enc(value))` |

Order facts by numeric type then ID. Order sets by numeric scope. Use
the following calculation with `s = BE64(scope)`. Repeated groups
are concatenated without a count. Advance the sequence and history once
per changed set per accepted write, using the resulting state.

```text
fact_entry = BE32(type_number) || BE64(id) || fact_digest
state      = H("OpenDeploy/authorisation-state/v1", s, fact_entry...)
seq        = previous_seq + 1
history    = H("OpenDeploy/authorisation-change/v1", cluster_id, s,
               previous_history, BE64(block_seq), BE64(write_seq),
               BE64(time), state)
```

The [signing context](#signing-context) uses `P = predecessors` for the
[bound sets](#authorisation-dependencies). Omit `P` for an empty list. The
directory contains one digest per live set after the complete block.

```text
predecessors = H("OpenDeploy/predecessors/v1", cluster_id,
                 (s || previous_history)...)
entry        = H("OpenDeploy/authorisation-head/v1", s, BE64(seq), history, state)
core_root    = H("OpenDeploy/core-state/v1", retained_core, entry...)
reported_root = retained_reported
cluster_root = H("OpenDeploy/cluster-state/v1", core_root, reported_root)
```

For a filtered check, start with a trusted block reference. Require
the anchor's block number to match. Rebuild the Core root from the
retained digest and ordered directory, then the Core head hash from
the supplied Core history and that root. Require equality with the
reference. Recompute the requested set's state from its facts, check
the scope, and require its entry exactly once in that directory.
Other scopes can remain opaque. The directory reveals their count.

A delta must name the installed entry as its base and advance its
sequence number. Check the complete
result before replacing the local set. A gap requires a fresh snapshot
or the missing changes. To check intermediate decisions, replay in
global write order from the trusted prefix, including earlier writes
in the same block. Check each changed history and its final entry.
Hash-only evidence authenticates digests. A reader evaluating permission
also needs the corresponding facts and the applicable target state.

#### Authorisation example

This calculation isolates the hashes with synthetic partition inputs.
Use cluster ID bytes `00` through `1f` in order, empty `C` and empty
`S(7)`. Write 8 in block 3 at time 1234 adds version 1 of service
account 1 in space 7. Its name is `bot`, its type number is 32 and
its canonical value is `08011203626f741807` in hex. Use 32 bytes of
`11` for retained Core and 32 bytes of `22` for Reported.

```text
predecessors  = 875c5cdceb689afcfe24aa0fd8bb342ab38e963d8f23cf7d51493d2a44b3256c
state         = 2b356dd2108ce4691ff8a6add778aaee949580bdef960e49234c447e9d3b5815
history       = ecc2e63dcb178781c5c5df96b7d47422361c8bee64d52749c7c6da2a590223cc
entry         = f68b6977851c061a475e7b09c844b6c59bc817ceffad09341c05d6d86f762023
core          = 4ec940a21751e52069bf933ad2f9227b2113920f98194fa8fe57c15d9e24e6af
cluster_root  = 80fccc478ead0a951eebf76421dc54801fbb767e4b273813fff5989386548f52
```

### F.10 Signing phrases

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

See the [signing phrase vector](#signing-phrase-vector).

### F.11 Key derivation domains

The following table records the purpose of each domain. Derivation
of private credentials is informative. A verifier uses the public keys
in the history and never needs a private key or a phrase.

| Domain | Purpose |
| --- | --- |
| `OpenDeploy/user-signing/v1` | HKDF-SHA-256 info for a [signing phrase](#signing-phrases), with the cluster ID as salt |
| `OpenDeploy/root/v1` | HKDF-SHA-256 salt for a [root phrase](#root-bundle-and-phrase) |
| `OpenDeploy/sealed-copy/hpke-x25519/v1` | HPKE info of a [recovery copy](#recovery-copies) for a custody recovery key |
| `OpenDeploy/sealed-copy/mlkem768-x25519/v1` | HKDF-SHA-256 salt of a recovery copy for a guard recovery key |
| `OpenDeploy/guard-recovery/v2` | Context of the recovery copy of a guard key version |
| `OpenDeploy/custodial-recovery/v3` | Context of the recovery copy of a custodial key or share |
| `OpenDeploy/key-transfer/x-wing/v1` | HKDF-SHA-256 salt of a [key material transfer](#key-material-transfers) |
| `OpenDeploy/custody/ristretto255-xchacha20poly1305/v4` | [Custody suite](#custody-suites) hash prefix, as in [share proofs](#share-proofs), and HKDF-SHA-256 salt |
| `OpenDeploy/TDH2a/ristretto255/second-generator/v1` | [TDH2a second generator](#share-proofs) derivation |

A root phrase is 24 words of the BIP39 English list, which encode 32
random bytes. HKDF-SHA-256 takes those bytes as input key material and
expands one 32-byte output per info label.

| Info label | Output |
| --- | --- |
| `signing` | Ed25519 seed of signer 1 |
| `custody recovery` | X25519 private key of the custody recovery key |
| `guard recovery` | Seed of the ML-KEM-768 with X25519 key pair of the guard recovery key |

No key derivation label substitutes for a signing input.

### F.12 Compact WebAuthn encoding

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
