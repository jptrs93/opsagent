# Control, authority and key custody

**Design decisions · 25 December 2026 · Built 25 December 2026**

The Rust implementation founds and runs a cluster on this design. The
conversion of an existing cluster and the other items under
[Not built](#not-built) are **planned**. The build made choices that
this note does not state. They are listed under
[Choices made in the build, to confirm](#choices-made-in-the-build-to-confirm).

Control is a small, independently verifiable part of the cluster's history.
It defines who can make decisions and who may hold secret material.
The operational system records what material exists. The leader coordinates
distribution. Each holder decides independently whether it may send what
it holds to the requested recipient.

A useful test of the design is a standalone customer custodian. Given a
trusted control history and a key whose identity it has authenticated, it
can decide whether to share that key without reading a single Node, User,
Space or Deployment record. Authorising a workload to use a secret requires
additional evidence.

This note records the design and its reasons. See the [data model](#data-model)
and [draft specification](../../spec/index.html#control-sequence).
For the implementation and its procedures see the
[Rust custody implementation](../engineering/secrets.md).

- [Control history, entity lifetimes and checkpoints](#one-log-and-an-independent-control-history)
- [Permissions and managed hosting](#identity-roles-and-permissions)
- [Scopes and custody decisions](#custody-and-the-boundary-of-control)
- [Principal IDs and entitlement IDs](#which-id-a-custody-record-uses)
- [Signing, wrapping and recovery](#signing-wrapping-and-recovery)
- [Not built](#not-built)
- [Open decisions and checks](#open-decisions-and-checks)

## Responsibilities

| Participant or state | Responsibility |
| --- | --- |
| Control | Principals, grants, assignments, custody entitlements, recovery recipients, trust policy and cluster identity |
| Operational core | Resources, key epochs, commitments, pairs, sealed recovery copies, mint evidence and the effects of control decisions |
| Key reconciler on the leader | Derive desired holdings, compare them with reports and recovery inventory, arrange exchanges and surface missing material |
| Holder | Authenticate the request, check the applicable authority, seal its own material and verify material it receives |
| Full verifier | Verify both the control transition and its application to the accepted operational history |
| Operator and client tooling | Establish trust pins, safeguard private keys, collect signatures, check recovery and initiate assisted exchanges |

A decision belongs in control when a participant needs it to establish
trust independently of the ordinary state it receives. This keeps
control small enough for every participant to retain and verify.

For example, a distributor whose projections a worker trusts needs an
explicit appointment. A relay forwarding independently verified data can
be scheduled operationally. The same distinction applies to builders,
source checkers and WireGuard relays. Scheduling a build is operational.
Trusting a signer's assertion about the result may require a control rule.

## One log and an independent control history

The core log orders control decisions alongside ordinary writes. It
persists one singleton entity, `ControlWrite`, for the control history.
Each version contains just the ordered changes for one decision and its
signatures. Replay materialises
`ControlState` in memory, apart from the operational entities. There is no growing array
of changes inside a write and no second log to keep in agreement.

A control-only reader can consume the successive versions without decoding
the surrounding core mutations. A full reader can also check the effects
on nodes, key material and other operational entities. That is why control
mutations stay nested inside the outer write.

### Entity semantics

Use the [ordinary entity rules](../../spec/index.html#identity-versions-and-lifetime)
for identity, allocation, versions, references, mutation validation and
laws. Implementations can share code or implement the same behaviour
independently. Use create, update and delete mutations wherever possible.
Reads consult materialised state. What belongs to one entity, such as the
boundary of a leadership epoch, is a field of that entity.

| Entity | Identity | Meaning |
| --- | --- | --- |
| `ControlWrite` | Core singleton | One decision per version |
| `LeaderAssignment` | Control singleton | The principal currently leading the cluster and the block that its epoch resumes from |
| `RootSigning` | Control singleton | Signer principal IDs and the required threshold |
| `RecoveryPolicy` | Control singleton | Custody and guard wrapping recipient IDs |
| `VerificationPolicy` | Control singleton | Write trust and the worker minimum |
| `ClusterIdentity` | Control singleton | The founding nonce, which never changes. The genesis digest gives the permanent cluster ID. |
| `ControlPrincipal` | Allocated ID | Stable identity with a replaceable signing key |
| `WrappingRecipient` | Allocated ID | Stable recipient with a versioned public wrapping key |
| `StandbyAssignment`, `DistributorAssignment` | Allocated ID per appointment | One live assignment of each kind per principal |
| `CustodyEntitlement`, `ControlGrant` | Allocated ID per grant | One live entity of each kind per principal |

A singleton has one implicit identity. Required singletons are established
at genesis and protected against deletion. The Bunait model declares
one with `[singleton]`.

Versions belong to mutation and materialisation metadata. Create starts
at version 1. Update and delete advance the version by one. Delete retires
the ID permanently. Preserve allocation counters even after removing the
last live entity of a type. A version or ID must never wrap around.

| Quantity | Derivation |
| --- | --- |
| `control_seq` | Resulting version of the outer `ControlWrite` singleton |
| Leadership epoch | Version of `LeaderAssignment` |
| Wrapping key version | Version of the corresponding `WrappingRecipient` |
| Custody epoch | Operational key generation within a scope |
| Guard version | Operational generation of the guard key |

The leadership epoch advances on promotion and on replacement of the
leader's signing key. The latter requires an explicit assignment update
even when the principal ID stays the same. Editing standbys or rotating
recovery keys leaves the epoch unchanged. Block and write sequences
continue to order operational history independently.

### Assignment lifetime

A principal can hold several roles. Each appointment has its own ID and
an immutable reference to the principal. Changing a grant's permission
list or an entitlement's scope selection updates the existing entity.
Revoking it deletes the entity. Reappointing the same principal creates
a new one. Retargeting an appointment requires delete and create.

| Control sequence | Decision concerning principal 42 | Entitlement ID | Resulting version |
| --- | --- | --- | --- |
| 10 | Grant custody of space 7 | 17 | 1 |
| 12 | Extend custody to space 8 | 17 | 2 |
| 15 | Revoke custody | 17 | 3, deleted |
| 24 | Grant custody of space 7 again | 23 | 1 |

A request issued under entitlement 17 cannot be completed under 23.
Retained evidence of an earlier mint still identifies the original
appointment. This distinction also matters for a standby that leaves
and later rejoins with the same signing identity.

### Proposing and accepting a write

1. The proposer starts from the accepted control head and materialised
   state. It chooses the next IDs per entity type in mutation order,
   supplies resulting versions and resolves references to earlier creates.
2. Signers check the decision and apply the ordered mutations to a
   candidate state. Each signs the same control digest. The proposed and
   stored control payloads are identical. There is no need for a separate
   `ProposedControlWrite`, placeholder IDs or a signature from the courier.
3. The verifier checks the next sequence, predecessor, signatures,
   permissions, ID allocation, versions and laws. It evaluates authority
   against the preceding state and validates the resulting state as a
   whole. A competing accepted control decision requires a fresh proposal.
4. The leader records `System.ApplyControl` with the new `ControlWrite`
   version and the required operational effects atomically. A full verifier
   rejects omissions and unrelated mutations. Where the outcome depends
   on extra choices, the signed decision must bind those choices.
5. The outer event needs no duplicate proposal signature. The control
   signatures authorise the decision. The block seal, where required,
   commits the leader to the accepted history. Anyone may relay a valid
   decision. Delivery confers no additional authority.

For example, a rotation of a principal's signing key and the matching
update to its Node commit together. The control verifier checks the
principal change. The full verifier also checks the Node binding.

### Digest and checkpoints

Keep the [control digest](../../spec/index.html#control-digest)
with the [specification's hash notation](../../spec/index.html#cryptographic-primitives).

```text
state_hash   = H("OpenDeploy/control-state/v1", enc(state))
control_head = H("OpenDeploy/control/v2", previous, BE32(control_seq),
                 changes, state_hash)
```

The state commitment covers the materialised control entities, their
versions and the allocation state. Keep the control head itself outside
that input to avoid a circular definition of the genesis cluster ID.
The signer and verifier independently derive the previous control head
and the resulting state hash. Neither goes into the stored write. Exclude
the outer singleton ID and signatures. The digest becomes the next
predecessor. The resulting state commitment catches disagreement about
how the same changes apply.

The canonical encoding of `ControlChanges` supplies `changes`: the ordered
mutations, the ID of the operation and, in a leader replacement, the
commitment to its operational effects. Every decision states the one
operation `Control.EntityWrites`, which permits any valid combination of
mutations. The founding decision creates `ClusterIdentity` with a fresh
nonce, which makes the cluster ID unique and never changes. Every update of
`LeaderAssignment` states `resume_from`: the last block of the preceding
leadership epoch, with its final write and both branch head hashes. A
detached reader cannot derive those from control. Each version of
`LeaderAssignment` is one epoch, so the boundary is a property of that
version and stays readable from the materialised state and from a
checkpoint. The incoming leader records the decision as the only write in
the first block of the new epoch. Ordinary writes start with the block after
it. Any other decision may share its block with the writes that follow.
Specify the exact encoding before freezing the format.

Genesis uses 32 zero bytes for `previous`, sequence 1 and no control
signatures. Its digest is the permanent cluster ID. A new verifier can
pin that ID and replay the entire control history. Preserve that path
across ordinary pruning and compaction.

Alternatively an operator may pin a checkpoint digest obtained through
an independently trusted channel. The checkpoint carries the same cluster
ID, control sequence and head, accepted block boundary, materialised
entities with their versions, allocation counters and historical constraints.
These include previously seen or retired signing keys and TLS key fingerprints.
A verifier must reach the same decisions after either bootstrap path.
The checkpoint digest must cover all the inputs it relies on, including
constraints that cannot be inferred from the current entities.

A valid chain establishes continuity from the pin. It cannot by itself
prove freshness or exclude a competing successor. A handover resumes at
the exact accepted boundary. Verifying that boundary against the log,
fencing a former writer and choosing a sufficiently recent history are
separate concerns. See [failover and acceptance](primary-replication-and-acceptance-rule.md).

## Identity, roles and permissions

A `ControlPrincipal` has a stable `u32` ID and a signing public key.
Use **leader** consistently for the role. The principal authorised to
appoint a leader, the leader principal and the host running it can all
differ. An external administrator, a provider service and a dedicated
custodian can participate without enrolling as workers.

A member node and a principal correspond by signing key. The node and
principal each store that key. An appointment alone requires no new
node version. Shared keys change atomically. Control has no dependency
on node IDs. Enrolment alone grants no custody.

A transport pin belongs to the participant. The leader, standbys and
distributors must each have one. The root or the participant may
authorise a change to its own TLS pin. WireGuard belongs to the node.
Each leader, standby and distributor can publish its own operational
`ParticipantConnectivity` record. Settings supply externally routed
endpoints. These [discovery rules](../../spec/index.html#discovery-and-reconnection)
determine reachability only. A worker checks the authenticated candidate’s
leadership after verifying the control extension in its greeting.

The public certificate and the member transport keys have separate
lifetimes. Routing a member listener through a stable address requires
TLS passthrough. If a direct-only participant misses every trusted key
change, an operator must [import signed control evidence](../engineering/primary-networking.md#participant-routes).
Neither route guarantees that a peer has disclosed the latest decision.

**Deferred.** Whether a managed host provisions a member TLS key per
tenant or shares a listener key across tenants remains open. Pin
uniqueness and retirement are checked within each cluster. A host
serving another cluster confers no authority in this one.

Assignments name who performs a role. Entitlements describe material a
principal may hold. Grants describe control decisions a principal may
authorise. A standby cannot promote itself simply by being a standby.

### Who can authorise a decision?

The customer's root threshold can approve any valid decision, including
revocation of the last grant. Count distinct valid root signers from the
preceding state. Changing the root signer set, a root signing key or the
threshold also requires the incoming threshold to prove possession.
Incoming signatures cannot satisfy the preceding threshold.

Alternatively, one grantee can authorise a complete decision within its
permissions. Use explicit grants following the operational terminology.
Omit templates, groups, deny rules, inheritance and onward delegation.
Grantees cannot pool permissions. A new grant cannot authorise itself.

| Permission | Allowed effect |
| --- | --- |
| `Promote` | Exchange the leader with an existing standby while preserving membership |
| `ManageStandbys` | Add or remove standby members |
| `ManageDistributors` | Appoint or remove trusted distributors |
| `ManageCustodyEntitlements` | Create, update or revoke entitlements for space and ingress scopes |

Check the effect of the whole decision. A promotion updates the leader,
deletes the incoming leader's standby assignment and creates one for
the outgoing leader. That exchange requires only `Promote`. A grantee
changing membership in the same decision also needs `ManageStandbys`.

A grantee may introduce a fresh principal alongside an authorised
assignment or entitlement for it. Only the root threshold can replace an
existing signing key, remove a principal, change grants, alter verification
or recovery policy, or manage wrapping recipients.
Replacing a key transfers all authority attached to the identity. A
principal must have no dangling references in the resulting live state.

### Managed hosting and exit

A provider can run infrastructure with `Promote` and `ManageStandbys`.
A customer can keep distributor and custody administration separate.
Appointing a standby is sensitive because it gives a machine the replicated
log, guard versions, leader scope material and leader shares of live pairs.

The provider has no permanent privilege or veto. The customer can revoke
its grant without its signature. Revocation stops future decisions under
that grant. It leaves assignments, previously delivered material and
running machines in place.

For a planned move to self-hosting, provision a customer standby and check
the durable history and required material at handover. The customer root
can promote it, remove provider assignments and revoke provider grants in
one decision. Move routing, fence former writers and rotate affected
material. Revoking a grant before arranging a successor can disrupt
service. Warnings and deliberate operator workflows belong in tooling.
Authority to migrate cannot guarantee access to an unavailable replica.

### Verification responsibilities

Control records the write trust mode and worker minimum. Custodians
always verify history. A worker can require Entities locally. A participant
that cannot obtain sufficient evidence refuses the role.
A policy downgrade cannot silently weaken a local pin. A stronger local
setting cannot supply missing historical signatures. Commercial tiers
are a product concern.

Distinguish the guarantees of a verified control chain, authenticated
operational replay and a trusted projection. Assigning a verifier cannot
prove that its machine actually performed verification. Protecting secrets
from a provider also depends on who supplies clients, approves deployments
and controls the machines that receive plaintext.

## Custody and the boundary of control

### Scopes and epochs

A [scope ID](../../datamodel/control/scope.dm) is a typed value
derived from the resource. It has no independently allocated entity,
mutable membership or authority field. The protocol defines the holder
rules. A key belongs to a scope and epoch independently of its holders.

| Scope | Protects | Operational holders |
| --- | --- | --- |
| `Space(id)` | The secrets of that space, including manually supplied certificates stored there | Entitled principals |
| `Ingress` | Automatically issued ACME certificate keys across the cluster | Entitled principals |
| `Leader` | Workload CA credentials and other system secrets | Leader and standbys by role |

There is one ingress scope per cluster. Release to an ingress publisher
still depends on the hostname it serves. The guard key is separately
versioned and protects the outer layer of wrapped data keys. The leader
and standbys hold all retained guard versions.

Space creation implicitly defines its scope and reserves the first key
epoch in operational core. No control write is necessary. Rotation keeps
the scope ID. Sharing one scope across spaces or moving a space between
scopes would change the security boundary and require migration rules.
Neither is part of this design.

Each custody entitlement selects a nonempty set of non-overlapping
`AllSpaces` and `ExactScope` selectors. `AllSpaces` includes future spaces
and excludes ingress. `ExactScope` selects a space or ingress. No selector
grants the leader scope. An entitlement covers **all retained epochs** of
the selected scopes, including epochs established before the grant.

### Authority, desired holdings and observations

The target retires core `CustodyAssignment` (R39). With no independent
placement policy, every entitled custodian should hold the appropriate
material. Derive the desired set by applying the same authorisation rule
to each retained item.

```text
MayHold(verified control state, principal, authenticated material identity)
    → yes or no

DesiredHoldings(control state, retained operational inventory)
    → eligible principal and material combinations
```

For Standard custody the holder receives the scope private key. Under
TDH2a the custodian and leader side hold complementary shares of a
matched pair. A standby receives the leader shares. Leader scope material
belongs to the leader and standbys as a group.

| Decision | Evidence required |
| --- | --- |
| Which key should I try to acquire and from whom? | Inventory and availability reports can suggest work |
| May I send a key I hold to this principal? | Verified control state, authenticated local material identity and a signed request bound to the recipient's one-time key |
| Is an offered new epoch legitimate? | Authenticated reservation and establishment evidence, scope, epoch, commitments and applicable pair proofs |
| May I release a secret to a person or workload? | Separate operational evidence of identity, permissions, intended use, version and recipient |
| Can I discard a copy? | Verified retention, retirement and recovery conditions |

An unverified report can prompt an exchange. It cannot confer authority,
relabel a held key or justify deleting the last usable copy. A missing
report differs from an empty one. Even a signed report cannot prove
continued possession, availability or deletion. A future placement
policy may select a subset of eligible principals. It must never expand
their authority.

### Which ID a custody record uses

Use the **principal ID for the actor** and the **entitlement ID for the
appointment**. Keep only the appointment reference where the actor can
be resolved unambiguously. Preserve both where an independently signed
message names the actor and the authority being exercised.

| Record or exchange | Reference in the target design |
| --- | --- |
| Request signer, transfer sender and contribution author | `ControlPrincipal.id`, verified using the signing key applicable to the action |
| Signed request for a space or ingress share | Requester principal, live `CustodyEntitlement.id`, material ID, control head and one-time recipient key |
| Mint terms and retained mint evidence | Holder entitlement ID for space or ingress, leader-and-standbys role for leader scope. Resolve the original signer and entitlement at the mint. |
| Standard transfer or release contribution source | Entitlement ID, checked against the sending principal and the scope |
| TDH2a pair holder | Entitlement ID or the leader-and-standbys role. Use the pair ID for individual share sources and retirement. |
| Standby provisioning | Principal and live standby appointment, checked against current membership |
| Recovery copy and mint recovery destination | Wrapping recipient ID and version, separate from signing identities and appointments |
| Existing ciphertext | Custodial key ID and guard version. Changing a holder does not change the ciphertext's identity. |

An entitlement ID alone never authorises an action. Resolve its current
version, verify its principal and check the actual scope. Recheck before
completion. A signed request bound to an obsolete control head needs a
fresh request. Historical evidence is checked against the state at its
original decision and grants no present authority.

**Partial revocation matters.** Suppose entitlement 17 covers spaces 7
and 8. An update removes 7 and keeps 8. Retire the affected pairs for
7 or reserve a new Standard epoch for 7 in the same outer write. Space 8
keeps its existing relationships. If 7 returns to entitlement 17 later,
use fresh requests and fresh pairs. The old requests and retired pairs
remain invalid even though the entitlement ID survived. Deleting the
entire entitlement and granting it again also changes its ID.

This rule applies to [mint evidence](../../datamodel/entities/core/custodian_contribution.dm),
[pairs](../../datamodel/entities/core/custodian_pair.dm),
[acquisition and transfer messages](../../datamodel/protocols/cluster/connection.dm),
[runtime inputs](../../datamodel/protocols/cluster/resources.dm) and
[secret releases](../../datamodel/protocols/client/secrets.dm).

## Signing, wrapping and recovery

A signing principal authenticates actions. A wrapping recipient can
receive encrypted material while offline. The two have independent
identities, lifetimes and keys.

- An operational recipient signs a request for specific material with a
  fresh one-time public key. The sender verifies the request and seals to
  that key. The recipient checks the transfer against its request and the
  material commitment, then stores the material under its local machine
  key. The cluster keeps no durable copy wrapped to a node identity.
- The [recovery policy](../../datamodel/control/recovery.dm)
  selects one custody recipient and one guard recipient. Each exposes a
  versioned public wrapping key. Custody uses HPKE with X25519 and guard
  recovery uses ML-KEM-768 with X25519. Recovery recipients need no
  signing identity. Their public keys alone let holders make sealed copies.
- The [operational recovery inventory](../../datamodel/entities/core/custodial_key_recovery.dm)
  records copies per material ID, wrapping recipient ID and recipient
  version. Authenticate these bindings, the cluster, purpose and applicable
  scope, epoch, suite, contributor role and pair commitments. Keep material
  generations distinct from recipient versions.

### One phrase for a small cluster

Preserve the one-phrase setup experience. Tooling locally derives a root
signing key, a custody recovery key and a guard recovery key from one
24-word phrase. The signing threshold is one. Operators can instead
provision separate keys and multiple signers.

The [public root bundle](../../datamodel/entities/core/root_bundle.dm) is a
portable installation file. Each founding signer signs the public bundle.
The installer verifies those signatures and creates the corresponding
principals, root policy, wrapping recipients and recovery policy at
genesis. The bundle proof and the independently pinned genesis digest
serve different purposes.

Control stores no phrase, private key or permanent bundle entity. Root
approval governs changes to recovery policy. It cannot require multiple
signatures to open a copy already available to the recovery key holder.
Additional approval and private key custody arrangements belong outside
OpenDeploy. Anyone with the single phrase has all three original keys.
After independent rotation the phrase still derives only its original
keys. Tooling should identify which current and historical keys it matches.

### Rotation and reconciliation

Three rotations can overlap. Only their specific dependencies impose
ordering.

| Change | Immediate effect | Remaining work |
| --- | --- | --- |
| Root signing | The new policy governs the next decision | Distribute the updated control history. No rewrapping follows solely from this change. |
| Recovery recipient or wrapping key | New recovery copies target the current recipient and version | Bring every retained material item under the latest recipient |
| Operational custody epoch or guard version | New values must use the applicable new key once established | Distribute material to eligible holders and maintain access to retained ciphertext |

Operational rotation uses ordinary operational permissions. Exercising
rotation authority gives the caller no right to receive material.
Establish a new key and its initial recovery copy atomically. A Standard
mint has at least one custodian at establishment. A TDH2a mint also
establishes its initial pair. The leader establishes guard and leader
scope material. Check the applicable recovery recipient again at commit.
A stale contribution must be refreshed.

Removal of a Standard custodian immediately reserves a new epoch for
each affected scope. A pending epoch blocks new values for that scope.
TDH2a retires affected pairs. Departure from the leader and standby
group requires new guard and leader scope generations. A handover that
preserves membership does not by itself rotate material. Reads of old
values continue to use the recorded generations when holders are available.
Neither rotation nor revocation retracts plaintext or old backup copies.

A recovery change takes effect on acceptance. There is no waiting period,
second activation decision or transition list in control. The signing
threshold is the built-in approval mechanism. Anyone controlling that
threshold can redirect future recovery wraps immediately. A deployment
requiring a delay must arrange that around its signers for now.

The leader's key reconciler compares desired holdings and recovery
coverage with the latest inventory. It schedules establishment, transfers,
rewraps and retries, and identifies cases needing an operator. **The
holder performs the wrap.** The reconciler needs no general access to
plaintext keys. The holder obtains the recipient from verified control
state. For TDH2a both sides independently wrap their shares of the same
pair to the same recipient version.

Consider successive recovery recipients A, B and C. An epoch may still
have a copy for A alone when C becomes current. Target C directly. A live
holder can supply the wrap. If no suitable holder is available, an operator
can initiate recovery from the UI and use the old recovery key locally
to restore or rewrap the missing material. A retired pair must never be
reinstalled. Keep the old copies while they are needed. Send new
material only to the current recovery recipient for its purpose.

Report acceptance, coverage and successful recovery checks separately.
Show missing items and the old recipient versions still needed. Preserve
the last usable path until the replacement has been checked. A recorded
copy alone does not prove the incoming holder can open it. Losing both
the last operational holder and the only usable recovery private key can
make material permanently unavailable. Suspected compromise may require
rotating the underlying credentials as well.

## Data model

The model is in the [control module](../../datamodel/README.md) and the
core entities.

- [Control writes](../../datamodel/control/write.dm) carry
  [entity mutations](../../datamodel/control/mutation.dm), a commitment to
  the operational effects of a leader replacement, and signatures. The core
  singleton
  [`ControlWrite`](../../datamodel/entities/core/control_write.dm) holds
  one decision per version, with the laws of its operational effects.
- [Policy entities](../../datamodel/control/policy.dm) define
  appointments and permissions. [Materialised state and checkpoints](../../datamodel/control/state.dm)
  retain versions and allocation counters.
- The operational model covers [mint evidence](../../datamodel/entities/core/custodian_contribution.dm),
  [pairs](../../datamodel/entities/core/custodian_pair.dm) and
  [transfers](../../datamodel/protocols/cluster/connection.dm),
  [release contributions](../../datamodel/protocols/client/secrets.dm)
  and [local inputs](../../datamodel/protocols/cluster/resources.dm),
  and the recovery copies of [custodial keys](../../datamodel/entities/core/custodial_key_recovery.dm)
  and [guard versions](../../datamodel/entities/core/guard_key_recovery.dm).

## Not built

Steps 1 to 5 of the implementation sequence are built: the review of the
unreleased changes, singleton support in Bunait, control replay, its
integration with the operational log, and custody and recovery end to
end. The [remaining work](rust-primary-remaining-work.md#control-and-custody)
states the limit of each item below.

- **Prove the upgrade path before release.** Complete the
  [offline history rewrite](../../rust/crates/history-rewrite/README.md)
  for the agreed target format and review the primary and worker import
  tools. Test on copies of released histories, including a cluster
  migrated from Go. Verify trust pins, authority, access to old ciphertext,
  certificate delivery, recovery and rollback. Update the
  [upgrade log](../../upgrade_log.md) with supported source versions,
  credential requirements and any cases the tools must refuse. Until
  then the tools stop on an earlier history with `the conversion of an
  earlier cluster to the control model is not built yet`.
- Promotion after loss of the outgoing machine. The
  [planned handover](../../rust/crates/node/README.md#planned-handover)
  requires its retirement receipt.
- P-256 root signers in the tooling. The model and the verifier accept
  such a key.

## Open decisions and checks

- Finalise canonical ordering, checkpoint commitments and historical
  key constraints.
  Test replay from a checkpoint against replay from genesis, including
  allocation after the last entity of a type has been deleted.
- Define freshness requirements for sensitive transfers, handling of
  divergent histories and the evidence a detached reader needs for a
  new epoch. Test a revoked principal presenting an old, valid control head.
- Test promotion with unchanged membership, provider exit, rotation of a
  leader's signing key under the same principal and a delegated attempt
  to replace another principal's key.
- Test complete and partial revocation, reappointment, interrupted
  rewrapping, loss of all online holders and assisted recovery across
  several recipient changes with remote custodians.
- Defer binding **every** operational write to the control head. It would
  invalidate unrelated in-flight approvals and retries on any control
  change. Existing operation-specific bindings remain in force.
- Revisit delayed activation, multiple recovery recipients, scoped
  delegation and placement policies only when a concrete use case
  justifies the extra state and verification rules.

### Choices made in the build, to confirm

The build settled these points, which this note does not state. Each one
is a choice to confirm or change.

Model:

- A leader replacement is one block with one write. `ControlChanges.effects`
  commits its signers to the operational mutations of that write. The
  [`control_effects`](../../datamodel/entities/core/control_write.dm) laws
  derive the effects of every decision, ordered by law and then by entity ID.
- A member node and principal correspond by signing key. Shared key
  changes update both in one write. Appointments alone do not change
  a member's node version.
- The leader, standbys, distributors and entitled principals have Ed25519
  signing keys. A root signer may have a P-256 key.
- A node cannot be evicted while its principal has an appointment or an
  entitlement. A decision removes those first.
- A leader, standby or custodian may use its principal alone. A decision
  can also admit a matching node. Worker enrolment remains separate.
- A participant signs its own `PrincipalInventory` report. The principal
  and signing key are visible in redacted history. Holders compare their
  local inventory with its commitment before reporting again.
- [Lost leader recovery](leader-identity-and-root-recovery.md) retires
  every TDH2a pair. A planned replacement can carry the local store forward.
- For each custodial key a verifier remembers every custodian point
  after retirement. New proofs cannot reinstate a retired pair.
- Reconciliation targets the latest recovery recipient. Older copies
  remain until the root explicitly retires them. The client tests the
  current copy before proposing retirement.
- Control entity types are numbered from 1001, apart from the types of the
  core and reported entities. The number is part of every signed decision.
- Bunait has the form `[singleton]`: a root type with no key, whose
  identity is 1, and one implied law.

Protocol:

- Each layer has its own operation. `Client.SubmitControl` is the API
  exchange, `System.ApplyControl` the write in the main event log and
  `Control.EntityWrites` (`0x00050001`) the decision in the control
  sequence. The partition `Control` is number 5 of the shared registry.
- Operations include `SubmitControl` (80), `RecoveryCopies` (82),
  `RewrapRecovery` (83), `RetireRecoveryCopies` (84), `ControlStatus` (85),
  `ReadControl` (86),
  `Cluster.RewrapCustody` (27) and `System.RewrapGuardKey` (26).
  `AssignCustodian` (78) was never released and is removed.
- The leader asks a holder for a rewrap. The holder signs the write with the
  proof of a member write, so a redacted verifier can check it.
- The signing inputs and contexts that changed shape have new
  [domain strings](../../spec/index.html#signing-inputs).
  The cluster protocol stays 30 and the block log format stays 5.
- A checkpoint names the block that holds its decision. The leader logs
  `control checkpoint SEQ:DIGEST` at start and after each decision. A worker
  takes a pin at enrolment and never moves it.

Operation:

- Founding sets the worker minimum to `Projection`. Custodians always
  verify history. Standalone custodians receive Core, entitled remote
  workers receive Entities and standbys receive Full.
- A leader founded with a local custodian is entitled to every space and to
  the ingress scope in the founding decision. Admission of any other node
  grants nothing.
- Any participant can request signed control history from the public
  endpoint. A root signer can also export it for offline use. Recovery
  inventory still requires a root signature.
- The browser signs with a root phrase only. The command line builds every
  proposal except the rotation of a recipient, which
  both can build.
