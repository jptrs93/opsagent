# OpenDeploy system specification

The `.dm` files use the Bunait Data Specification Language. They describe
the system precisely enough for people and AI assistants to design changes
and audit implementations against the same contract. Start at
[model.root](model.root) for namespaces and imports.

Read [Project Ubiquitous Language Definitions](../docs/ubiquitous-language.md)
alongside the declarations. The [architecture](../docs/architecture.md)
locates each contract in the system and the [design principles](../docs/design-principles.md)
explain the choices behind it. See the [documentation map](../docs/README.md)
for implementation guides.

Bunait checks the model and exposes it through `bunait inspect`.
OpenDeploy defines its own [canonical encoding](../spec/index.html#canonical-encoding)
and uses project-specific generators, including [Go law tables](laws_generate.sh),
[Rust entity records](../rust/crates/datamodel/generate_entities.py), [Rust operation unions and IDs](../rust/crates/datamodel/generate_operations.py),
[Rust law constants](../rust/crates/datamodel/generate_laws.py), the [protocol catalog](../rust/crates/protocol/generate.py)
and the [pages an agent reads](../rust/crates/agent-pages/README.md).

The [Rust implementation map](../docs/architecture.md) links contracts to code.
See [implementation gaps](../docs/future-work/rust-primary-remaining-work.md) for the limits of the Rust implementation.
[Areas of work](../docs/future-work/areas-of-work.md) records the baseline
for changes deferred to a dedicated sprint.

## Modules

[model.root](model.root) lists eleven modules. Each is a namespace of
its own and reaches the types of another through an import.

| Module | Declares |
| --- | --- |
| [block](block/) | The block, its write events and its seal |
| [entities/core](entities/core/) | The core entities, including the control sequence as `ControlWrite` |
| [entities/reported](entities/reported/) | The reported entities: read sessions, statuses and chunk records |
| [control](control/) | The entities, mutations, materialised state and checkpoint of the control sequence |
| [materialised](materialised/) | Minimum materialised state, write metadata and retention |
| [wire](wire/) | Frames, proofs, the operation registry and the control sequence as a reader receives it |
| [protocols](protocols/) | The client and cluster operations |
| [projections](projections/) | The viewer and node projection trees |
| [storage](storage/) | The state file and the chunk table |
| [reconciliator_contract](reconciliator_contract/) | The contract between the node core and the machine reconciler |
| [proposed](proposed/) | Proposals that are not decided |

`control` imports nothing, so a reader of the control sequence needs no
operational type. No other module imports `proposed` and no generator
reads it.

A root declared `[singleton]` has no key and at most one instance. Core
has two, `SystemConfig` and `ControlWrite`. Control has five:
`RootSigning`, `LeaderAssignment`, `RecoveryPolicy`, `VerificationPolicy`
and `ClusterIdentity`. [SystemConfig](entities/core/system_config.dm)
keeps `id` as an ordinary field that is always 1, so its stored bytes
stay the same.

The roots of `entities/core` and `entities/reported` share one series of
root numbers. Numbers 12, 13, 20, 21, 34, 39 and 42 are retired and neither module
uses one again. `control` numbers its roots from 1001. An entity type
number therefore names one type across the three modules, and control
entities can share a store or a stream with the others. The number of a
control entity type is part of every signed decision.

Each type's laws determine whether an entity may be deleted. The
[entity lifetime rules](../spec/index.html#identity-versions-and-lifetime)
permanently retire a deleted entity's ID within its type, including
when the ID is derived from another entity's key.

## Ownership and authorisation

The [ownership rules](../spec/index.html#entity-ownership) assign one
owner to each entity for its lifetime. [Grants](entities/core/authz_grant.dm)
and [grant templates](entities/core/authz_grant_template.dm) use distinct
cluster and space permission families. [Authorisation state](../spec/index.html#authorisation-state)
is derived from ordinary writes. Space selectors on infrastructure
policies do not change their owner.

[Service accounts](entities/core/service_account.dm) have independent ID
spaces. A deployment and its instance session carry the same typed
`ServiceAccountRef`. A space account is local to one space. A cluster
account can be selected by cluster grants and by individual space grants.

Bindings follow the current template. Changing a shared space template
advances cluster authorisation alone. See the [commitment inputs](../spec/index.html#authorisation-commitments)
and [signed predecessor rule](../spec/index.html#authorisation-dependencies).
Deployments instead pin a [source definition](entities/core/source.dm)
for [input verification](../spec/index.html#source-definitions). Current
availability and credential release remain separate checks.

## Reading choices

In [authz.dm](entities/core/authz.dm), `effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }` selects a payload. The longer `kind` union puts each alternative on its own line. A short enum such as `enum NetworkingMode { Virtual@1 | Host@2 }` selects a case by number.

In [deployment.dm](entities/core/deployment.dm), `env_vars` is a map with a separate `oneof` choice per key. In `type AddressEnv@C8 { … }@5`, `@C8` identifies the declaration in the module and `@5` selects it in this union. In Bunait view mode, expanding a reference reveals its declaration tag and body. The alternative tag follows the complete payload.

Use a Bunait build with `oneof`, `annotation_keywords` and `[singleton]` support. Run `bunait fmt --write <path>` to convert older declarations and `bunait check datamodel` to validate the workspace.

## Account documents

A [User](entities/core/user.dm) holds the status, invitation reference
and WebAuthn handle. Its [UserProfile](entities/core/user_profile.dm)
holds the name and email. Create the pair in order in one write with
the same ID. A rename advances only the profile version. Approval and
recovery can update the account status independently. Each permanent [UserKey](entities/core/user_key.dm)
belongs to one user and has its own version and status. WebAuthn ES256
passkeys, native P-256 keys and external Ed25519 keys can authenticate
the owner and endorse writes. See [accounts and recovery](../spec/index.html#accounts-and-recovery).

## Proposals and stored events

A [`ProposedWrite`](protocols/common.dm) contains ordered
`ProposedMutation` entries and a `ProposalHeader` with the full operation
ID. Check this ID against the action permitted by the exchange, even
for unsigned proposals. Copy all six fields into `EventHeader`. Only
events generated without a proposal may omit the nonce.

Derive the [signing context](../spec/index.html#signing-context) from
the preceding state and the effects of the write. The optional
`ProposedWrite.signing_context_hint` helps diagnose stale submissions.
Discard it when recording the event.

The leader records one [`WriteEvent`](block/block.dm) with all its
`StoredMutation` entries in order. The seal records the last global
write number. The core and reported branches each have a history hash
and a state root. A mixed write contributes the same global position
and complete event hash to both histories. Each entity contributes to
the state root for its own partition.

Both mutation types use `MutationHeader` and `MutationBody`. For a
leader-allocated create or clone the proposal has zero in
`header.entity_id` and in the entity's key. The stored mutation has
the assigned ID in both places. The leader also resolves references
to earlier mutations. A verifier checks these changes and
[reconstructs the proposal](../spec/index.html#from-proposal-to-accepted-write)
to verify the author's proof.

### Block encoding

`StoredMutation` describes the logical change. A block encodes each
such change as [`EncodedMutation`](block/block.dm). A delete has only
`header@1`. Every other mutation also has `full@2`, containing the
[complete body](../spec/index.html#mutation-body-encoding).
Block format 5 reserves tag 3 and rejects it on input.

The [canonical patch encoding](../spec/index.html#canonical-entity-patches)
describes the difference between two complete entity encodings. Its
first intended use is storing updates in Reported-only writes. It
does not change proposals, the logical state transition or any hash
or signature input. This edition neither writes nor accepts patches
in blocks.

## Field partitions

[model.root](model.root) declares `annotation_keywords redact unredact`.
Bunait preserves project-defined flags on fields. OpenDeploy gives these
two flags their meaning. At a core or reported entity root every field
starts unredacted. A field marked `[redact]` moves its branch to the
redacted record. Inside that branch `[unredact]` restores a field to
the unredacted record. The nearest annotation wins. For example, see
the container and its resource requests in [Deployment](entities/core/deployment.dm).

The [generator](../rust/crates/datamodel/generate_partitions.py) rejects
conflicting flags, an `unredact` without a redacted ancestor, and splits
within lists, arrays or maps. Both records keep the original field tags
and nesting. When an optional record or union spans both sides they
carry matching presence or variant. A full block retains both partitions
of each split payload. [Appendix E](../spec/index.html#mutation-body-encoding)
defines how proposals and full blocks encode that payload.

## Redacted core frames

For [redacted delivery](../spec/index.html#redacted-core-frames), the
sender derives a [`CoreMutation`](wire/core_stream.dm) from every
mutation in a write affecting core, including the reported mutations
of a mixed write. It copies the resolved header and supplies the following
fields. Tag 2 is unused.

| Mutation | `unredacted` (tag 3) | `commitments` (tag 4) |
| --- | --- | --- |
| Unsplit | Complete encoded record | Empty list |
| Split | Encoded unredacted partition, even if empty | SHA-256 of the redacted partition, even if empty, followed by any custody digests in order |
| Delete | Absent | Empty list |

Full and redacted readers derive the same
[body commitment](../spec/index.html#mutation-body-commitments).
This partition does not grant viewer access. Review every new field
for disclosure since it inherits its parent's partition.

## Rust entity records

The Rust engine works directly on the two fields of a split root, for
example `Deployment.unredacted.dependencies`. Unsplit roots keep their
ordinary encoding. The generated `LogicalDeployment` is a construction and
presentation type. Conversion into the native record splits each branch.
Decoding and conversion back to a logical value reject mismatched option
presence or union variants. A function using only visible data can take
`partitions::unredacted::Deployment` or a narrower type directly.

The same declarations generate [typed views](../rust/crates/datamodel/src/views.rs)
over canonical bytes. For example, `DeploymentView::validate(bytes)`
checks a complete external value and returns a borrowing view.
`view.unredacted().space_id()` then reads the space without constructing
an owned deployment. The engine indexes trusted, committed bytes directly
for `latest_view`, `version_view` and `history_view`. A split root indexes
the immediate fields of both partitions. Deeper records are indexed
on access. A caller that needs ownership can materialise a selected
record with `to_owned_record()`.
The [implementation notes](../docs/engineering/encoded-entity-views.md)
describe validation, edits, buffer ownership and measurements.

[Deployment](entities/core/deployment.dm) declares exact pins for secrets,
plain values and assets, plus separate lists for peer addresses and volume
targets. A peer address carries its checked space ID so a worker can still
derive it from a historical configuration. The browser expands the indexes
for editing and rebuilds them in canonical first-use order on submission.
The [validation rules](../rust/crates/datamodel/src/dependencies.rs)
reject unused, duplicate, missing or misordered slots. Moves replace the
reference in place. The hidden environment digest stays unchanged.

A pin always refers to content. [SecretPlacement](entities/core/secret_placement.dm),
[PlainValuePlacement](entities/core/plain_value_placement.dm) and
[AssetPlacement](entities/core/asset_placement.dm) share their resource's
ID and scope. Each has its own version for the name and folder. See
[file placement](../spec/index.html#file-placement) for the atomic creation,
move and deletion rules. Internal secrets have a fixed purpose and no path.

From the repository root, regenerate the Rust records, views, patch schema,
operation unions, law constants, protocol catalog, agent pages and
[role and field inventory](../docs/future-work/entity-redaction-report.html)
with the same Bunait build. The law generator takes the path of that build.

```sh
BUNAIT=../bunait-dsl/target/debug/bunait
"$BUNAIT" check datamodel
"$BUNAIT" inspect datamodel | python3 -B rust/crates/datamodel/generate_entities.py
"$BUNAIT" inspect datamodel | python3 -B rust/crates/datamodel/generate_operations.py
python3 -B rust/crates/datamodel/generate_laws.py "$BUNAIT"
"$BUNAIT" inspect datamodel | python3 -B rust/crates/protocol/generate.py
"$BUNAIT" inspect datamodel | python3 -B rust/crates/agent-pages/generate.py
"$BUNAIT" inspect datamodel | python3 -B rust/crates/datamodel/generate_redaction_report.py
```

## What must survive

Use the [minimum materialised state test](../docs/ubiquitous-language.md#minimum-materialised-state)
when reviewing a change to storage or recovery. Check the
[required inputs](materialised/min_materialised_state.dm) separately
from the [hash scheme](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
and the [MatDB encoding](storage/state_content.dm). A change to
[projection paths](projections/) alone must leave the roots unchanged.

### Retention and pruning

[SystemConfig](entities/core/system_config.dm) records the effective
retention policy in both hosting modes. Age determines eligibility.
Only a [System.Prune block](block/block.dm) removes versions from
minimum materialised state. The leader signs a single event with
no entity mutations. Replay applies the [retention rules](materialised/retention.dm)
once across both partitions. The block number identifies the prune.
Snapshots and log compaction have independent schedules. No prune
removes a version of [ControlWrite](entities/core/control_write.dm).

## Control and failover

The [control sequence](entities/core/control_write.dm) lives in core as
one singleton, `ControlWrite`. Each version is one accepted decision, and
the version is `control_seq`. A decision holds ordered
[control mutations](control/mutation.dm) over the eleven entity types of the
[control state](control/state.dm): principals, root signing, grants, the
leader assignment, standby and distributor assignments, custody
entitlements, wrapping recipients, the recovery policy, the verification
policy and the cluster identity. Every decision states the operation
[`Control.EntityWrites`](control/write.dm), which permits any valid
combination of these mutations. The control head commits to the preceding
head, the sequence number, the changes and the resulting state. The head
at sequence 1 is the cluster ID. The [terms](../docs/ubiquitous-language.md#control)
define each of these, and the [specification](../spec/index.html#control-sequence)
gives the rules.

The preceding state governs each decision. The root threshold of
`RootSigning` can authorise any valid decision. A principal with a
[`ControlGrant`](control/policy.dm) can authorise what its permissions
cover with one signature: promote a standby, manage standbys, manage
distributors or manage custody entitlements. Any principal can also sign
a decision that changes only its own TLS pin. A change of root signing
needs the threshold of the resulting signers. An assignment or an
entitlement alone gives no power over control.

The leader applies a decision through `System.ApplyControl` as the first
write of a [block](block/block.dm). The same write holds the operational
effects listed in the `control_effects` laws. The write admits and
evicts nodes, reserves key epochs and a guard version, retires pairs,
retires temporary write authority and updates participant keys.
The version of `LeaderAssignment` is the leadership epoch, and
`Block.epoch` states it. A change of leader or of the leader's signing key opens
the next epoch and is the only write in its first block. The update states
`resume_from`, the last block of the preceding epoch.

A [node](entities/core/node.dm) and a control principal share a participant
identity when the active or draining node has the principal's signing key.
The link is derived. Shared transport pins must agree. The leader and
standbys host the secret guard. They and custodians can each participate
without a node. The node states workload
participation as `capabilities.containers` alone. A control-only admission
creates no worker, grant or entitlement. Names and addresses do not
identify signers.

A standby receives full history and takes over through a decision that
updates the leader assignment. See [planned handover](../rust/crates/node/README.md#planned-handover). The [replication notes](../docs/future-work/primary-replication-and-acceptance-rule.md#rust-implementation)
state what the host supplies. There is no automatic election.

## Sessions and signing authority

Keys, sessions and links declare their own status enums and legal
transitions. A write changes the status. Read the transition time from
the [acceptance metadata](materialised/write_metadata.dm) of the version
that introduced it. Deadlines such as `expires_at` still belong to the
entity. Passing a deadline requires no write.

[UserSession](entities/reported/user_session.dm) and
[AgentSession](entities/reported/agent_session.dm) are reported records of
read access. A user signs in before authorising any temporary key.
[InstanceSession](entities/core/instance_session.dm) lives in core and
binds a workload key to the instance and service account.

Core records the permanent [UserKey](entities/core/user_key.dm), the
temporary [UserSigningKey](entities/core/user_signing_key.dm) it authorises
and any approved [AgentSigningKey](entities/core/agent_signing_key.dm).
User and agent proposals identify the caller by author kind and user ID.
Only the leader checks the live connection. A core verifier checks signing
authority without reading a reported session.

Each [agent invitation](entities/core/agent_session_invite.dm) sets the
shared expiry and request budget. The holder of a registered copy signs
the [request](protocols/client/agents.dm) for a fresh agent key.
Agent approval and collection each propose one signed key mutation. The leader
advances the associated read session in a separate write in the same
block. The read session references the key for collection. Neither the
key's lifetime nor its revocation depends on the read session. Derive
each deadline by adding its lifetime in milliseconds to the acceptance
time of its first active version.

Each [revocation](../spec/index.html#independent-revocation) proposes one
complete update. Preserve every field except status, including any stored
invitation public key or bearer hash. The history partition annotations do not remove
these fields from an authorised viewer's session or link record.

Both modes require signed user, agent and workload core proposals.
Nodes sign their reports and bind workload keys to sessions. Permanent credentials authorise temporary keys and sign
privileged proposals directly. [VerifiedWrites](../docs/engineering/signed-core.md)
also checks author proofs during replay. `TrustedLeader` can replay
unsigned historical writes and allows the leader to construct an
unsigned write for a Nix store reset.
The [proof format](wire/authority.dm) permits
complete and compact WebAuthn assertions with the same canonical
commitment. Both trust modes use an 8-byte request nonce for authored
proposals. A duplicate is rejected even if its proof has changed.

In both modes the issuer registers an independent public key before
sharing each copy of an invitation or recovery link. [RegisterLinkKey](protocols/client/links.dm)
creates a [UserInviteKey](entities/core/user_invite_key.dm),
[NodeInviteKey](entities/core/node_invite_key.dm),
[AgentSessionInviteKey](entities/core/agent_session_invite_key.dm) or
[UserRecoveryKey](entities/core/user_recovery_key.dm). The recipient
uses the assigned copy ID and private seed in the URL fragment. The
temporary issuer key must be live at registration. Later uses require
its active permanent parent, the user's current authority and an open
invitation or recovery. All copies share the parent's limits.
For [node enrolment](protocols/client/enrollment.dm), the worker verifies
the current leader’s TLS key against the [control sequence](wire/control_sequence.dm), from
its pinned cluster ID or from a pinned checkpoint. Pinning and the choice of
history subscription are separate [worker settings](../rust/crates/worker/README.md#joining-and-reconnecting).

## Secret custody

A stored [secret](entities/core/secret.dm) has one seal, `CustodialSealed`.
The writer encrypts the value with a fresh data key and wraps that key
using the [custodial public key](entities/core/custodial_key.dm) of the
scope of the secret. A secret of a space uses the scope of that space.
A system secret uses the ingress scope for an issued ingress certificate
and the leader scope otherwise.
The [secret guard](../spec/index.html#secret-guard) seals the wrap under
a separate symmetric key. The `GuardSeal` in `sealed_dek_wrap` names the
[`GuardKey`](entities/core/guard_key.dm) by `guard_key_version`. Opening
the seal leaves the data key encrypted. A custodian participates at
release time. The leader opens a secret of the leader scope itself.

The cluster selects its custody suite at genesis. [Exchanges](protocols/client/secrets.dm)
carry the public key with the cluster and suite. The record references
the key by ID. The [self-hosted Rust implementation](../rust/crates/custody/README.md)
supports Standard and TDH2a. Where the founding decision gives the leader
principal an entitlement, the leader also holds the custodian material. It
holds the guard key and can then decrypt alone.

## Subscriptions

A client can [follow commit numbers](protocols/client/tunnel.dm) or
[subscribe to scoped state](protocols/client/state.dm). These share one
slot per connection. The latter uses [viewer frames](wire/block_frame.dm).
Reconnecting begins a fresh view. A one-shot snapshot uses no slot.

### Member history

A member opens [Connect](protocols/cluster/connection.dm) with its verified
control position and repeats the greeting until it has verified the
serving leader. It then opens Subscribe with its durable operational
cursors. The leader selects a mode from committed responsibilities and
the request. It returns the mode and published head in
`SubscriptionOpening`. Core, Entities and Full share
`ReplayBatch`. Each batch covers an inclusive range from `first` to
`through`. The only `BatchFormat` is `Plain`. The selected mode
determines which records the data contains.

Direct subscribers take [a projection snapshot and updates](wire/node_projection.dm)
with the [control sequence](wire/control_sequence.dm) beside them. A
snapshot includes decisions between the greeting and its block. Each later delta includes the decisions
of its block.

The [connectivity snapshot](wire/control_sequence.dm) is derived from
[operational settings](entities/core/system_config.dm), the current
control roles and [participant publications](entities/core/participant_connectivity.dm). Enrolment and the member greeting
supply it, followed by replacements as routes change. Public discovery
omits the member addresses. Participants verify the signed sequence
before trusting a new leader pin. See [participant routes](../docs/engineering/primary-networking.md#participant-routes).

An admitted worker can request Entities by setting `SubscriptionRequest.entities`
on the `Subscribe` exchange. Standbys always receive Full.
A distributor without Full receives Entities covering all active and
draining members, including historical node versions for profile checks.
Other standalone custodians receive Core. An entitled worker takes Entities.
A delegated worker retains a leader subscription with `delegated` set and
opens `Cluster.Distribute` at the same verified control head. Direct leader
supply requires `VerificationPolicy.leader_projections`.
Core and Entities replay includes each write affecting core with
its original global position and every mutation of a mixed write.
Both partitions follow the same field redaction rules. A batch may
skip reported-only blocks except at its end or immediately before an
control decision. Core and Full mark handoff with `CaughtUp`. At the handoff head an Entities worker receives
an `EntitySnapshot` of its own Node, applicable NodeProfile and exact
assigned Deployment versions. Each subsequent `EntityUpdate` pairs the
core frame with the versions entering or leaving scope at that block.
The worker applies both parts atomically, even for an empty delta, and
[derives its projection locally](../rust/crates/projection/README.md#local-worker-projection).
The builder checks each supplied version against the body commitment
derived from the corresponding core mutation.
All [operational replay](../docs/engineering/signed-core.md) checks the pinned
genesis, required signatures and visible permissions under the write trust policy.
The checks do not establish freshness or cover every input to execution.

Core hands off at the verified cursor and sends a single core frame per
live block. A custodian derives its duties from control state, its
entitlement, the cluster suite, retained key epochs and live pairs.
A worker projection carries no desired key list or peer inventory.

When a change requires a different mode, the leader ends the connection.
A returning holder resumes at its durable cursor and catches up before
serving. A projection-only welcome suspends custody service. It provides
no authority to destroy stored keys. Standbys take `Full` and derive
their own views. Full and redacted readers get the control sequence in
core. The `Rebase` reply carries the accepted control sequence when a
resume cursor refers to a superseded branch.

## Custody operations

### Key material reconciliation

Creating a space reserves its first [key epoch](entities/core/custodial_key.dm)
in a leader-authored operation in the same block. The founding block
reserves the first epochs of the ingress scope and the leader scope, and
the leader establishes the key of the leader scope alone in that block.
Standard rotation reserves the next epoch.
A pending epoch has an ID and scope. New values wait for establishment.

Control states who may hold a key: a principal whose live
[entitlement](control/policy.dm) covers the scope. The leader's
[key reconciler](../docs/ubiquitous-language.md#secret-custody) derives
the holdings wanted from that and the retained keys, and compares them
with the reported holdings and the stored recovery copies. The holdings
wanted are stored nowhere. [`ControlStatus`](protocols/client/bootstrap.dm)
shows the work that is missing.
After publication each entitled custodian initiates
[AcquireCustody](protocols/cluster/connection.dm) for missing material.

- `Mint` admits one holder for a pending epoch. The leader signs an offer
  naming the leader principal, the leadership epoch, the holder's
  entitlement, the pending epoch and the reference and key hash of the
  current custody recovery recipient.
  The custodian checks these against committed history, persists its material
  and sends `ConfirmMint` with an authored write and a recovery copy.
  The write creates a [CustodianContribution](entities/core/custodian_contribution.dm)
  containing the signed offer, holder's point, possession proof and the
  hash of the copy.
  The leader's next event establishes the key and recovery. Both events
  commit together and have separate author signatures. Standard uses
  the custodian's public key directly. TDH2a adds the leader's point and
  records the first pair. The [redacted history](wire/core_stream.dm)
  exposes the recovery commitments without the encrypted key material.
- `Join` supplies material for an established epoch. Standard transfers the
  private key encrypted for the recipient. TDH2a creates a new pair,
  whose proofs cover the current control head.
  The leader can use `TransferCustody` to reach an existing remote holder.
- `RetryAfter` tells the custodian when to retry a busy mint or missing
  donor. An interrupted mint leaves the pending epoch available for
  another attempt. An established epoch can never be minted again.

The [Rust mint path](../rust/crates/engine/src/custody.rs) records the
contribution and establishment separately. The common frame exposes
the public proof and hashes of the recovery copies. The sealed key
material stays in the redacted partition.

Every request for key material is a signed [`KeyRequest`](protocols/cluster/connection.dm)
and every answer a `KeyTransfer`. The request names the requesting
principal, the control head in force, the appointment that gives it the
material, the material and a one-time recipient key. A request under an
older head is refused as stale. The sending principal names itself and
signs the transfer.

### Standby material reconciliation

Each standby compares its local material with the full log and requests
one missing item at a time through [AcquirePrimaryMaterial](protocols/cluster/primary.dm),
under its standby assignment.
It takes every guard version, checks it against the commitment of its
[GuardKey](entities/core/guard_key.dm) and keeps it in its local store.
For every live TDH2a pair it persists a copy of the leader share under
the existing pair ID. Standard has no leader share. For every
established key of the leader scope it takes what the leader and the
standbys hold: the private key under Standard, the custodian share of its
pair under TDH2a. Nothing of this enters core. Promotion alone creates no
key, recovery record or pair.

The leader coordinates exchanges. Operational shares and private keys travel
over encrypted channels. Each participant stops using and removes retired
material locally as it applies committed changes. A disconnection alone
leaves entitlements and pairs intact.

### Key material report

Each holder signs a [`Cluster.ReportInventory`](protocols/cluster/writes.dm)
write when its holdings change. Its [`PrincipalInventory`](entities/core/principal_inventory.dm)
identifies locally usable material by ID. No key bytes enter the report.

| Field | IDs |
| --- | --- |
| `guard_keys` | Guard versions |
| `private_keys` | Standard custodial keys |
| `leader_shares` | Pairs whose leader share the principal holds |
| `custodian_shares` | Pairs whose custodian share the principal holds |

A TDH2a custody write can also update the leader’s inventory when
a leader share changes with a pair. An absent report or one signed
under a previous key makes no current claim. A checked, empty inventory
claims no holdings. Redacted core carries the principal, its signing
key and a commitment to the inventory. Worker updates leave it untouched.

At any accepted block the leader can derive coverage for each scope
by comparing requirements with the latest reports. If
live pairs are 626, 627 and 628 and a standby reports leader shares for
626 and 628, only 627 is missing. A stale report can show unexpected
holdings but can never restore a retired pair. Check connectivity
separately and verify the local store before promotion.

### The root and recovery

The root is the signers of `RootSigning` in the control state, with their
threshold. A [root bundle](entities/core/root_bundle.dm) is an
installation file: the installer creates the signers and the two
[wrapping recipients](control/recovery.dm) from it in the founding
decision. `RecoveryPolicy` selects a custody recipient and a guard
recipient. Root approval requires signatures from enough distinct
signers to meet the current threshold. Control decisions carry these
signatures inside `ControlWrite`. The four [root writes](../spec/index.html#root-write-proofs)
carry them in a `RootWriteProof`.

| Record | Holds | Sealed to |
| --- | --- | --- |
| [GuardKey](entities/core/guard_key.dm) | A version and a commitment to the key. The commitment is absent while the version is pending. | |
| [GuardKeyRecovery](entities/core/guard_key_recovery.dm) | One copy of one established guard version | The guard recipient, ML-KEM-768 with X25519 |
| [CustodialKeyRecovery](entities/core/custodial_key_recovery.dm) | One copy of one established scope key | The custody recipient, HPKE over X25519 |

Each copy names its recipient and the version of the recipient's key in a
`WrappingKeyRef`. The founding block creates guard version 1 with its
copy. [`RotateGuardKey`](protocols/client/writes.dm)
reserves the next version, and the leader establishes it through
`System.EstablishGuardKey` with one copy for the current guard
recipient. The `System.ApplyControl` of a decision after which a leader
or standby principal holds neither assignment reserves the next guard
version and the next epoch of the leader scope. The log holds no other
form of the guard key. The leader and each standby keep the versions in
their local stores, under the [local storage key](../docs/engineering/secrets.md#node-keys).

A node generates independent signing, TLS and WireGuard keys locally. A control
decision can rotate the signing and transport keys independently.
A TLS change alone keeps the leadership epoch and WireGuard key.
A full leader identity replacement changes all three.

[`RotateCustodialKeys`](protocols/client/writes.dm) reserves one new
[`CustodialKey`](entities/core/custodial_key.dm) in an existing scope.
The ordinary author proof requires `custody.rotate` in the target space
or `cluster_custody.rotate` for the leader and ingress scopes.
The [custody exchange](protocols/cluster/connection.dm) establishes the
public key separately, and the leader establishes a key of the leader
scope alone. Existing ciphertext keeps its original epoch.

Each [CustodialKeyRecovery](entities/core/custodial_key_recovery.dm)
protects one scope and epoch. The holders that mint the key make the
copy, so the root stays offline for this step. Standard recovers the
private key. TDH2a recovers one matching pair of shares. Re-establish
service with fresh [operational pairs](entities/core/custodian_pair.dm)
for the current entitlements.
Adding a holder requires no new recovery entry.

A change of the recovery policy or of a recipient's key takes effect with
its decision and touches no copy. New material is sealed to the current
recipient. For existing material the leader asks a holder for a new copy
through [`RewrapCustody`](protocols/cluster/connection.dm) and makes the
guard copies itself through `System.RewrapGuardKey`. Where no holder is
left, the root reads the stored copies with
[`RecoveryCopies`](protocols/client/bootstrap.dm), opens them with the
older key and writes copies for the current recipients with
`RewrapRecovery`. `RetireRecoveryCopies` deletes copies for earlier
references once current ones exist. `ControlStatus` and `RootRecovery`
show which copies exist and the pending work.

[`SubmitControl`](protocols/client/bootstrap.dm) relays a signed control
decision to the leader. Relaying confers no authority.

A [lost leader replacement](../spec/index.html#restoring-a-lost-leader)
uses the existing control effects commitment. The leader establishes
fresh keys in later writes and can recover historical material separately.
The recovery encryption profile and the proofs of the root still need
review.
[Secret releases](protocols/client/secrets.dm) use signed recipient-bound
requests in both modes. The custodian requires the same control head,
history through the observed block and current authorisation for the
requested version. In `VerifiedWrites` it also verifies the history
establishing that authority.

## What to check

- **Types and bytes.** Check field and alternative tags, scalar types,
  presence, canonical encoding, strict decoding and version handling
  against the declaration and [OpenDeploy’s encoding rules](../spec/index.html#e-canonical-binary-encoding). Identical
  field names or matching examples alone cannot establish compatibility.
- **Behaviour.** Trace numbered laws and prose requirements through every
  path that can change the relevant state. Include refusals and check
  which effects become visible together.
- **Communication.** The [protocols](protocols/) describe one invocation
  per graph. Audit the message order, payload types and documented effects
  on both peers. A write carries its operation ID into the event header.
  The [registry](wire/operation_ids.dm) assigns partitions and lists each
  durable system operation, its author and its effects. The
  [control module](control/write.dm) declares the operation that a control
  decision states inside its changes. Rust assigns the IDs of private
  runtime calls.
- **Evidence.** Cite the model version, declaration or law, implementation
  path and tests. Distinguish divergence from an open design question and
  from a requirement that still lacks evidence. The model can describe a
  target that an older API does not yet implement.

## Reviewing protocols

The [client](protocols/client/) and [cluster](protocols/cluster/) files
are the draft external contracts. Files in one module can add operations
to the same protocol. [Common payloads](protocols/common.dm) and the
existing wire and entity types are shared across operations.
The [primary protocol review](../docs/engineering/primary-protocol.md)
describes the runtime boundaries and the lifetime of each exchange.

From the repository root, use a build of Bunait with protocol support.

```sh
BUNAIT=../bunait-dsl/target/debug/bunait
"$BUNAIT" check datamodel
"$BUNAIT" operations datamodel
"$BUNAIT" fmt --check datamodel
```

The external catalog lists the unsigned 32-bit ID, qualified operation name and
source file. Compute the ID as `(partition << 16) | operation_tag`.
All transitions from `start` share one initiator. In later states, the
outgoing transitions can allow either or both peers to send. Check how
each peer handles messages that cross in flight.

Tags inside `messages` are local to one operation. One run of a graph is
an exchange. The runtime correlates its messages and any internal calls
using [transient IDs](../docs/engineering/primary-protocol.md#exchange-and-request-lifetimes)
outside the graph. An external handler can make private calls. It cannot
invoke another external operation as a step.
An event carries the external or system operation ID, including when a
private call completed the work. Timestamps are Unix
milliseconds unless a payload says otherwise. The graph constrains
message order. Each operation specifies its own durable effects. An
interruption can discard the conversation while leaving writes intact.

`bunait laws datamodel` reports law identities and read sets. These commands
check the model. Auditing implementation behaviour still requires evidence
from code and tests. In a sibling checkout of `bunait-dsl`, consult
`docs/domain_model.md`, `docs/language.md`, `docs/exchanges.md` and
`docs/laws.md` for the language rules. Its `docs/encoding.md` is an
example encoding. OpenDeploy specifies its own wire format.
