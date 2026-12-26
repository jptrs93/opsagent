# How well does the documentation define OpenDeploy?

Review of 16 December 2026. I compared the working tree, including changes
in progress on top of `59648afa`, with the Rust implementation. This is a
dated assessment. The [documentation map](../README.md) links to the
contracts and the [areas of work](areas-of-work.md) track delivery.

**The design is more settled than the documentation suggests.** A reader
can usually work out what a record means and how it travels. It is harder
to establish who was allowed to produce it, what else had to happen in
the same block, and what another implementation must check on replay.
Those are the gaps I would close first.

## What to keep

| Layer | Assessment |
| --- | --- |
| Domain model | The [shared vocabulary](../ubiquitous-language.md), [design principles](../design-principles.md) and [design articles](../../user-docs/src/routes/design/introduction/+page.svelte) already serve this purpose. Keep the distinctions between a principal and a session, a write and a block, a leader and a primary, and an assignment and an observation. Use those terms consistently in examples. |
| System specification | The [model](../../datamodel/README.md) goes well beyond record shapes. It covers laws, transitions, commitments, message order, projections and the [machine contract](../../datamodel/reconciliator_contract/contract.dm). Its prose is part of the contract. The biggest omission is the relationship between separate operations. |
| Architecture | The [implementation map](../architecture.md) is a good directory. The [runtime diagram](../engineering/rust-primary.html) explains thread ownership. Add one short walkthrough connecting those two views to the published block and the worker that acts on it. |
| Engineering and operations | The [appender](../engineering/block-log-appender.md), [asset transfer](../engineering/primary-asset-content.md) and [route withdrawal](../engineering/route-flips-and-instance-draining.md) notes explain failure cases well. Some of those guarantees are discoverable only there. |
| Plans and evidence | The [documentation conventions](../documentation.md) already give each rule a home. The main maintenance problem is that a proposal, a dated review and the current contract can each sound like the latest decision. |

I would keep this structure. A second domain specification or a new
general-purpose language for operator effects would add another place
for the same rule to drift.

## Where I would draw the line between settled and open

