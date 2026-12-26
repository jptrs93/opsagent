# Proposal for the OpenDeploy System Specification

**Draft for review · 17 December 2026**

Publish a versioned **OpenDeploy System Specification** alongside the
[data model](../../datamodel/README.md). Together they should give someone
enough information to build a compatible client, worker, primary or
independent verifier without reading the Rust source.

This proposal covers the scope, organisation and publication of that
specification. The chapter outline carries no new protocol decisions.
The [current documentation conventions](../documentation.md) remain in
effect while we review it.

## What belongs in the specification?

The protocol covers how participants communicate, establish authority,
accept changes and agree on the meaning of history. The system specification
also covers what participants must do with that state. A worker could verify
every block correctly and still route traffic to the wrong deployment.
That is why I favour **System Specification** as the title.

For each rule, ask whether two implementations could choose differently
and still interoperate, verify the same history and deliver the required
behaviour. Where they can, specify the guarantee and leave the choice open.

| Specify | Leave to the implementation |
| --- | --- |
| Which state contributes to a root and how to compute it | MatDB pages, indexes and compaction |
| When a primary may acknowledge or publish a write | Group commit, queues and thread ownership |
| Which placements are valid and what a worker must run | How a scheduler chooses among valid placements |
| How replay joins live delivery without a gap | Reader tasks, disk batches and buffering |
| How a WebSocket peer frames an exchange | Tokio tasks and internal request IDs |
| What evidence authorises an operation | How the engine caches credentials or evaluates an index |

## Give each rule one home

| Document | Responsibility |
| --- | --- |
| System Specification | Shared rules, algorithms, participant obligations, trust assumptions and guarantees across operations |
| Data Model Specification | Exact declarations, tags, entity laws, permissions, operation-specific rules, messages and transitions |
| [Product documentation](../../user-docs/README.md) | Explain the design, guide operators and describe settings and fields |
| [Engineering documentation](../architecture.md) | Map the implementation, explain internal choices and show how to test them |
| [Design principles](../design-principles.md) and [coding style](../engineering/coding-style.md) | Explain the rationale for recurring decisions and how contributors should write code |

The first two documents form one normative contract. A prose requirement
can be as binding as a typed declaration. Give every requirement one
authoritative location and link to it from the other document. Treat a
contradiction as a specification defect to resolve before publication.

The [model introduction](../../datamodel/README.md) currently uses the
title *OpenDeploy system specification*. Rename it *OpenDeploy Data Model
Specification* when the companion document lands. Identify which modules
belong to the published contract. For example, the [storage declarations](../../datamodel/storage/)
describe specific file formats, and [proposed](../../datamodel/proposed/)
holds unsettled work. Neither should bind every implementation.

### How the split would read

**Entities.** Define identity by entity type and ID, allocation, version
progression, deletion and stream membership once. Explain how fields
inherit their partition, how a nested annotation overrides it and how the
two partitions preserve the presence of an optional record or the selected
union variant. Link to the [entity catalogue](../../datamodel/entities/)
for each field's actual placement. Explain separately who can view it.

**Authentication.** Follow the chain of authority from founding through
user admission, credential enrolment, session creation, write delegation
and revocation. State what the primary checks on a live connection and
what a verifier can establish from core history alone. Link to
[UserSession](../../datamodel/entities/reported/user_session.dm) and
[UserSigningKey](../../datamodel/entities/core/user_signing_key.dm)
for their fields and laws.

**Write acceptance.** Explain how the author signs a proposal, how the
primary assigns IDs and how a verifier checks and reverses permitted
changes. The [operation declaration](../../datamodel/protocols/client/writes.dm)
determines whether a particular write may reference an earlier create.
Link to the exact [proof input](../../datamodel/wire/authority.dm) and
[block commitments](../../datamodel/block/block.dm) wherever the reader
needs the byte-level definitions.

## Proposed sidebar

Use one continuous document. Show the numbered chapters in the sidebar
and expand the current chapter to reveal its sections. Keep section
anchors stable when numbering changes.

