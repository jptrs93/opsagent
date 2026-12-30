# OpenDeploy state protocol specification next steps

Review of the [protocol draft](spec.md) for cluster protocol 30 and block
format 5, updated 29 December 2026. This is a working list of proposals. The
[specification](index.html) and [data model](../datamodel/README.md)
remain the sources of protocol requirements.

Keep the current chapter order, including Control sequence at §9. Keep the
generated catalogues in Appendices A–C. The best test of the next revision
is whether two implementers can determine the same outcome from the same
evidence without reading the engine.

**Main finding.** The draft usually describes a single successful write
well. The gaps appear when a rule changes with the operation, the reader's
evidence or the history a node has accepted. For example, the same worker
can have enough evidence to continue running a workload and too little
to release a secret.

| Start here | What to review |
| --- | --- |
| [Refactor sprint](../docs/future-work/state-protocol-refactor.md) | Consolidated decisions, implementation order and acceptance scenarios |
| [Work plan](#work-plan) | Five areas of follow-up work |
| [Entities and laws](#entities-and-laws) | Identity, deletion, references, repeated updates and law evaluation |
| [Writes, blocks and verification](#writes-blocks-and-verification) | Admission, order, consequences, receipts and replay |
| [Control, custody and participation](#control-custody-and-participation) | Authority, rotation, disconnection and reserved features |
| [Decisions](#decisions) | D1–D4 and D6–D10 settled for this edition |
| [Open design questions](#open-design-questions) | Review D5, resolve D11 and extend D12 to build outputs |
| [Suggested first pass](#suggested-first-pass) | Order of work and first conformance cases |

## Work plan

### 1. General rules

- [x] Review the chapters for universal rules, defaults, modelling patterns
  and special cases. See [proposed refinements](#proposed-refinements).
- [x] Establish permanent ID retirement across Core, Reported and Control
  and clarify how it applies to reappointment. See [D1](#decisions).
- [x] Separate protocol validity from local admission and diagnostic
  choices in [§5.4](index.html#refusals). See [D2](#decisions).
- [ ] Make the scope of each general rule explicit. Put exceptions with the
  entity, operation or edition that owns them and link to them from the rule.
- [ ] Resolve the [open design questions](#open-design-questions) before
  turning a current implementation choice into a general requirement.
- [ ] For each agreed change, update the owning declaration or prose,
  check the other representations and add a case that exercises the boundary.

### 2. Verification

- [x] Separate [retained state](index.html#retained-state) from derived
  commitments and define the [recovery guarantee](index.html#recovery-checkpoints).
- [ ] Compare genesis replay with checkpoint recovery followed by the
  same blocks. Include empty types, deleted records, counters and
  duplicate requests spanning the checkpoint. Before enabling pruning,
  cover a retained version whose immediate successor has been removed.
- [x] Specify the [commitment scheme](index.html#state-root-calculation)
  for retained records and derived authorisation sets. Defer operational
  commitments until the [scoped reader design](../docs/future-work/spaces-and-scoped-subscriptions.md#4-verification-and-the-state-root)
  identifies the evidence they need to provide.

- [ ] Make [§13](index.html#history-verification) usable on its own. For
  each verifier give its starting evidence, trusted inputs, checks in order,
  state carried forward, rejection conditions and guarantees.
- [x] Map participant roles to delivery modes and verification requirements
  in §§9.12 and 16.3. Scope completeness remains a supplier assumption.
- [ ] Walk one block through full and redacted replay. Include an omitted
  Reported write, a mixed write and a check only a full reader can perform.
  Explain separately what a control-only reader can establish.

### 3. Chapter balance

- [ ] Prioritise **state distribution**. Review snapshots, scope changes,
  removal, paired updates, cursors, gaps, restart, rebase and changes of
  role as one design. Trace a worker from enrolment through disconnection,
  a change of leader and safe resumption.
- [x] Limit [node obligations](index.html#node-obligations) to the state
  workers may rely on, pinned inputs, disconnection, eviction and reports.
  Track networking and reconciliation separately under D9.
- [ ] Shorten **signing authority and proofs** where §§11–12 repeat the
  operation registry or Appendix F. Keep the authority chain, reconstruction
  rule and verification obligations in the chapters.
- [ ] Add **custody diagrams** for a normal release and a recovery recipient
  change with no online custodian. Show who checks what, who holds each key,
  what is recorded and where Standard and TDH2a differ.
- [ ] Expand **compatibility and evolution** with the edition rules below.
  Expand **security considerations** around withheld decisions, divergent
  histories, compromised roles, loss of recovery material and limits of
  evidence. Link to the exact rule that addresses each risk.

### 4. Conformance

- [ ] Publish complete, machine-readable histories alongside the small
  [Appendix D vectors](index.html#test-vectors). Supply the independent
  trust input, edition, initial state, encoded inputs, expected intermediate
  heads, final state and the checks each reader can perform.
- [ ] Include genesis, ordinary writes with assigned IDs and consequences,
  control updates, handover, trust mode changes in both directions, and
  matching full and redacted histories. Compare control replay from a
  checkpoint with replay from genesis.
- [ ] Pair each valid case with a minimal invalid variant. Identify the first
  invalid position, violated rule, readers able to detect it and last accepted
  state. Keep live admission refusals separate from invalid stored histories.
  For requests with multiple faults, check that the refusal is applicable
  and nothing was applied. Allow different diagnostics.
- [ ] Run the corpus against the writer and available verifiers. Have a
  second reader implement one path from the published material alone and
  record every place they had to consult the implementation.

### 5. Editions and maintenance

- [ ] Bind each published edition to an immutable data model revision,
  protocol version, block format, operation and law registries, canonical
  encoding and conformance corpus. Keep prior editions available for replay.
- [ ] Reconcile [§18.1](index.html#editions), which uses the vectors to
  define representations, with [Appendix D](index.html#test-vectors),
  which calls them informative. Prefer normative rules and mandatory
  conformance cases derived from them, with illustrative examples labelled
  separately. Specify how to correct a conflicting vector.
- [ ] Define which changes require a new protocol version, block format,
  migration or editorial correction. Cover retired identifiers, unknown
  operations, lost evidence, trust pin changes and unsupported upgrades.
- [ ] On each change regenerate the HTML, compare law IDs and permission
  counts with Bunait, check anchors and registry coverage, and run the
  applicable histories. See the [build guide](README.md). A matching
  identifier count says nothing about agreement on a rule's meaning.

## Proposed refinements

These are findings from reading the draft against selected declarations,
writer, verifier and worker paths. They are recommendations for the next
edit. The links give evidence for the distinction in each case. Where a
choice could change accepted history, resolve it before editing the rule.

### How to state a rule

| Kind | Where it belongs | Example |
| --- | --- | --- |
| Invariant | Shared protocol chapter, with the actor and evidence needed to check it | A refused write changes no state. |
| Default | Shared chapter, with the permitted source of an exception | Leader-allocated IDs start at 1 unless the entity catalogue reserves a range. |
| Modelling pattern | Informative explanation or worked example | A status enum can express lifecycle transitions. |
| Special case | Owning type, operation or edition, referenced by the general rule | A reset advances a generation even when the body is identical. |

Separately ask **who can check it, and when?** A mandatory check at
admission may leave no evidence in a block. A redacted reader may see
only a commitment. A verifier missing an input should be able to identify
the precise claim it cannot establish.

### Entities and laws

1. **Resolved — deletion and identity reuse.** [§3.1](index.html#identity-versions-and-lifetime)
   gives each type control over deletion. [D1](#decisions) makes permanent
   ID retirement a shared invariant.
2. **Separate identity, existence and lifetime.** In [§§3.2–3.4](index.html#declarations)
   describe singleton, allocated and derived keys independently of when
   their records must exist. A singleton fixes its key. The [control
   rules](index.html#control-entities) separately require five singletons
   at genesis and prohibit their removal. Keep the proxy reservation in
   Appendix A. A reservation and a record created at genesis have different
   effects on lookup and replay.
3. **Explain the reference default.** [§3.3](index.html#references-and-version-pins)
   leaves readers to discover [the Core reference law](../datamodel/entities/core/references.dm).
   Name its write-time existence check, the target's separate deletion
   law and the lifetime of an exact version pin. Contrast an instance
   naming its deployment at creation with a historical reference after
   removal. A signed entitlement may still name a [deleted space](../datamodel/entities/core/space.dm).
4. **State which version an update compares with.** [§3.1](index.html#identity-versions-and-lifetime)
   says two updates based on the same version conflict. Keep that rule.
   Add the distinct case of consecutive updates within one write.
   In the [submission handlers](../rust/crates/engine/src/submission.rs),
   `Client.EntityWrites` rejects repeated targets. `Cluster.InstanceStatuses`
   allows consecutive status versions for the same instance.
   [ControlChanges.once](../datamodel/control/write.dm) restricts a decision
   to one change per target. Name the permitted cases in Appendix B.
5. **Define unchanged updates.** [Validation](../rust/crates/engine/src/validation.rs)
   normally rejects identical bodies. A [NixStoreGeneration](../datamodel/entities/core/nix_store_generation.dm)
   reset deliberately advances its version with the same body. Specify
   the comparison, its exceptions and the evidence a redacted verifier
   uses. Distinguish this from an accepted proposal left unchanged by
   the leader in §7.5.
6. **Give each law an evaluation point.** Expand [§5.3](index.html#evaluation)
   with a small table for request values, preceding permissions, adjacent
   versions, the resulting write and the completed block. The current
   summary groups all non-access laws together. A grant cannot authorise
   its own creation. A change can depend on an earlier accepted write in
   the same block. A required companion event can only be checked after
   its allowed position. Use the [block laws](../datamodel/block/block.dm)
   and the [engine's two validation passes](../rust/crates/engine/src/validation.rs)
   to check the table.

### Writes, blocks and verification

7. **Qualify the proposal rules.** [§7.5](index.html#from-proposal-to-accepted-write)
   describes a verifier reconstructing and checking an ordinary proof.
   Scope the instructions to writes carrying or requiring that proof.
   Cross-link [§11.4](index.html#signing-requirements) for connection-only
   admission, root and control evidence, genesis and leader-generated
   events. Use the login assertion as an example of evidence checked live
   and omitted from history. Distinguish the exchange's correlation ID,
   the operation it runs, the operation recorded in the event and any
   nested control operation.
8. **Specify reference resolution per operation.** In [§7.5.3](index.html#references-within-a-write)
   introduce placeholders as an opt-in facility. Ordinary entity batches
   cannot refer to a sibling create this way. Moves and admission allow
   specific fields. Control proposers assign final IDs before signing.
   Contrast a new sibling target with a pin to a new version of an
   existing target. See [engine examples](../rust/crates/engine/README.md#write-a-block).
9. **Separate acceptance, publication and acknowledgement.**
   [§7.8](index.html#acknowledgement) now distinguishes success, refusal
   and an unknown outcome. Clarify what a later write in the same block
   sees and what happens if a mandatory consequence fails before
   publication. See [commit behaviour](../rust/crates/engine/src/commit.rs).
10. **Distinguish mandatory effects from discretionary work.** In
    [§7.7](index.html#consequences) and Appendix B mark each effect as
    part of the same write, the immediately following write, another
    write in the same block or independently triggered work. An invitation
    use is consecutive. A [scheduling pass](../datamodel/wire/operation_ids.dm)
    can also follow a deadline or restart. Give each mandatory effect a
    condition, cardinality and ordering rule.
11. **Separate log order from time.** [§8.1](index.html#time-and-ordering)
    gives a block one time and each write a position. Use position for
    ordering authority changes and block time for lifetime checks.
    Show a revocation followed by a request at the same timestamp.
    [§7.6](index.html#replay-protection) now requires the complete
    unexpired window and refuses equality at an unverified boundary.
    Rerun [the restart cases](../rust/crates/engine/src/integration/appender.rs)
    when changing recovery or retention.

12. **Test the limits of an append-only history.** The
    [overview](index.html#anatomy-of-a-log) now distinguishes the
    operational suffix from the append-only control sequence. Test
    [rebase](index.html#resumption-and-live-updates) with two different
    blocks at the same position. A block number alone cannot identify
    a history. A valid prefix cannot establish freshness or uniqueness.
13. **Qualify statements about signatures and delivery.** Align
    [§2.4](index.html#trust-and-verification) with the conditional
    [seal requirement](index.html#block-seal). Specify which participants
    receive and independently check control history, starting at which
    pin. [Discovery](index.html#discovery-and-reconnection) now describes
    the signed public read and the member path. Browser sessions check the
    state against history from the session cluster ID. Check that the
    role table distinguishes this from an independently installed pin.
14. **Distinguish available evidence from checks performed.** Split the
    [§13.1 table](index.html#evidence-by-trust-mode) into admission duties,
    evidence retained and replay checks. A live release request has no
    event. A mixed write discloses its Reported mutations, while a
    Reported-only write can be omitted. Limit duplicate detection to
    disclosed requests for a redacted reader, as §13.3 already explains.

### Control, custody and participation

15. **Resolved — appointment identity.** [§9.2](index.html#principals-and-appointments)
    distinguishes amendment from revocation and reappointment. The
    [leader assignment](index.html#leadership-and-handover) remains a
    versioned singleton.
16. **Separate entitlement, acquisition and release.** Cross-link
    [§9.10](index.html#custody-entitlements) and [§14](index.html#secret-custody).
    For each action list the decision maker and evidence. Eligibility
    follows from control and authenticated scope. Transfer also requires
    live material and a valid request. Release requires requester and
    operational checks. A deleted space ends transfers while retained
    keys can still need recovery copies. A holdings report grants nothing.
17. **Name the event that makes each rotation effective.** Use a short
    table in [§14.4](index.html#key-epochs-and-rotation). Changing a recovery
    recipient immediately changes the rewrap target. A pending scope epoch
    blocks new encryption. A pending guard version leaves the established
    version in use. Give the rule for existing ciphertext separately.
18. **Scope connection and offline rules by role.** In [§§15–17](index.html#communication)
    distinguish a fresh viewer snapshot, a projection refresh and verified
    history resumption. Check that a cached worker view satisfies the current
    verification requirements and confers no independent authority to
    release keys. Track offline execution behaviour separately under D9.
19. **Label reserved features consistently.** In [§8.7](index.html#pruning),
    §11.4 and Appendices B, E and F, distinguish the edition's accepted
    inputs from numbers, laws and representations reserved for later use.
    Appendix E already distinguishes a canonical patch from an accepted
    block body. Apply the same clarity to [retention](../datamodel/materialised/retention.dm)
    and the reserved [asset deletion state](../datamodel/entities/core/asset_content.dm).

## Decisions

### D1. Can an entity be recreated under a deleted key?

**Settled for this edition.** No. A delete ends the lifetime of the
entity identified by its type and ID. No type can permit reuse of that
ID within the accepted history, regardless of how the key was assigned.
Other types may use the same number independently. This keeps historical references and version pins
unambiguous. Restoration or reuse would require a future protocol decision.

The [shared version check](../rust/crates/engine/src/writer.rs) and
[control mutation laws](../datamodel/control/mutation.dm) enforce this
rule. The [standby test](../rust/crates/control/src/tests/apply.rs)
rejects the old assignment ID and accepts a fresh one for the same principal.

- [ ] Include a conformance case where a Create or Clone targets a deleted
  ID. Require rejection at admission and replay, including after restart.
  Verify that the next valid creation still receives the next unused ID.

### D2. Which failures must independent implementations report identically?

**Settled for this edition.** Implementations must agree on protocol
validity given the same inputs and state. [§5.4](index.html#refusals)
allows any applicable refusal when several checks fail. The
[wire classes](../datamodel/wire/write.dm) retain their meanings,
including the [retry rules](index.html#failure-and-disconnection).
The [engine's first failure](../rust/crates/engine/README.md#refusals)
is one implementation choice. Local capacity limits do not affect replay.

- [ ] Audit the [remaining checks](../docs/future-work/rust-primary-remaining-work.md#refusal-detail).
  Give each validity check a basis in a law or operation rule. Identify
  local admission limits separately and remove unjustified checks.
  A dedicated error code for every check is unnecessary.
- [ ] Test a stale write with a separate invalid field. Either applicable
  refusal is acceptable. Verify that no state changes and that diagnostics
  disclose no information outside the caller's access.

### Acknowledgement and handover

**Settled for this edition.** An [acknowledgement](index.html#acknowledgement)
confirms a committed write in the current leader's history. Local
durability, replication requirements and any stronger promise to callers
belong to the installation. The [standby receipt](../rust/crates/engine/src/replica.rs)
is internal to the [replication implementation](../docs/future-work/primary-replication-and-acceptance-rule.md).
Revisit this if participants need interoperable evidence of durability.

Operators choose the handover point and prevent competing writers.
The protocol checks the [signed boundary](index.html#leadership-and-handover)
and preserves every control decision the member has accepted.

- [ ] Test a crash after durable append and before the caller receives a
  response under each implementation policy.
- [ ] Check that a member rejects a conflicting control decision across
  restart and that a matching control head alone cannot authorise a
  rewind. The [worker tests](../rust/crates/worker/src/tests.rs) cover
  these checks. Complete the [standby rebuild](../rust/crates/runtime/src/replication.rs) case.

### D3. How should participants interpret superseded operational history?

**Settled for this edition.** [Rebuild affected state](index.html#superseded-history)
and resume ordinary reconciliation. A worker needs no corrective write
from the leader. IDs, versions and replay protection apply within the
accepted history. An external effect such as a database migration may
require separate intervention.

**Case** — A acknowledges deployment v8 in block 1005. B resumes from
1004, where v7 was current. A worker running v8 reconciles back to v7
unless a later assignment on B says otherwise. If A held status 12 and
B holds 9, the next changed observation is version 10. Reports from
A's discarded history cannot establish what is running for B.

- [x] Test the worker store across a restart, two missed handovers,
  a reused instance ID and input version, and a handover at the local head.
- [ ] Exercise all four modes end to end, including an unchanged observation
  and a worker with running containers. A divergent durable standby still
  requires an explicit verified rebuild.
- [ ] Test that a client refreshes before retrying a superseded request.
  Cover a lost session grant and a lost revocation. Check that current
  membership and key bindings are enforced for issued certificates.
- [ ] Audit durable references outside the log, including logs, metrics,
  persistent volumes and external integrations, for ambiguous IDs after
  a fork. Preserve evidence separately from current assignments.

## Open design questions

Audit D5. Review [spaces, scoped subscriptions and independent verification](../docs/future-work/spaces-and-scoped-subscriptions.md)
when assessing D11 and future build evidence under D12.

### D4. Control freshness for release requests — settled for this edition

The signed release context binds the verified control head and observed
block number. A custodian checks the exact head, its progress through
that block and current authority independently. A stale requester on
the same head can succeed. Disagreement requires refresh and retry.
Withholding from both parties remains possible. This edition requires
neither a polling quorum nor a bound on block lag. Binding every
ordinary write to the control head remains deferred.

### D5. What verification qualifies a participant to act?

[§9.12](index.html#participant-verification-levels) and
[§16.3](index.html#history-modes) define the worker minimum and the four
delivery modes. All operational replay verifies from genesis under each
block's write trust policy. A checkpoint-only worker must obtain a genesis
pin before it can take custody. The local worker may rely on the leader's
engine. Revocation, role changes and a stricter local setting must take
effect before the participant acts on its view.

### D6. Delegated verification — settled for this edition

[Delegated projections](index.html#delegated-projections) use cluster-wide
appointments. A worker trusts its supplier for accuracy and completeness.
The root controls direct leader supply separately. Loss of the session
or a control change requires a fresh snapshot after verifying authority.
Routing confers no authority. A distributor receives the union of worker
scopes. Selective delivery, worker assignments and isolated trust groups
remain future work.

### D7. Recovery copies and pair retirement — settled for this edition

[Reconciliation](index.html#recovery-and-reconciliation) targets the current
recipient, skipping intermediate versions. Recovery copies remain until
explicit root retirement. Verifiers require a current copy for the same
material. The client also tests that it opens. A [custodian point](index.html#custodian-pairs)
cannot be reused for the same key, even after retirement and restart.
Preserve this information in any future checkpoint or pruning design.
See the [recovery](../rust/crates/engine/src/integration/recovery.rs) and
[pair tests](../rust/crates/engine/src/integration/custody.rs).

### D8. Lost leader recovery — settled for this edition

[Replacement from backup](../docs/future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader)
requires verified history, explicit operator acceptance of the head and
root approval. Fencing and freshness remain operator responsibilities.
A fresh identity, guard version and leader scope epoch let the cluster
continue. Earlier keys can return independently. Operations that need
them wait. [Tests](../rust/crates/node/tests/replacement.rs) cover a
restart during replacement and separate guard and custody unlocks.
[Planned handover](../rust/crates/node/README.md#planned-handover) still
requires the previous writer's retirement receipt.

### D9. Which obligations follow from accepting a view? — settled for this edition

The state protocol defines valid [assignments](index.html#assignments-and-pinned-inputs),
the meaning of [snapshots and deltas](index.html#node-projection) and what
[progress reports](index.html#observations-and-progress) confirm. A worker
can retain a view during disconnection subject to its verification
requirements. A scheduler can choose among valid assignments.

**Conformance case.** A worker disconnects with a pinned deployment.
During the outage the leader withdraws a publication and a permission.
Silence leaves the accepted view unchanged. At handoff the replacement
view omits both records and retains the deployment pin. Check that an
empty delta preserves existing entries, an empty replacement list clears
them and a failed application report never confirms success.

**Companion documents to write**

- [ ] Networking specification. Cover addressing, service lookup during
  rollout, cross-space permissions, port matching, ingress, certificates
  and the effect of withdrawal on established connections. Start with
  the [networking design](../user-docs/src/routes/design/networking/+page.svelte)
  and [implementation notes](../docs/engineering/networking.md).
- [ ] Reconciliation documentation. Cover offline operation and restart,
  missing or cached inputs, scheduling strategy, rollout, draining and
  cleanup. Trace the same outage through the [worker](../rust/crates/worker/README.md)
  and [drain behaviour](../docs/engineering/route-flips-and-instance-draining.md).

### D10. Retention and verification — settled for this edition

[Keep history and materialised versions indefinitely](index.html#pruning).
Finite retention and prune writes remain reserved. Physical storage of
logs, metrics, assets and backups has separate lifecycles. Snapshots may
accelerate local recovery. Independent operational verification starts
at genesis. A control checkpoint authenticates no operational prefix.

Before enabling [finite retention](../docs/future-work/areas-of-work.md#pruning-and-retention),
revisit audit versus rerun dependencies, hidden pins between partitions,
deletion markers, retired IDs, key history, asset cleanup, worker
re-registration and the evidence needed for verified snapshot bootstrap.

### D11. How do ID ranges and exhaustion interact with special operations?

Distinguish storage width from the usable range in this edition. Keep
`Deployment.id` as `u64` while reviewing narrower constraints on addresses,
references and consumers. [Network number reuse](../docs/future-work/spaces-and-scoped-subscriptions.md#identity-and-address-capacity)
remains deferred.

Check the legal ranges for allocated and derived IDs against the
[proposal placeholders](index.html#references-within-a-write) beginning
at `2^52`, the control ID width and the next-ID counters. Specify whether
placeholder interpretation is purely positional or a numeric range is
reserved. Define the last usable ID and the failure when a batch crosses
the limit. Keep the [local proxy convention](../rust/reconciler/lib/nodesoftware/specs.go)
until a separate compatibility decision removes it.

**Case** — Resolve a move that names an existing target near the placeholder
boundary and a sibling clone. A refused batch must consume no IDs.

### D12. Source inputs — settled for this edition

[Source definitions](index.html#source-definitions) pin an exact input
and verification policy. OCI inputs also bind a manifest digest. A Nix
approval attests to the repository input. Independent proof of the
resulting build remains open. See [signing examples](../rust/crates/sources/README.md).
Source availability and credentials are checked against current state.
Withdrawal takes effect once observed. It cannot recall a released token.

- [x] Exercise shared origin withdrawal, credential and signing key
  rotation, cached starts, stale assignments and independent release.
- [ ] Exercise the same withdrawal during a live multi-host rollout.
- [ ] Decide what evidence builders and source checkers can supply for
  an independently verified output.

### Authorisation and ownership follow-up

- [x] [Template bindings](index.html#grant-templates) follow live edits.
  Shared definitions advance C. Each local grant remains in one space.
- [x] Define [scope commitments](index.html#authorisation-commitments),
  exact predecessors, the state root calculation and a test vector.
- [x] Adopt the revised entity and operation registry in the generators,
  engine and clients. Exercise explicit recovery, disjoint allocations
  and two deployment versions sharing a worker.
- [ ] Evaluate a network subscription carrying scoped evidence. The
  [filtered cursor](../rust/crates/projection/src/authorisation.rs)
  currently operates within the publisher. The four existing modes keep
  their evidence requirements. Compare the cost of the full digest
  directory with more compact proofs on large clusters.
- [ ] Measure passkey conflicts and recovery cost on representative logs.
  A matching state at a block cannot establish completeness of a
  projection or freshness of the supplier's history.

## Suggested first pass

1. Audit the remaining validity checks while editing §§3–7. Test an
   unchanged reset, repeated statuses, a stale update and a refused batch.
   These cases expose the boundary between lifecycle, operation and
   admission rules.
2. Use D3 as a worked case for D4–D6 when revising §§13 and 16. Walk one history
   through a receipt, handover, reassignment and reconnect. Record what
   each participant can establish at each step.
3. Use that history for the first conformance fixture. Add D7–D9 failure
   variants next. Track D11 and D12 as separate design work with explicit
   edition boundaries.