| Area | Treat as settled | Remaining work or decision |
| --- | --- | --- |
| Writes and operators | Each tenant serialises writes. Validation sees the proposed operation. A rejected operation leaves earlier accepted work intact. Immediate consequences run after the whole operation. Timed work enters through an engine wake. Replay applies the recorded decisions. | State which consequences are mandatory, who authors them and when a later operation can see them. See [engine behaviour](../engineering/state-engine-iteration.md) and [submission](../../rust/crates/engine/src/submission.rs). |
| Durability and retention | The written log is authoritative. MatDB can catch up. Each tenant seals independently and the appender can sync several tenants together. Publication waits for the configured durability condition. All five retention classes launch as `Forever`. | [Sparse storage of heads](event-log-storage.md#sparse-stream-heads) every ten tenant blocks is a planned physical optimisation. Logical seals still commit to both branch heads and the global write position. Checkpoint trust, reader coordination during compaction and eventual pruning remain separate work. |
| Access and disclosure | The engine enforces access. Viewer scope, worker assignments and the unredacted partition answer different questions. A grant change can withdraw visibility without mutating the resource. | Tie [access laws](../../datamodel/entities/core/authz.dm) to read, write, subscription withdrawal and delegated cases. Specify what a verifier can establish from the disclosed fields. |
| Identity | Read sessions belong in reported. Permanent credentials and temporary signing authority belong in core. The primary checks the live session. A core verifier checks the delegation and its bounds. A user signing key expires no later than its session. | The opt-in browser path now covers signed administrator creation, passkey sign-in, first-write activation and explicit revocation. It also supports [signed user invitations and recovery](../engineering/signed-core.md#copies-approval-and-recovery). A change of the root signers is a control decision in both modes. Legacy rollout remains open. |
| Control and replication | A control decision in core identifies the leader and standbys and selects an exact predecessor on handover. A configured host can replicate and require a durable receipt. The self-hosted default runs one leader with local durability. | Automatic promotion, fencing other copies, resolving conflicting decisions and rebuilding a discarded tail remain open. A valid predecessor alone cannot establish freshness. See [failover](primary-replication-and-acceptance-rule.md). |
| Secret custody | A space create reserves a pending epoch. After publication a custodian requests material. Establishment records both contributions. Standard and TDH2a share that lifecycle. A custody entitlement in control states who may hold the keys of a scope. A standby acquires control material by role. | The leader of a [self-hosted cluster](../engineering/secrets.md) also holds the first custodian's material. Keep that trust boundary explicit. Independent provisioning, freshness and authorisation of releases need further work. |
| Workloads and networking | The [Rust worker](../../rust/crates/worker/README.md) drives the [Go machine reconciler](../engineering/engine.md). The present scheduler uses ordinal zero and fixed placement. Pinned inputs and deterministic address variables are deliberate. | Keep [replicas, remote ingress and balancing](../engineering/networking.md#planned-workload-networking) clearly marked as future capabilities. Preserve the current placement restrictions until those designs change. |
| Assets, logs and metrics | Asset bytes and their committed references have separate lifetimes. Workload logs and metrics originate locally. Archive and asset stores can be configured independently of log backup. | Describe recovery coverage per store. [Unclaimed content collection](asset-content-deletion-and-bucket-usage.md), moving existing copies and [host integration](areas-of-work.md#settings-the-host-and-the-stores) remain incomplete. |
| Resource management | Admission limits belong outside replay. Asset bytes have separate limits. | [Resource limits](runtime-resource-limits.md) distinguishes the agreed goal from proposals for returning credit. Keep that choice open until the request lifetimes and queue bounds are covered. |

## Highest priority findings

### 1. Make the consequences of a write part of the specification

**Registry completed after review.** The [operation registry](../../datamodel/wire/operation_ids.dm)
now assigns all 20 system tags, including the two reserved for retention.
Rust [generates the IDs](../../rust/crates/datamodel/generate_operations.py)
from the model. Private calls remain local. The next step is to check
which effects an independent reader can require or reject using the
[available evidence](entity-partitions-and-write-acceptance.md#machine-and-primary-operations).

**Asset upload illustrates the distinction.** The [upload law](../../datamodel/protocols/client/assets.dm)
now agrees with the [engine](../../rust/crates/engine/src/assets.rs).
The leader authors registration. The uploading session owns the claim.

1. The uploader obtains a ticket. HTTP success confirms storage of bytes.
2. The primary rechecks the uploading session, access and settings. It
   records unclaimed content bound to that session. The exchange returns
   `Stored` after commit. Failure before registration can leave orphan bytes.
3. The same session may claim the content in a separate authorised asset
   write before expiry. A refusal leaves the claim available until expiry.
4. The asset change and the primary's attachment event commit in one
   block. A second claim must fail, including within the same batch.

This separates the rights of the caller, the author of the log entry and
the point where the client can rely on each result. Apply the same test
to invite use, key minting, session revocation and instance scheduling.

### 2. Give signed writes one reproducible definition

The [acceptance draft](entity-partitions-and-write-acceptance.md#signature-input),
[signed replay guide](../engineering/signed-core.md) and
[Rust challenge](../../rust/crates/datamodel/src/authority.rs) have converged
on numeric session handles and restoration of the authored proposal.
I independently recomputed the mutation and challenge digests in the
[delete example](entity-partitions-and-write-acceptance.md#encoding-example).
Both match.

The [specification](../../spec/index.html#write-proofs) now defines the
v2 proposal digest, native P-256 signing, complete and compact WebAuthn
assertions and the canonical proof committed by the event hash.
[ProposedWrite](../../datamodel/protocols/common.dm) carries the nonce.
[WriteProof](../../datamodel/wire/authority.dm) carries the signature
and method-specific evidence.

Add examples of a zero-ID create, an allowed positional reference in a
move, the corresponding refusal in ordinary entity writes, a retained
private field, a guard seal and user approval. Check the same examples
in the client, primary and independent verifier.

The [replay rule](../../spec/index.html#replay-protection) rejects a
duplicate without returning a receipt. [Rust admission](../../rust/crates/engine/src/verifier/admission.rs)
restores the live request window from history. A bare checkpoint requires
newer author times until recovery restores the window. Clients must check
the outcome after a lost reply.

### 3. Conflicting claims

Items 1–8 and 10–12 are resolved. Item 9 remains open.
The numbers are stable so earlier discussions still refer to the same claims.

| # | Claim to revisit | What the evidence supports |
| --- | --- | --- |
| 1 | **Resolved.** The [block spec](../../datamodel/block/block.dm) previously required signing assigned IDs. | [ProposedWrite](../../datamodel/protocols/common.dm) and [Rust](../../rust/crates/datamodel/src/authority.rs) use zero for leader-allocated IDs and restore the proposal on replay. Only [operations that allow them](../../datamodel/protocols/client/writes.dm) accept positional references. |
| 2 | **Resolved.** [Cluster state](../../user-docs/src/routes/design/cluster-state/+page.svelte) grouped all sessions in core. | [User](../../datamodel/entities/reported/user_session.dm) and [agent](../../datamodel/entities/reported/agent_session.dm) read sessions live in reported. [Instance sessions](../../datamodel/entities/core/instance_session.dm) and signing keys live in core. [Replay](../../rust/crates/engine/src/verifier/authority/sessions.rs) can check the delegation without reading bearer records. |
| 3 | **Resolved.** The [model introduction](../../datamodel/README.md#sessions-and-signing-authority) previously directed readers to a superseded unlock-slot proposal. | The model defines [UserKey](../../datamodel/entities/core/user_key.dm), [UserSigningKey](../../datamodel/entities/core/user_signing_key.dm) and [AgentSigningKey](../../datamodel/entities/core/agent_signing_key.dm) in core. The obsolete proposed UserKey was removed. |
| 4 | **Resolved.** The [glossary](../ubiquitous-language.md#redacted-verification) and cluster-state article described verification as planned. | The [projection builder](../../rust/crates/projection/README.md#local-worker-projection) checks supplied versions against commitments. [Authenticated replay](../engineering/signed-core.md) checks supported signatures and visible permissions when enabled. Freshness and completeness of consequences remain separate questions. |
| 5 | **Resolved.** The [implementation map](../architecture.md) and [cluster state](../../user-docs/src/routes/design/cluster-state/+page.svelte) described replication as future work. | The [runtime](../../rust/crates/runtime/src/replication.rs) supports host-configured standbys and [coordinated handovers](../../rust/crates/runtime/tests/runtime/handover.rs). The default is one leader with local durability. Automatic failover and fencing remain open. |
| 6 | **Resolved.** The [member subscription list](../../user-docs/src/routes/design/cluster-state/+page.svelte) omitted Entities as a standalone choice. | An eligible worker can request Entities through `NodeHello.entities` on [Connect](../../datamodel/README.md#member-history) and [derive its projection locally](../../rust/crates/projection/README.md#local-worker-projection) with or without authenticated replay. |
| 7 | **Resolved.** [Engine iteration](../engineering/state-engine-iteration.md) described the drain restriction as a configured-primary check. | [Node validation](../../rust/crates/engine/src/validation.rs) checks a node write against the control state. The node of the leader or of a standby stays `MemberActive`. |
| 8 | **Resolved.** [Values and assets](../../user-docs/src/routes/design/values-and-assets/+page.svelte) said that admission assigns each member custody of all spaces and the ingress scope. | Approving a node gives it no [custody entitlement](../../spec/index.html#custody-entitlements). The root or a holder of `ManageCustodyEntitlements` gives a principal its entitlement. A standby receives control material without becoming a custodian. |
| 9 | The [custody plan](secret-keys-shares-and-guard.md) describes standby provisioning as implemented and later lists the transfer of control material as outstanding. | The [transfer](../../datamodel/protocols/cluster/primary.dm) exists and [handover tests](../../rust/crates/runtime/tests/runtime/handover.rs) exercise both suites. Keep remaining host orchestration and recovery work separate. |
| 10 | **Resolved.** The protocol guide said that private calls could log their runtime IDs. | The [registry](../../datamodel/wire/operation_ids.dm) and [protocol guide](../engineering/primary-protocol.md#operation-id-allocation) now distinguish local calls from durable external and system operations. |
| 11 | **Resolved.** The block prose attributed all of genesis to the root. | [Founding control](../../rust/crates/engine/src/control.rs), bootstrap access and initial settings use the root identity. The [leader](../../rust/crates/engine/src/cluster.rs) also authors events in the same block. |
| 12 | **Resolved.** The upload law attributed content registration to the caller. | The [upload law](../../datamodel/protocols/client/assets.dm) now distinguishes leader registration from ownership of the claim by the uploading session. |

## How I would organise the next pass

1. **Correct the remaining claims above first.** Mark availability at
   the claim itself. A feature can be agreed, implemented behind a host
   option and absent from the self-hosted workflow at the same time.
2. **Write one cross-system example in the implementation map.** Follow a
   deployment replacement from the incoming request through validation,
   scheduling, log sync, publication, worker application and eventual
   retirement. Show where rejection ends the request and what restart
   reconstructs. Link to the existing articles for the rules.
3. **Promote the observable guarantees into the model.** For example,
   [NetworkProgress](../../datamodel/protocols/cluster/connection.dm)
   distinguishes persisted and applied progress. The [instance graph](../../datamodel/entities/core/instance.dm)
   alone cannot tell a reader when an old instance can stop. Specify which
   sessions must have applied a route withdrawal, how disconnect and the
   deadline release the wait, and the earliest block that can retire it.
   Leave the [wait-set implementation](../../rust/crates/runtime/src/drains.rs)
   in engineering.
4. **Use the existing operation and law listings as a review checklist.**
   For each important flow link its contract to an accepting example, a
   refusal and the relevant replay, reconnect or failure test. Start with
   authority, asset claims and custody. Record untested behaviour in the
   [Rust gaps](rust-primary-remaining-work.md). Keep unresolved product
   choices in [product questions](product-questions.md).
5. **Retire discussions after extraction.** Keep measured evidence such
   as the [small-chunk investigation](state-file-small-chunks.md) dated
   and link to [current storage behaviour](../engineering/refining-the-engine.md).
   Preserve the time frame of the [pre-partition review](redacted-verification-inputs.md).
   Move completed work out of sprint proposals.

A useful completion test is whether two readers can independently predict
the same receipt, durable events, permitted disclosures and recovery
outcome for a request that fails halfway through.

## Review coverage

The Bunait tool accepted 94 model files in 10 modules with 701 definitions,
including the proposal module. It listed 63 client and 24 cluster
operations. All 132 access entries were prose, 129 outside proposals.
Syntax validation cannot establish that each path enforces those rules.

The formatting check flagged ten model files. A scan of relative Markdown
links found three stale session references in [authentication](../engineering/auth.md)
and the pre-partition review. These are maintenance findings. This review
sampled implementation paths and test sources. It did not run the Rust or
VM suites or certify every operation against every law.
