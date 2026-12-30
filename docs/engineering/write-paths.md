# Exceptions to the ordinary write path

This is an implementation inventory for cluster protocol 30. See the
[operation registry](../../spec/index.html#b-operation-registry) for the
complete list by operation ID. The [acceptance rules](../../spec/index.html#from-proposal-to-accepted-write)
distinguish changes to a stored event from [additional signing context](../../spec/index.html#signing-context)
and [separate consequences](../../spec/index.html#consequences).

An ordinary caller supplies a proposal header, including the operation
ID and nonce, and an ordered list of mutations. An update supplies the
complete next version. The leader checks it against the preceding state
and stores the proposed value. Where required, the author proves the
proposal. Operation-specific permissions, transition laws and the choice
of signing key are normal parts of admission.

## Account changes

The [account rules](../../spec/index.html#accounts-and-recovery) apply
in both modes. Ordinary human-authored core writes require a signature.
For a rename the owner submits the complete next `UserProfile` through
`EntityWrites`. The version of `User` stays unchanged.
Approval binds the complete user, optional grants and all live candidate
keys. A permanent `UserKey` endorses approval, registration of another
permanent key and explicit permanent key revocation. The
[selection rule](signed-core.md#authority-paths) applies to the whole
proposal.

The client creates a passkey locally. `RegisterUserKey(63)` proposes
the public credential with an endorsement from a live permanent key.
For the retired account and link operation IDs see the
[historical registry](../../datamodel/wire/operation_ids.dm).
Trusted replay accepts
unsigned history. The [format 4 rewrite](../../rust/crates/history-rewrite/README.md)
discards password hashes and omits password-only writes.

The remaining human request for which `TrustedLeader` lets the leader
construct an unsigned core write is `ResetNixStore`.
Its operation-specific authorisation rules still apply.
A [control decision](../../spec/index.html#applying-a-control-write),
including a change of the [root](secrets.md#the-root) or of a control
grant, is a `System.ApplyControl` write in both modes. The decision it
stores states its own operation, `Control.EntityWrites`, and holds the
signatures.

## When the stored mutations differ from the proposal

| Case | Difference |
| --- | --- |
| [ID assignment](../../spec/index.html#assigned-ids) | The leader replaces zero with the next ID in the header and body. In selected operations it also resolves typed references to earlier creates or clones. Ordinary `EntityWrites` forbids these references. |
| [Cross-space moves](../../rust/crates/engine/src/submission/moves.rs) | The caller lists the clone, referring edits and source deletion. The engine checks the exact edits and resolves placeholders. Moving a secret also requires sealing for the new ID. |
| [File placements](../../spec/index.html#file-placement) | Creation allocates one ID for the resource and the following placement. A rename updates only the placement through `EntityWrites`. Deletion removes the placement immediately before its resource. |
| [Secret writes](../../rust/crates/engine/src/submission.rs) | `SecretValue` carries encrypted material separately. The leader adds the guard seal after ID assignment. A replacement targets the content version and can repin deployments and ingresses. |
| [ACME certificate issuance](../../rust/crates/engine/src/operators/certificates/reports.rs) | `AcmeAttemptCertificate` validates the certificate material, seals it as a secret and resolves the attempt's certificate reference. |
| [Control decisions](../../rust/crates/engine/src/control.rs) | `SubmitControl` relays a `ControlWrite` and any optional node admissions. A principal can lead or serve as standby without an enrolled node. The leader stores the decision unchanged as the first mutation of `System.ApplyControl` and adds the [effects](../../datamodel/entities/core/control_write.dm) it derives. A full verifier derives them again and compares. |

**ID allocation.** Twenty-three recorded operation IDs can allocate a fresh
ID for a caller-proposed create or clone. Count the operation in the
proposal header once, even when several exchanges can carry it. Exclude
leader-built writes, system consequences and records keyed by an existing
node or instance.

| Group | Operations |
| --- | --- |
| Documents and moves | `EntityWrites`, `SecretValue`, `DeploymentMove`, `AssetMove`, `PlainValueMove`, `SecretMove` |
| Administration and keys | `AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery`, `RegisterUserKey`, `EnableWrites`, `ApproveAgentKey` |
| Links | `CreateInvite`, `CreateRecovery`, `RegisterLinkKey`, `AcceptInvite`, `RedeemRecovery` |
| Admission | `EnrollmentRequest`, `UserApproval` |
| Cluster | `InstanceSession`, `AcmeAttemptCertificate`, `AcquireCustody`, `RewrapCustody` |

The [proof reconstruction code](../../rust/crates/datamodel/src/authority.rs)
undoes assignments and selected private-partition changes. The
[writer](../../rust/crates/engine/src/writer.rs) checks the proposed
versions and records the accepted mutations. These are distinct from
the wire representation sent to redacted subscribers.

## Special exchanges and evidence

- **Ordinary proofs with special credentials.** The client can send
  a full or compact [passkey proof](../../spec/index.html#passkey-writes).
  Both represent the same signed proposal. For a service account,
  the node signs the creation of the workload's `InstanceSession`.
  The workload signs subsequent proposals with its own key. Both
  modes require these signatures and signatures on node reports,
  instance statuses and ACME submissions.
- **Links.** `CreateSignedLink` carries `CreateInvite` or `CreateRecovery`.
  `SubmitSignedLink` carries `AcceptInvite` or `RedeemRecovery`.
  [Registration of a copy key](../../spec/index.html#link-key-registration)
  is an ordinary signed create before sharing a URL. The holder signs
  `CheckSignedLink` before the leader discloses a recovery target. Enrolment
  also checks the node's certificate request and signing key possession
  proof. An agent signs each session request with its reusable copy key.
- **Login and agents.** `PasskeyLogin` and `KeyLogin` produce reported
  sessions from an ephemeral exchange. `EnableWrites` is a separate
  signed key creation. [`RequestAgentSession`](signed-core.md#agent-request-and-pickup)
  takes a signed intent and returns an inactive bearer and a separate
  pickup secret. The leader verifies the link signature at admission.
  It records the pending session and counts a use. Approval and activation
  each require a signed key mutation. Each has a separate session
  consequence in the same block.
- **Read-session revocation.** The caller supplies a complete update,
  version and nonce. Authentication of the connection suffices in
  both modes. A supplied proof must verify. An agent may read and
  revoke only its own session. Closing the caller's session returns a
  receipt with block metadata alone. Explicit [link and key revocations](../../spec/index.html#independent-revocation)
  use ordinary complete core updates.
- **Root and control.** `AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery`
  and `RetireRecoveryCopies` are [writes of the root](../../spec/index.html#root-write-proofs).
  All four bind the control head. Administrator admission and recovery
  also bind the preceding history of cluster authorisation.
  `RootAdmins`, `RootRecovery` and
  `RecoveryCopies` verify a separate challenge signature of one root
  signer. These exchanges issue no read session. `SubmitControl` takes a
  decision from any caller, because its signatures authorise it.
  A leader replacement is applied offline on the leader's
  host. Leadership transfer, pruning and managed retention have their
  own evidence and ordering rules.
- **Custody.** `AcquireCustody` uses a node signature over a mint
  contribution and recovery commitment, followed by the leader's
  establishment write. `RewrapCustody` starts at the leader. The holder
  answers with a signed create of one recovery copy for the current
  recipient. `AcquirePrimaryMaterial` supplies control material to a
  standby and writes nothing. Secret release has a separate proof and
  does not itself mutate state.
- **Status reports.** `InstanceStatuses` permits multiple consecutive
  versions of the same status in one proposal. The writer checks each
  step. The first status for a node or instance takes the existing
  subject ID.
- **Repository resets.** A user acting in person with `cluster.configure`
  can call `ResetNixStore` with a repository name. The
  leader looks up or creates its generation record and advances the
  version on every accepted request. The client supplies no version,
  nonce or signature. This unsigned core command is unavailable
  under `VerifiedWrites`.

## Leader-generated work

The [system operation registry](../../datamodel/wire/operation_ids.dm)
defines 25 operations. These include bootstrap, control and maintenance,
scheduling and node observations, ACME reconciliation, archive inventory,
asset upload registration and attachment, custody and session changes.
An upload registers unclaimed content before the asset write. Adoption
of that content is a separate consequence.

A signed recovery replaces permanent credentials in core. Where
necessary, the leader follows it with `System.EndSessions` to close
sessions and revoke open agent invitations in the same block.

Invite-use counts, account recovery cleanup, passkey invalidation on
origin change, agent session approval and activation, and retirement
of temporary authority during a trust upgrade follow their triggering
rules. They remain mandatory effects of the corresponding operations.
They are outside the single-record rule for explicit revocation requests.