```text
OpenDeploy System Specification
Version 0.1 — Draft

1. Introduction
   1.1 Scope
   1.2 Goals and non-goals
   1.3 Terminology
   1.4 Conformance by participant
   1.5 Relationship to the data model

2. System overview
   2.1 Clusters and participants
   2.2 The primary
   2.3 Workers and distributors
   2.4 Clients
   2.5 Trust boundaries
   2.6 Security guarantees and limitations

3. Data representation
   3.1 Primitive types
   3.2 Records, enumerations and unions
   3.3 Canonical encoding
   3.4 Identifiers and references
   3.5 Time and ordering
   3.6 Cryptographic primitives

4. State model
   4.1 Entities
   4.2 Versions and deletion
   4.3 Core and reported state
   4.4 Field partitions and redaction
   4.5 Laws and invariants
   4.6 Minimum materialised state
   4.7 Retention

5. Operations and writes
   5.1 Operations and exchanges
   5.2 Authorship
   5.3 Mutations
   5.4 Identifier allocation and references
   5.5 Proposed and accepted writes
   5.6 Validation and atomicity
   5.7 System operations and consequences
   5.8 Acceptance and receipts

6. Blocks and commitments
   6.1 Genesis
   6.2 Global write order and branch heads
   6.3 Block construction
   6.4 Mutation and event commitments
   6.5 Stream heads
   6.6 Materialised state roots
   6.7 Block seals
   6.8 Durability and publication

7. Cluster control
   7.1 Trust anchor and root signers
   7.2 Control sequence and control decisions
   7.3 Principals, assignments and grants
   7.4 Leadership epochs and handover
   7.5 Custody entitlements and recovery recipients
   7.6 Trust modes and transitions
   7.7 Leader replacement and recovery

8. Identity and authentication
   8.1 Root authority
   8.2 Users and user keys
   8.3 Sessions and signing keys
   8.4 Invitations and recovery
   8.5 Agents
   8.6 Nodes and enrolment
   8.7 Service accounts
   8.8 Revocation and expiry

9. Authorisation
   9.1 Permissions
   9.2 Resources and scopes
   9.3 Grants and templates
   9.4 Permission evaluation
   9.5 Delegation
   9.6 Visibility and disclosure

10. Signatures and verification
    10.1 Signing authority
    10.2 Authored write proofs
    10.3 Acceptance transformations
    10.4 Replay protection
    10.5 Control signatures
    10.6 Full verification
    10.7 Redacted verification
    10.8 Verification limitations

11. Secrets and key custody
    11.1 Key hierarchy
    11.2 Secret encryption
    11.3 Secret guard
    11.4 Custodians and scopes
    11.5 Standard custody
    11.6 Threshold custody
    11.7 Key establishment and distribution
    11.8 Secret release
    11.9 Rotation and recovery

12. Communication
    12.1 Connections and identities
    12.2 Operation identifiers
    12.3 Exchange lifecycles
    12.4 Message framing
    12.5 Browser transport
    12.6 Member transport
    12.7 Failures and termination
    12.8 Protocol compatibility

13. State distribution
    13.1 Snapshots and deltas
    13.2 Viewer projections
    13.3 Node projections
    13.4 Redacted history
    13.5 Full history
    13.6 Subscription negotiation
    13.7 Replay and transition to live state
    13.8 Disconnection and resumption

14. Workload execution
    14.1 Desired and reported state
    14.2 Deployment and instance lifecycle
    14.3 Placement and scheduling
    14.4 Configuration and dependencies
    14.5 Persistent storage
    14.6 Assets and content
    14.7 Reconciliation
    14.8 Disconnected operation

15. Networking
    15.1 Virtual networks
    15.2 Address derivation
    15.3 Name resolution
    15.4 Connectivity and isolation
    15.5 Network policy
    15.6 Ingress
    15.7 Certificates

16. Compatibility and evolution
    16.1 Specification versions
    16.2 Protocol versions
    16.3 Changes to the data model
    16.4 Historical interpretation

Appendices
    A. Data model reference
    B. Operation registry
    C. Cryptographic test vectors
    D. Worked examples
    E. Glossary
```

## Presentation and publication

Use [The Update Framework Specification](https://theupdateframework.github.io/specification/latest/)
as the visual reference. Write one Markdown file per chapter and assemble
them into a single static HTML document.

- Show the version, status and publication date above the introduction.
  Pin each edition to the corresponding data model and test vectors.
  Keep published editions addressable separately from the latest draft.
- Use a persistent sidebar, a readable text column, dark serif body text,
  blue links and monospace identifiers on white. Provide a print stylesheet.
- Number algorithms, figures and tables. Distinguish requirements from
  informative examples and rationale. Name the participant responsible
  for each step and specify what happens on failure.
- Link type names to rendered declarations in the same edition. Generate
  the catalogue and operation registry from the model. Reuse the
  [project glossary](../ubiquitous-language.md) as the source of terms.
- Keep undecided alternatives in future work. Mark agreed but unimplemented
  behaviour as **planned** in drafts and link to the
  [implementation gaps](rust-primary-remaining-work.md).

## First pass

Start with one complete example of a user creating a deployment in
`VerifiedWrites` mode. Provide the starting state and authority records,
the proposal with an unassigned ID, its encoded proof input and signature,
the accepted mutation, any system consequences, the block and resulting
stream heads and state roots. Show which bytes a redacted verifier receives
and which checks it can perform. Include an invalid assignment and the
expected rejection.

Publish the inputs and expected outputs as machine-readable fixtures.
Use the same files in the worked example and the client, primary and
verifier tests. A reviewer should be able to reproduce the digests without
consulting Rust. Any step that requires reading the implementation points
to a gap in the draft.

Use that example to test the proposed division of responsibilities before
moving the rest of the documentation.

| Existing material | What to bring into the specification |
| --- | --- |
| [Model introduction](../../datamodel/README.md) | General partition, state and authority rules. Keep DSL and tooling instructions with the model. |
| [Authentication](../engineering/auth.md) and [signed core](../engineering/signed-core.md) | Participant obligations, authority checks and limits of verification |
| [Write acceptance](entity-partitions-and-write-acceptance.md) | Settled transformations and worked examples |
| [Engine design](../engineering/refining-the-engine.md) | State commitments and hashing |
| [Primary exchanges](../engineering/primary-protocol.md) and [protocol crate](../../rust/crates/protocol/README.md) | Exchange behaviour and framing required by each supported transport |
| [Secret custody](secret-keys-shares-and-guard.md) | Agreed procedures and the guarantees of each configuration |

As each chapter lands, replace duplicated requirements with links, retain
implementation guidance in engineering notes and update the
[documentation map](../README.md) and [conventions](../documentation.md).

## Questions for independent review

1. Could a reader tell which requirements apply to a browser client,
   projection-only worker, redacted verifier and full replica?
2. Where would two independent implementations still have to guess,
   particularly about acceptance, verification and failure behaviour?
3. Does the split between chapters and declarations give each rule a
   single obvious home? Flag any likely duplication or omission.
4. Which workload and networking behaviours must agree across implementations?
   Which choices should remain local?
5. Would the proposed worked example expose the most important gaps?
   Suggest a second example if it would exercise a different boundary.
