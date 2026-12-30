# State protocol decisions and refactor sprint

29 December 2026 · Decisions, implementation and verification

The goal is to let participants verify the authority behind the changes
they rely on while keeping one ordered event log, atomic writes and a
recoverable full replica. A worker should eventually be able to check
the grants relevant to production without learning who has access to
every developer's personal space.

The [state protocol](../../spec/index.html) and [data model](../../datamodel/README.md)
define the contract. The [review](../../spec/next-steps.md) tracks
conformance gaps. The [spaces discussion](spaces-and-scoped-subscriptions.md)
records alternatives. This document distinguishes what the development
build implements from the original sprint acceptance criteria.

- [Decisions to preserve](#decisions-to-preserve)
- [Authorisation histories](#authorisation-histories)
- [Implementation decisions](#implementation-decisions)
- [Verification and remaining limits](#verification-and-remaining-limits)
- [Refactor sprint](#refactor-sprint)
- [Acceptance scenarios](#acceptance-scenarios)
- [Later work](#later-work)

## Decisions to preserve

**In brief.** Keep control small, independently verifiable and append-only.
Use ordinary writes for the rest of the cluster. Derive a history for
cluster authorisation and one for each space. Require a signer changing
authority to sign over the exact predecessor of each changed set. Commit
to all retained state and add commitments to facts a participant needs
to verify separately. Keep trusted delivery available for participants
that delegate verification.

### One log, several questions

| Question | Protocol concept |
| --- | --- |
| What happened and in what order? | Global writes, blocks and partition history hashes |
| Who establishes trust and may change it? | The nested control sequence |
| Who could perform an action at that position? | Preceding authorisation state, applicable access laws, target facts and signing evidence |
| Who administers a record? | Its single cluster or space owner |
| What must survive recovery? | Protocol-retained records, metadata and other facts required to continue |
| What does a participant need to receive? | Its subscription, visibility and operational dependencies |

**Core** contains configuration, decisions, assignments and authority.
**Reported** contains observations, read sessions and log and metrics
metadata. Both contain cluster and space records. A scheduler can use a
Reported observation to make a Core assignment. Both histories include a
mixed write at the same global position. Apply the whole write or none
of it, including any changes spanning several spaces.

Use common entity, singleton, version, CRUD and operation conventions.
Control and ordinary entities share the entity tag registry. Operation
IDs use one partitioned registry. Keep encoding conventions in the
reference material. An entity may restrict deletion and define a custom
lifecycle. A status enum with transitions is one pattern. Deletion
retires the ID permanently in that accepted history. Deployment and
instance IDs start at 2. Each reserves ID 1 for the node proxy.

Evaluators agree on validity. Several applicable refusal explanations
are acceptable. Separate local admission limits from protocol validity.
Preserve refusal classes, confidentiality and retry behaviour. Versions
provide optimistic concurrency control on individual entities.

### Control, people and machines

- Every participant verifies the [control sequence](../../spec/index.html#control-sequence)
  from its trust anchor without requiring the wider log. A pinned control
  checkpoint can replace the earlier control prefix. The cluster ID is
  the founding control head.
- The main log stores successive versions of the singleton
  `ControlWrite`. Each carries the delta of `Control.EntityWrites`.
  Materialise the control entities by replay. Compute digests from the
  specified inputs. The inner signatures authorise the decision.
  `System.ApplyControl` records it and the required operational effects
  atomically. A leader seal cannot replace the required signatures.
- `control_seq` is the singleton version. The leadership epoch is the
  `LeaderAssignment` version. A principal has a stable ID and signing
  key. Appointment, entitlement and grant IDs identify incarnations.
  Editing preserves the ID. Revoking and reappointing creates a fresh
  ID, invalidating old requests.
- Control is independently intelligible. A leader, standby or custodian
  can operate without worker enrolment. Match a live node and principal
  by signing key. A shared signing key or transport pin changes atomically
  in both records. A node can remain enrolled when an appointment ends.
- The preceding root threshold governs control. Changing root signing
  policy requires the incoming threshold too. A single grantee can
  exercise its delegated control permissions within their bounds. A
  participant can update its own TLS pin under the specified rule.
  Customers can revoke a provider's infrastructure grant, including the
  last one. Remove appointments and rotate affected material separately
  or as part of the same authorised exit.

### Handover, failure and connectivity

The incoming leader records the promotion as the **only write in the
first block of the new epoch**, with the required effects inside it.
`resume_from` names the preceding sealed block. Genesis has its own
rule. A valid handover may supersede operational history but must
preserve every accepted control decision. An acknowledgement describes
the accepting history. Replication guarantees, election, fencing and
routing changes belong to the installation.

Rebuild from the retained prefix. Reset affected projections, report
versions, replay protection, sessions and caches. Discard queued reports
from the old branch and reconcile again. A reused number on a replacement
branch may identify a different record. Clients refresh before retrying.
External effects can require human recovery. A divergent durable standby
needs an explicit verified rebuild.

Keep independent machine signing, transport, network and local keys.
Member TLS pins identify participants. Check the current role after
control catch-up in the connection greeting and on later decisions.
Public web TLS and the WebAuthn origin have separate responsibilities.
Keep the browser. Preserve end-to-end member authentication through
external routing. WireGuard serves workload networking.

Signed operational `ParticipantConnectivity` advertisements and cluster
settings supply `ClusterConnectivity`. Support direct addresses and
stable DNS or load balancing. Routes grant no authority. An offline
member that missed all candidate keys can obtain signed control evidence
through a trusted public origin. Direct-only recovery can require operator
input, including a new route.

### Custody and recovery

Control answers who may hold material. The operational log records
epochs, establishment, pairs, reported holdings and recovery copies.
The leader reconciles the latest desired holdings. The holder checks
each transfer independently against current authority and the named
appointment. Signing authority, an exchange's temporary wrapping key
and an offline recovery recipient are separate concepts.

- Each space has a custody scope. Issued ingress keys share one ingress
  scope. The leader and standbys hold the leader scope, guard material
  and relevant leader shares. Preserve Standard and TDH2a semantics.
- `Pending` and `Established` describe creation of usable material.
  Establishment does not imply distribution to every holder. Keep the
  independent signed contribution and the transient mint exchange.
  Preserve old epochs for old seals. A pending newest custody epoch
  blocks new encryption. Guard sealing can continue on the last established
  guard version while the next is pending.
- Root signing, custody recovery and guard recovery can rotate independently.
  A single recovery phrase is a provisioning option. Select a new
  recovery recipient immediately. Rewrap retained material asynchronously
  to the latest recipient, skipping intermediate versions. Preserve old
  copies until explicit authorised retirement with replacement coverage.
  Support assisted recovery when no active holder can rewrap.
- Enforce the suite-specific consequences of lost entitlements, pair
  retirement and infrastructure departures. Backup recovery of a lost
  leader requires verified history, operator acceptance of the boundary
  and root approval. Fresh leader and guard material allow progress while
  operations needing missing older material wait.
- Release checks bind the purpose, exact material, requester and verified
  control head. Each contributor verifies the requester and effective
  permission independently. The control heads must match and the holder
  must have reached the requester's observed block. An older requester
  can succeed under current permission. Withholding a newer decision from
  both sides remains possible.

### Ownership and access

Every entity has one owner for life. Cluster ownership, visibility,
inclusion in cluster authorisation and distribution to a participant
are separate decisions. Moving a resource clones it under a new ID,
updates required references and deletes the source atomically. Check
every affected permission before the write. Grants never move implicitly.

| Area | Target |
| --- | --- |
| Grants | Disjoint cluster and space permission families. Each `SpaceGrant` binds one space. Granting access to two spaces takes two grants, which can share a write. No implicit cluster override. |
| Templates | `ClusterGrantTemplate` contains cluster rules. `SpaceGrantTemplate` can be local or shared. A binding can narrow applicable targets in its one space. |
| Evaluation | Expand enabled grants, match targets, apply delegation limits and matching denies within scope. Check the state preceding the entire write. Enforce permanent-key requirements. |
| Administration | Retain a cluster administrator. A person with recovery permission can explicitly appoint a space administrator, including themselves. The new grant can authorise a later write. Creating a space grants no access by itself. |
| Workloads | A space account is local to its owner. A cluster account may hold cluster grants and individual space grants. A session binds the type and ID from the pinned deployment. Preserve separate user, agent and workload evidence. |
| Infrastructure | Cluster placement policy can select several spaces. Host features require author permission and worker eligibility. Default-space shared inputs still require permission in the input's owning space. |

### Operational dependencies

- **Domains and ingress.** Cluster-owned `DomainAllocation` reserves
  exact names or simple wildcard suffixes for one space. Prevent overlap
  between spaces. No allocation means no publication. Ingress belongs
  to the target space and changes independently of deployment versions.
  Keep surviving publications covered after each write.
- **Sources.** Give each `Source` one immutable owner and origin. A
  cluster source serves explicitly selected spaces. A local source
  serves only its own. Separate administration, `source.use`, input
  verification and credential release. Pin the definition and exact
  input. Check current availability on assignment, fetch and start,
  including cache hits. Withdrawal alone need not stop a running instance.
  A repository signature alone cannot establish build output identity.
- **Connectivity.** Version `connects_to` with the deployment. Empty
  means no outbound workload dependencies. Allow exact deployment IDs
  and `OwnSpace`. A declared same-space path needs no additional policy.
  Cross-space traffic also needs a live destination-owned `NetworkPolicy`.
  A changed declaration follows rollout. Withdrawal applies to old
  versions too. A deleted peer leaves an unresolved, ineffective reference.
- **Placement.** Keep dedicated scheduling and initially limit dynamic
  placement to stateless workloads. Reassignment creates a new instance.
  Build network inputs from actual placements, including standby and
  draining instances where needed. Bind an authorised workload identity
  to its hosting peer. Shared peers cannot widen another instance's
  access. Update peers and routes incrementally. Document networking
  mechanics and reconciliation procedures separately from state protocol
  obligations.

### Verification and delivery

Every participant verifies control. `TrustedLeader` and `VerifiedWrites`
govern what operational evidence is required. A switch to stricter
verification cannot prove earlier admissions. Apply the required
temporary credential and session invalidations at the boundary.

| Mode | Commitment to preserve |
| --- | --- |
| `Projection` | Trust the authorised supplier for the supplied view and its completeness. |
| `Core` | A standalone custodian follows redacted Core history. |
| `Entities` | A verifying worker or distributor follows redacted Core plus scoped full versions and derives its own view. |
| `Full` | A standby receives every block, including Reported. |

The control policy sets the worker minimum and whether the leader may
supply projections. Workers can demand more evidence locally. A
distributor combines independent verification with publication and is
trusted cluster-wide for delegated projections. A remote worker with
custody needs at least `Entities`. Recheck appointments and evidence
before acting after handoff or policy change.

Space-filtered history is a target beyond the current four modes.
Distinguish authenticating a supplied input, proving completeness for
a committed set, proving a globally valid transition and detecting a
withheld tail. A worker checking a deployment author need not prove
global hostname uniqueness or every scheduling decision. It still
needs sufficient placement and policy evidence for any network access
it derives locally. A trusted projection remains useful.

### State, commitments and recovery

[Figure 2](../../spec/index.html#od-state-commitments) illustrates the
commitments. Keep the two partition histories and the global
order. Retain versions, deletion records, authorship and acceptance
metadata, allocation and prune counters. Protocol requirements determine
minimum materialised state. A replica can reconstruct commitments after
discarding every cache. Historical versions can still be active inputs.

The Core root covers retained Core and derived authorisation
commitments. The Reported root covers retained Reported. Derive a
cluster root from the pair. A record may contribute to several checks.
Neither a deployment edit nor a change to a projection automatically
changes authorisation. No commitment per rendered projection is planned.

A recovered replica must behave like genesis replay of the same history,
including subsequent acceptance, allocation, reads, duplicate handling,
roots and pruning. Checkpoint evidence includes the trusted boundary
and any history needed to reconstruct unexpired request identities.
A full audit requires the log and proofs. Independent operational replay
still starts at genesis. Keep all history this edition. Reserve explicit
`System.Prune` for finite retention. Preserve successor acceptance times
and transitive pins when that feature is introduced.

## Authorisation histories

Each of
`C` and `S(space_id)` has its own history derived from ordinary Core
writes. There is no second nested proposal or grant log. Distinguish
three values.

| Value | Meaning |
| --- | --- |
| Derived sequence number | How many accepted writes have changed this set. Useful for catch-up and comparison. |
| History head hash | Which ordered history the signer observed. Equal positions on two branches can have different hashes. |
| State root | Which authorisation facts are present at that position. Two histories can reach the same state. |

For each write, derive the before and after contents of every affected
set. Advance each changed history **once per write**, including within a
block. A source record changing version alone is insufficient. For
example, exclude a profile rename and capability report, include an
approved member's signing key change and a permanent credential
revocation. Specify which version fields are part of the derived value.

An independently signed write changing a set signs its **exact preceding
history head**, bound to the cluster and scope. The position is implicit.
Do not require a client-assigned global sequence number. A bounded
ancestor window and periodic exact predecessors remain alternatives
for a future edition. A subsequent policy change must preserve how
earlier signatures are interpreted.

| Example | Exact predecessors required by the agreed change rule |
| --- | --- |
| Rename a user without changing their authority | None |
| Revoke an approved user's permanent credential | `C` |
| Change one or several grants in A | `S(A)` |
| Approve a user and create grants in A and B | `C`, `S(A)`, `S(B)` |
| Deploy in A without changing authority | None |

This table covers **changed** sets. This edition omits read-only
dependencies such as `C` when editing a grant in A. It imposes no
general binding on operational writes. In every case evaluate permission
against current state immediately before acceptance. A later write in
the same block sees the updated heads. A stale signed proposal requires
a new approval. Never rewrite a signed reference during submission.

A reference to an earlier head alone cannot prove a write preceded
revocation. Independent verification needs evidence of ordering,
including changes within a block. An authority history follows the
accepted operational branch after handover. The separate control
sequence keeps its stronger continuity rule.

## Implementation decisions

| Question | Decision for protocol 30 |
| --- | --- |
| Which fields matter? | Derive only the approved user's ID and status from `User`. Keep name and email in a separately versioned `UserProfile` outside C. Select member identity, lifecycle and keys separately from capability reports. A change to an included whole record binds its version as well. |
| Which predecessor? | Derive one signing context from the preceding histories of the changed sets, sorted by scope, and any admission digest. Scope 0 denotes C. Only the submission may carry a context hint. Neither header stores these inputs. |
| Which writes sign it? | Signed user, agent, root and service account proposals. Special proofs and leader effects retain their own rules. Derive histories for every accepted effect. |
| Do template edits propagate? | Bindings follow the current version. Editing a shared template advances C once. Re-evaluate permissions in each binding space. |
| What evidence reaches writers? | Signing context carries C and visible space heads. The root inventory carries C. The anchor contains the retained Core digest, Core history and the ordered digest directory. Validate membership and check against an independently trusted head when available. |
| What does that prove? | A trusted anchor authenticates a complete fact set at the supplied head. A newer context provided by the supplier alone cannot prove freshness. A redacted reader cannot independently recompute all retained data. |
| How do we recover? | Restore histories in global write order from retained versions. Verify partition roots. Recover unexpired request identities by authenticating the log suffix through the seven-day root window. Cost grows with retained authority history and recent traffic. |

[Appendix F.9](../../spec/index.html#authorisation-commitments) gives the
hash inputs, initial state and an independently calculated example.
The [canonical code](../../rust/crates/datamodel/src/authorisation.rs)
is shared by producers and readers. [The engine](../../rust/crates/engine/src/authorisation.rs)
stages the derived effects with the same atomicity as the writes.

### Operational decisions for milestone 5

- A cluster administrator allocates exact hostnames or wildcard suffixes.
  Wildcards cover one or more labels below the suffix. A space publishes
  and withdraws its own ingress independently of deployment rollout.
- A cluster source has an explicit list of consuming spaces. A private
  source has one owner. The origin and owner are immutable. Input changes
  need the current definition. An existing version keeps its approval
  keys and definition pin. A source administrator needs separate authority
  to attach protected credentials. See [source approval](../../rust/crates/sources/README.md).
- A runnable image requires the manifest digest. A Nix build requires
  the full commit. A signature, when required, also covers the cluster,
  definition pin and canonical input. No claim is made about reproducible
  build output. A stopped draft can be incomplete.
- Scheduling, worker start (including cached starts) and credential release
  use observed live availability. Fetches must match the exact assignment,
  origin and current credential. Withdrawal cannot recall a disclosed token.
  An isolated worker cannot see a newer withdrawal.
- Prefer a current eligible placement, then the lowest eligible worker ID
  with capacity. This tie-break is a scheduler choice. Dedicated and
  stateless dynamic assignments must pass host eligibility, capacity and
  listener checks. A pending assignment identifies its limiting resource.
  A new host gets a new instance.
- Route by actual placements, including standby and draining instances.
  The source's pinned declaration and live destination policy apply to
  each instance. A peer can remain for another instance after one path
  is withdrawn. A withdrawal denies new connections once reconciled.
  Existing tracked flows are not explicitly terminated.

## Verification and remaining limits

On 29 December the Rust workspace passed 1,041 tests with 24 ignored.
All eight native scenarios and 475 frontend tests passed. The browser
build, Chromium flows below and host Go reconciler suite passed. A second
generation reproduced the same files. The specification checks matched
869 law identifiers and 21 permission families.

| Check | Evidence |
| --- | --- |
| Signed atomicity and replay | [Verifier cases](../../rust/crates/engine/src/integration/authority.rs) cover an intervening grant in B invalidating a write changing C, A and B but leaving an A-only approval valid. The refused block leaves every head unchanged. |
| Recovery | [Reopen and evidence](../../rust/crates/engine/src/integration/authorisation.rs) and [request windows](../../rust/crates/engine/src/integration/appender.rs) cover two changes inside a block, omitted facts, wrong anchors, duplicate requests and a previously unused root approval at exactly seven days. |
| Service accounts | [Permission tests](../../rust/crates/engine/src/integration/permissions/accounts.rs) check cross-space grants, withdrawal during a session and account changes on deployments. [Workload subscriptions](../../rust/crates/runtime/tests/runtime/members.rs) separate accounts with the same numeric ID. |
| Minimal delivery | The [scoped cursor test](../../rust/crates/runtime/tests/runtime/authorisation.rs) receives one fact, sees no update for four batches of 25 unrelated writes, then receives one changed fact. It rejects omission and replay, catches up from a new snapshot and withdraws the view on loss of permission. |
| Workloads | [Source](../../rust/crates/engine/src/sources.rs), [projection](../../rust/crates/projection/src/tests.rs) and [network](../../rust/reconciler/lib/network/placement_test.go) cases cover a shared private origin, assignment changes and withdrawal during rollout. |
| Clients | [Signed Chromium](../../testing-vms-rust/e2e/flows/signed-authority.spec.js) holds a passkey prompt open across another tab's grant change. The stale write is refused and succeeds after fresh review. [Self-hosted Chromium](../../testing-vms-rust/e2e/flows/self-hosted.spec.js) covers both custody suites, explicit delegated access, the served Python client, source pins and ingress. |

A local debug run with two spaces measured **243 bytes** for the encoded
anchor plus the selected head. This excludes records, the delta and wire
framing. Closing and reopening the small test database, including index
and commitment reconstruction, took about **18 ms** on the development
host. These are fixture observations. They do not predict production
latency or the frequency of conflicting approvals.

The filtered cursor is an in-process exercise in publishing and verifying
fact hashes. It adds no fifth wire subscription. The digest directory
costs 32 bytes per set before framing and reveals the count. The normal
four delivery modes retain their existing evidence requirements. Broader
projection completeness proofs and operational commitments remain open.

The portable and host suites use several fixtures. A single combined
multi-host failover and workload run, privileged packet tests and
production-scale measurements remain outstanding. The macOS host had no
running Docker daemon. The VM runner reprovisions existing Lima guests,
so those guests were left untouched.

## Refactor sprint

**Objective.** A fresh cluster can run the same authorisation and
workload scenario through the browser, client, leader, verifier,
standby, distributor and workers. They agree on accepted changes,
derived heads, retained state and the evidence actually available to
each participant.

The following milestones are the original review checklist. The
verification record above describes actual coverage.

### Release boundary

The baseline is `v0.0.667`. Amend the unreleased cluster protocol 30 and
block format 5 together. Use a fresh development cluster. An earlier
development snapshot or signature can be incompatible even if its
format number matches. Keep the historical readers, rewrite and
migration tools in place. A conversion from released clusters remains
outside this sprint. The tools refuse ambiguous ownership or missing
control evidence.

### 1. Fix the contract and write the examples first

- Inventory each entity's partition, owner, retention pins, redaction,
  permission family, derived authority fields and visibility. Trace every
  operation that can change a derived set, including system writes.
- Resolve the decisions above. Record the change rules in
  [§7](../../spec/index.html#authorisation-dependencies),
  [§10](../../spec/index.html#authorisation-state),
  [§12](../../spec/index.html#proposal-digest) and
  [Appendix F](../../spec/index.html#authorisation-commitments).
- Prepare a hand-checked history with expected IDs, required signatures,
  changed sets, sequence numbers, roots and negative cases. Include
  same-block writes and a handover. Separate current and proposed vectors.

**Exit.** A second implementation can determine which bytes the client
signs, which facts change and what every reader can verify.

### 2. Change the model and generated contracts together

- Finish the identity split and the [authorisation model](../../datamodel/materialised/authorisation.dm).
  Define scope references, evidence, checkpoint state, signed inputs,
  accepted events and any new version discriminators. Keep control IDs,
  singleton laws and retired tags consistent.
- Update the Bunait generators and consumers for entities, views, patches,
  redaction, law tables, mutation unions, operation IDs, exchange payloads
  and agent pages. Regenerate from one model revision. Retire stale active
  variants without altering historical fixtures.
- Trace generated changes into Rust, WASM, browser, Go reconciler contracts,
  test builders and offline documentation. Keep the tree buildable at
  each integration point.

**Exit.** Clean regeneration is reproducible. Old and new fixtures are
distinguished by the appropriate edition and round-trip correctly.

### 3. Replace permissions and implement authorisation history

- Replace the [grant index and evaluator](../../rust/crates/engine/src/permissions/)
  with shared scope-aware evaluation. Cover admin recovery, bootstrap,
  last-admin protection, templates, agents, service accounts, moves,
  approvals and viewer filtering. Check all targets against pre-write state.
- Derive the changed sets from staged effects. Have clients obtain and
  sign required heads. Recompute the required set during admission and
  replay. Reject omitted, duplicated, stale, wrong-scope and cross-branch
  references. Handle same-block conflicts, refused batches and retries.
- Update the browser and client signing paths, including passkeys, to show
  what changed before requesting another signature. Never automatically
  turn a failed approval into approval of materially different state.

**Exit.** Approve Alice and grant access to A and B atomically. A
concurrent grant in B invalidates a pending B grant edit but leaves an
A-only grant edit eligible. No rejected proposal consumes an ID or advances a head.

### 4. Commit, replay and recover the same state

- Integrate retained and derived commitments into the
  [engine](../../rust/crates/engine/src/), [block log](../../rust/crates/blocklog/),
  [materialised store](../../rust/crates/matstate/) and full verifier.
  Advance derived histories per write and seal results per block.
  Compare incremental updates with independent reconstruction. Rebuild
  **state** from retained inputs and **history heads** from authenticated
  history or a trusted checkpoint plus suffix.
- Implement evidence for checking individual authorisation sets and
  their changes. Verify scope identity, completeness at the stated head,
  continuity and intra-block ordering. Retain the redacted verifier's
  explicit limits.
- Restore verified local checkpoints, replay the suffix, reconstruct
  unexpired request identities and test branch replacement. Exercise
  counter-only types and future pruning inputs using fixtures without
  enabling finite retention.

**Exit.** Replaying from genesis and restoring at several block boundaries
give the same future results. A reader can authenticate C without workload
data and detect omission from an authenticated space set.

### 5. Finish operational policy and workload inputs

- Replace domain selectors with exclusive allocations. Apply ingress,
  source, service account, host feature and cross-space move laws in
  admission, staging, replay and visibility. Include retained source
  pins and credential dependencies in the retention review.
- Replace the general credential fetch with the assigned
  `SourceCredential` exchange. Integrate [source handling](../../rust/crates/sources/),
  release checks, cache behaviour and worker verification. Test exact
  origins and current availability at each decision.
- Implement dedicated and dynamic scheduling checks. Cover Pending,
  readiness, placement transition, listener conflicts and reassignment.
  Keep operator choices separate from the validity of recorded decisions.

**Exit.** Two spaces can use one approved private origin. Withdrawal
prevents new starts and credential release only in the affected space.
Unrelated applications and existing pins remain usable as specified.

### 6. Deliver scoped views and reconcile real placements

- Update the [projection engine](../../rust/crates/projection/src/),
  worker store, distributor and client subscriptions. Re-evaluate readers
  on authority changes alone. Support inter-space dependencies without
  disclosing entire foreign deployments. Check snapshot replacement,
  deltas, removals, reconnects and branch resets.
- Derive paths from the instance's declaration, live destination policy,
  assignments and peer identity. Apply per-instance enforcement and
  incremental route and peer changes in the [reconciler](../../rust/reconciler/lib/network/).
  Compare a locally derived view with an authorised supplier's result.
- Exercise a filtered authorisation subscription alongside current
  delivery. Measure bytes, records disclosed, invalidations and catch-up
  on a busy unrelated space. Keep the current evidence requirements for
  `Entities` until a separate lighter contract is adopted.

**Exit.** A deployment in B moves while two versions in A share a host.
Each keeps only its permitted paths. A withdrawal removes access without
a source deployment write. No unrelated worker gains a route or secret.

### 7. Integrate clients and exercise failover

- Complete [browser and WASM](../../frontend-rust/README.md), CLI,
  installer, workload client and agent flows for grants, recovery,
  membership, domain allocation, sources and connectivity. Review logged
  diagnostics and partial disclosures. Remove obsolete live APIs and
  placeholder authority paths.
- Run the matrix below through native, browser and real worker tests.
  Compare recovery paths, measure rejection rates during passkey delays,
  and record propagation costs for unrelated changes.
- Refresh the specification, conformance vectors, operational guidance
  and recorded gaps. Keep detailed network and machine mechanics in their
  companion documents. Review the complete diff from the release boundary.

**Exit.** Every in-scope case has executable evidence at the right layer.
Document any remaining limitations and unsupported upgrade paths.

## Acceptance scenarios

The [acceptance review](state-protocol-acceptance-review.md) records
the evidence for each scenario and the remaining integration work.

Use one shared fixture with Alice, two workers, an independently hosted
standby, a distributor and spaces A, B and C. Record what each reader
receives and what it can independently establish.

| Exercise | Required result |
| --- | --- |
| Two proposals with the same authority predecessor | First succeeds. Second fails even on a different grant in that set. A change confined to another set causes no such conflict. |
| Stale B reference in a write changing C, A and B | All effects fail. The next valid write uses the original counters, versions and heads. |
| Profile edit, capability report, key revocation and deployment edit | Only the credential revocation advances C. Changing a grant twice in one block advances the affected history twice. |
| Equal sequence numbers on divergent histories | A signature binding one predecessor cannot be replayed on the other. A missing withdrawal or substituted scope fails the proof check. |
| Recovery appointment and workload edit in one proposal | The appointment cannot supply missing permission for the edit. A separately accepted appointment can authorise a later write. |
| Control-only standby becomes leader | No synthetic worker is required. Preserve the control prefix, verify the boundary and reject a second write in the promotion block. Reconnect through direct and externally routed addresses. |
| Superseded deployment, lost receipt and stale reports | Rebuild all four modes, restore the accepted pin and status watermark, refresh before retry and reject attempts to rewind control. |
| Custody removal, stale transfer and skipped recipient rotations | Recheck current authority, refuse retired requests and pairs, permit direct rewrap to the latest recipient and recover with no available custodian. Exercise both suites. |
| Key release before and after a withdrawal | A holder behind the requester waits. A holder ahead applies current permission. Reject differing control heads, mismatched source pins and unrelated instances. |
| Default space, domains and privileged host features | No implicit cross-space access. Reject overlapping allocations and a mount without host eligibility. Access withdrawal removes stale viewer data. |
| Reassignment and permission withdrawal during rollout | Keep authorised return paths during drain. Prevent access leaking to a co-located version. Remove unnecessary routes and keep unrelated peer sessions. |
| Checkpoint plus suffix versus uninterrupted replay | Rebuild after dropping all caches. Agree on IDs, retries, authority heads, roots and the next accepted block. Verify the difference between recovery and full historical audit. |

### Verification during implementation

- Validate Bunait, rebuild the HTML and run the law and permission parity
  checks. Repeat [generation](../../rust/crates/protocol/README.md#regeneration)
  including the [entity](../../rust/crates/datamodel/generate_entities.py)
  and [law](../../rust/crates/datamodel/generate_laws.py) generators.
  A second generation must produce no further changes.
- Run targeted Rust tests at each milestone and the workspace suite from
  `rust/` before integration. Include the verifier, control, custody,
  migration, history rewrite and storage tests. Exercise malformed inputs
  alongside golden histories.
- Run the [browser build and tests](../../frontend-rust/README.md),
  Go reconciler tests on Linux and the [multi-VM cases](../../testing-vms-rust/README.md).
  Record platform requirements and any unrun cases.
- Compare full replay, filtered evidence and trusted projections at the
  same block. Measure proof size, root rebuild time, passkey retries,
  fan-out and unaffected subscribers before choosing optimisations.

## Later work

- A lighter operational subscription that omits unrelated history, full
  projection completeness proofs, space-specific operational commitments
  and finer distributor scoping. Keep scope filtering distinct from
  independent verification.
- Personal spaces, device identities and device access remain product
  goals needing a separate design. Test isolation against a busy personal
  space now. No decision yet mandates one space per user, a bridge, relay,
  service entity or a particular WireGuard termination model.
- Broader domain patterns, independent network address allocation,
  delayed activation of key rotations, cross-tenant TLS key reuse,
  desktop enrolment, independent freshness witnesses and stronger
  replication receipts.
- Finite retention, authenticated operational bootstrap without prior
  genesis verification and general third-party operator evidence.
  Keep the corresponding recovery tests and trust boundaries explicit.
