# Signed core replay

## Trust modes

The [verification policy](../../datamodel/control/policy.dm) of the
control state selects the mode. A change applies from the block that
accepts it, so one leadership epoch can span several policies. See
[trust modes](../../spec/index.html#trust-modes). Custody is independent.

The leader authenticates callers and enforces permissions and laws
in both modes. It checks signatures on live core proposals from users,
agents, nodes and workloads, including the permanent-key rules below.
Nodes also sign their reports. The two modes
differ in what an independent reader can require of recorded history.

| Mode | Replay of core writes | Block seal |
| --- | --- | --- |
| `TrustedLeader` | Trust the leader's admission decisions. A reader can replay unsigned history, including migrated account operations. | Last write number and both branch heads. The signature is required only on the block of a leader replacement |
| `VerifiedWrites` | Verify author proofs, signing authority and applicable access rules. Check leader-authored consequences under the seal. | Last write number and both branch heads and the leader's Ed25519 signature |

In `TrustedLeader` the leader still constructs an unsigned core write
for one user request, a Nix store reset. A user signs the write of a
system secret in both modes. See the [write paths](write-paths.md#account-changes).

Both modes check every control decision against the preceding control
state, and every write of the root against its proof. See
[control authorisation](../../spec/index.html#control-authorisation) and
[root write proofs](../../spec/index.html#root-write-proofs).

Only the root can change the mode, in either direction. The block that
the decision opens uses the incoming policy. Its parent fixes the
accepted prefix. An upgrade trusts the existing permanent credentials and
member keys, including migrated passkeys. It cannot establish who made
earlier writes. Review the accepted head and its keys before signing.

An upgrade revokes temporary user and agent signing keys and ends instance
sessions. User and agent read sessions and registered link copies remain.
Fresh proof is required to establish write authority again. Custody
contributions and transfers of key material retain their own checks in
both modes.

## Credentials

Set `SystemConfig.settings.auth.public_origin` to the origin the browser
uses, including a non-default port. The hostname is the WebAuthn relying
party ID. Use HTTPS, or HTTP on `localhost` during development. An
internal listener address or a forwarded header cannot supply this
setting. The [primary](../../rust/crates/primary/README.md) takes
`--origin` at initialisation. Subsequent starts read the committed setting.

**Changing the public origin revokes every live passkey.** Keep the
phrase of a root signer available for recovery. When passkeys exist, the
next event in the same block must be `System.RevokePasskeys`, revoking
the complete set in key ID order. Returning to the previous origin does
not restore them. A verifier uses the origin immediately before each
write, so it can still verify earlier signatures.

For `AdmitAdmin` the [browser](../../frontend-rust/core/src/signing/admin.rs)
derives the signing key of a root signer from the phrase locally. It
signs a new user, administrator grant and permanent credential in a
[`RootWriteProof`](../../datamodel/entities/core/root_bundle.dm).
The proof binds the control head and the previous history of cluster
authorisation (`C`). The author ID is the current `control_seq`. See [root write proofs](../../spec/index.html#root-write-proofs).
`RootAdmins` lists recovery targets after one signer of the root answers
a separate challenge. `RecoverRootAdmin` signs the precise replacement
of an administrator's credentials. Sign in separately after either
write. See [the root](secrets.md#the-root).

User and agent read sessions live in reported. Core signing keys are
independent of these records. The [login service](../../rust/crates/runtime/src/services.rs)
checks a passkey assertion or a native Ed25519 or P-256 signature
against a fresh 32-byte challenge and the public credential in
[UserKey](../../datamodel/entities/core/user_key.dm). The challenge
and proof stay out of the log. A bearer resumes the session.

For an ordinary signed write the browser generates an Ed25519 key pair
and asks a passkey to sign the `EnableWrites` proposal. The private key
stays in memory and can survive reconnection in the same tab. A write
requiring a permanent credential goes directly to the passkey. A native
client can use `P256SigningKey` or Ed25519 `ExternalSigningKey` for
sign-in and write authority, without a WebAuthn ceremony.

The [dispatcher](../../rust/crates/runtime/src/dispatch.rs) authenticates
the caller and sends the write to the [engine](../../rust/crates/engine/src/verifier/admission.rs).
Direct ID lookups follow each temporary key to its permanent parent.
Reverse references enumerate dependants. The engine checks the proof
against staged state before accepting the mutations. The
[synchronous harness](../../rust/crates/engine/src/verifier/submit.rs)
also preflights and replays whole frames for experiments.

## What the worker checks

Start with a trust pin obtained independently: the cluster ID, or the
sequence number and digest of a control checkpoint. The worker replays
the [control sequence](../../spec/index.html#independent-verification)
from its pin with the [control crate](../../rust/crates/control/README.md).
The preceding control state authorises each decision. Every decision
states the operation `Control.EntityWrites`, and the crate refuses any
other value. A decision that changes the leader or the leader's signing
key updates
[`LeaderAssignment`](../../spec/index.html#leadership-and-handover), whose
`resume_from` names the exact preceding block. That decision is the only
write in its block. In VerifiedWrites the
leader signs every block seal. The incoming leader signs the seal of a
leader replacement in both modes. The cluster ID is the control head of
the founding decision, so it fixes the root signers.

A checkpoint shortens the control replay of a worker that follows
projections and of an enrolling node. A worker that follows the core
stream always verifies it from block 1 against a pinned cluster ID.
Custody and the Entities minimum require this automatically.
`--verify-history` requests it locally.

For each [disclosed mutation](../../datamodel/wire/core_stream.dm)
the worker derives the body commitment from `unredacted` and the ordered
`commitments` list. It checks the chain of core event hashes. For a
`System.ApplyControl` write it derives the [effects of the decision](../../datamodel/entities/core/control_write.dm)
from its own state and compares them with the mutations that follow the
decision. The worker keeps the reported head digest for seal checking.

The [proposal](../../datamodel/protocols/common.dm) names the operation
in its header. Check it against the requested action before accepting any
proposal. The signed event header includes this same operation ID.

An ordinary signed write carries a [WriteProof](../../datamodel/wire/authority.dm)
in the event signature slot. The verifier reconstructs the proposal
from the accepted mutations. It restores zero for allocated IDs and
reverses the typed references, prescribed field preservation and custody
transformations specified by the operation. The client encrypts a
workload secret before signing. The secret guard adds the outer seal.

The [proposal digest](../../spec/index.html#write-proofs) binds the
cluster, key ID, header, [signing context](../../spec/index.html#signing-context)
and all proposed mutation hashes in order. Mixed proposals have one proof across both
partitions. The header includes the author, optional workload session,
full operation ID, author time and 8-byte request nonce.

For a user, agent, root or service account proposal that changes
authorisation, the signing context binds the
[authorisation predecessors](../../spec/index.html#authorisation-dependencies).
One digest covers the exact previous history hash of each changed set.
A change in an unrelated space leaves that approval valid.
`UserApproval` also binds the active keys of the target user.
The submission may carry a digest hint for diagnosing stale proposals.
Admission and replay derive the context independently in write order.

The signature method does not enter the proposal digest.
The [verifier](../../rust/crates/engine/src/verifier/proof.rs)
resolves the expected method from the credential.

| Method | Signature input and encoding |
| --- | --- |
| Ed25519 | Sign the 32 digest bytes directly. |
| Native P-256 | Use the proposal digest as the ECDSA digest. An API that hashes internally takes the [preimage](../../rust/crates/auth/src/authority.rs). Store 32-byte big-endian `r` followed by `s` of the same width. |
| WebAuthn ES256 | The challenge is a fresh 16-byte leader prefix followed by the proposal digest. Verify the DER signature over `authenticator_data \|\| SHA256(client_data_json)` using SHA-256. |

The leader consumes the prefix issued for this caller and connection
on the first assertion attempt. It expires after five minutes. Replay
checks the digest in the challenge, the historical origin, relying party
ID hash, user presence and verification, same-origin use and backup flag
consistency. This profile accepts 37 bytes of authenticator data without
extensions. Registration attestation and signature counter tracking are
outside the profile.

The [browser codec](../../rust/crates/datamodel/src/authority/passkey.rs)
selects `WebAuthnCompactV1` only for an exact template match. It retains
any additional JSON fields byte for byte. Other serialisations use
`WebAuthnES256`. The verifier reconstructs compact client data and compares
its hash with the stored one before checking the assertion. The
[event commitment](../../rust/crates/datamodel/src/block_codec.rs)
covers the accepted mutations and the canonical proof. Both WebAuthn
forms commit to the same key ID, signature bytes, authenticator data and
client data hash. A reader can compute a history hash without loading
the historical settings.

Each proof is evaluated immediately before its event. Later events see
earlier changes in the same block. Failure rolls back the whole frame.
Visible permission checks reuse grant and template evaluation, including
denies and delegation. They cover ordinary entity changes, declared file
dependencies, placement and ingress policy. Primary-authored consequences
are constrained by operation shape and visible transition rules. The worker
does not reproduce the scheduler or prove every consequence was emitted.

## Authority paths

Ordinary proposals must meet these requirements on live admission
in both modes. Independent replay enforces them in `VerifiedWrites`.

| Action | Evidence required by authenticated replay |
| --- | --- |
| Found or recover an administrator | At least the threshold of the root signers sign the user and exact credential records in a `RootWriteProof` over the current control head and the previous history of `C`. Creation includes a grant for the built-in administrator template. Recovery requires an existing administrator. Replay checks the proof in both modes. |
| Add or revoke a permanent [UserKey](../../datamodel/entities/core/user_key.dm) | A live permanent key of the same active user signs the change. A temporary write key alone cannot enrol a permanent key. |
| Enable writes | A permanent credential signs the exact [UserSigningKey](../../datamodel/entities/core/user_signing_key.dm) create, including its public key, user, parent and lifetime. Login is a separate reported write. |
| Make an ordinary user write | The temporary Ed25519 key signs the proposal. Check user status, parent credential, key lifetime and permissions at that position. |
| Change grants or grant templates, create a service account or change the public origin | A permanent user key signs the whole proposal. The user also needs the relevant permissions. |
| Approve a user | An administrator’s permanent key signs the decision and any grants, plus a commitment to all live candidate keys in ID order. A different key in a pending request invalidates that signature. |
| Enrol a worker | A user with `node.enrol` signs a [NodeInviteKey](../../datamodel/entities/core/node_invite_key.dm) create. Its holder signs the pending node. An authorised user signs enrolment approval with a permanent key. |
| Delegate to an agent | The owner’s temporary key signs the requested `AgentSigningKey` with the same permanent parent. The agent signs activation with the new key, then signs writes within its delegated permissions. |
| Act as a node or instance | A member signs a node operation. An instance write uses the key bound by its node to an instance session. Check the pinned service account, membership, instance lifetime, session age and grants. The workload client must supply the signing key and produce its own proofs. |

If any mutation needs a permanent key, that key signs the whole
proposal, including any other mutations. A temporary signing key can
still reject a pending user or approve an agent request. The
[selection rule](../../rust/crates/datamodel/src/authority.rs) is shared
by the browser, leader and independent reader. Explicit revocation must
leave an active user with at least one live permanent credential.

Revoking a permanent key invalidates the user and agent signing keys
bound to it immediately. Copies registered through that permanent key
also stop working. Earlier admissions, sibling credentials and read sessions
survive. A separate agent delegation also survives logout of its approver.

**Sign out** attempts `RevokeUserSigningKey` for the local temporary
key, closes the read session with `RevokeSession` and clears local
credentials. Losing a bearer or a private key has no effect on the
other credential's validity. The account page lists signing keys
separately so the user can revoke outstanding keys from another login.

## Copies, approval and recovery

[Copy in the browser](../../frontend-rust/core/src/signing/links.rs)
and the [native client](../../rust/crates/auth/src/authority.rs) generate
a fresh Ed25519 pair locally. The parent record holds the shared policy.
Each URL has a distinct public key registered before the URL is shown.
The private seed stays in the fragment. Use unpadded base64url, 32-byte
cluster IDs and seeds, and unsigned 64-bit big-endian record IDs.

1. The issuer signs `RegisterLinkKey` with a live `UserSigningKey`. The
   signed create has ID zero. The [leader](../../rust/crates/engine/src/permissions/links.rs)
   applies normal admission, including the five-minute window and nonce
   check. It checks authority and parent limits, then assigns a copy ID.
   Each public key is unique across all four copy types. If the receipt
   is lost, register a fresh key. Unused copies consume no uses.
2. For user invitations and recovery, the administrator shares
   `/invite/signed#…` or `/recover/signed#…`. Encode the cluster ID,
   copy ID and seed in order. The recipient signs the operation ID and
   copy ID for [CheckSignedLink](../../spec/index.html#signing-inputs).
   The browser checks the returned cluster ID, copy type, ID and public
   key. For recovery it validates the account and reuses its WebAuthn
   handle. Keep the signed lookup private. The response includes the
   current name for display and the live credentials. It omits the email.
3. The holder signs a fresh `AcceptInvite` or `RedeemRecovery` proposal
   for `SubmitSignedLink`. The parent is the author and the proof selects
   its registered copy. Acceptance creates `User`, `UserProfile` and the
   initial `UserKey`, then counts one use in an adjacent write.
   Recovery consumes the entire recovery record.

In both modes, use requires an open parent and an active issuer with the
required permissions. The immutable issuer record identifies the permanent
credential, which must remain active. Expiry or revocation of the temporary
key alone has no effect on registered copies. Sign-out leaves them usable.

In `VerifiedWrites` authenticated replay
[checks both events](../../rust/crates/engine/src/verifier/authority/links.rs).
A locked user still needs separate approval. The approver must
independently establish whose key they are admitting, for example
by comparing fingerprints out of band. The permanent key signature
binds the exact set of live candidate keys at that position.

**Recovery is never skipped.** An administrator signs creation of the
targeted recovery record. Registration verifies the issuer’s signed key
create. Redemption verifies the holder’s signature and rechecks the
issuer’s authority. It must consume the matching open record, revoke
every live permanent key, add a replacement key and lock the user
in one event. Recovery can also enrol a key for a migrated account
that has none. When cleanup is needed, the leader closes live sessions
and revokes open agent invitations in an immediately following
`System.EndSessions` write. Grants remain. Approval binds the
replacement set before sign-in resumes.

## Node invitations

1. A user with `node.enrol` creates a [NodeInvite](../../datamodel/entities/core/node_invite.dm)
   in either trust mode. Creating a link or choosing **New link**
   generates a fresh Ed25519 pair in the browser. The user's current
   signing key signs a `RegisterLinkKey` proposal creating a
   `NodeInviteKey` with ID zero,
   binding the invite, issuer and copy public key.
   The URL is `https://host/node-invite/#<fragment>`. The fragment holds
   the cluster ID, invitation ID, copy ID and seed,
   in order. Supply the trust pin separately: the cluster ID with
   `--trusted-genesis`, or a control checkpoint with `--trusted-checkpoint`.
   The web endpoint can differ from the WebAuthn relying party host.
2. The installer independently generates the worker’s
   signing, TLS and WireGuard keys.
   The [worker](../../rust/crates/worker/src/enrollment.rs) polls for an
   existing request by TLS identity first. For a new request it checks the
   cluster ID returned by `CheckSignedLink` against the pinned cluster ID.
   A worker that pinned a checkpoint alone compares it with the cluster
   ID of the checkpoint once that is verified.
   It checks the returned copy ID, invitation and public key
   against the fragment before signing.
3. The copy key signs the [EnrollmentRequest](../../datamodel/protocols/client/enrollment.dm)
   for this exact pending node. The parent invite is the author and the
   assigned copy ID selects the verification key. Registration and use
   both require current `node.enrol` permission and an open parent.
   Each successful request consumes one use across all copies in the
   adjacent primary event. Rejection after submission leaves it counted.
4. The node proves its signing key in the log. Its signing key signs
   [`Node.enrollment_signature`](../../datamodel/entities/core/node.dm)
   over the cluster ID, the invitation ID, the signing key, the TLS key
   fingerprint and the WireGuard public key. The primary checks one
   further proof outside the log. The TLS key signs the CSR, whose common
   name is the lowercase hex TLS key fingerprint. The TLS key fingerprint
   uses SHA-256 of DER SubjectPublicKeyInfo.
5. Compare the fingerprint of the node's signing key with the one the
   worker logs before signing approval. It has eight groups of four
   hexadecimal digits and is the name of the pending node. Approval
   preserves the keys on the pending node. The worker checks that the
   control sequence returned by `EnrollmentStatus` extends its trust pin
   and saved decisions. It authenticates a known candidate, verifies the
   greeting and checks the resulting leader key. When replaying history it checks its own keys
   against the approved node before acting on the projection.

The signing key links an active or draining node to its control principal.
A decision changing a shared key updates both records atomically. The
participant keeps its TLS private key locally. A change of leader requires
no reissuance of member certificates.

In `VerifiedWrites` authenticated replay requires both logged signatures
and the enrolment signature of the node. It checks approval
independently. Only the primary sees the CSR. Replay cannot prove
the operator compared fingerprints. Obtain the install link and software
through trusted channels. Check the trust pin independently of the
install command. A party controlling the entire handoff can replace both
pins. The replay verifier derives the WebAuthn origin from cluster history.
A signed invitation alone leaves history verification disabled on a new
worker. The dashboard selects it by default for `VerifiedWrites` clusters.

## Agent request and pickup

Both trust modes use the [same exchanges](../../datamodel/protocols/client/agents.dm).

1. From **Sessions**, the owner can create an invitation or select an
   existing open one. Each fresh URL or prompt registers a new
   `AgentSessionInviteKey`. The fragment is `#invite=ai_` followed by
   the encoded cluster ID, invitation ID, copy ID and seed. An agent
   may save and reuse this URL. All copies share the parent's request
   budget, expiry and revocation.
2. The agent generates its own Ed25519 key pair. The link key
   [signs](../../rust/crates/auth/src/authority.rs) the bytes of
   `OpenDeploy/agent-request/v1`, the cluster ID and the canonical
   `AgentAccessIntent` in order. The intent binds the invite ID, agent
   public key, author time, eight-byte nonce and registered copy ID. `RequestAgentSession`
   carries the intent and signature. The leader verifies them before
   creating a pending session and counting one use. The signature stays
   outside the log. Save the pickup secret and separate inactive bearer.
3. Within ten minutes the owner checks the approval code and signs
   `ApproveAgentKey` with their `UserSigningKey`. The leader matches the
   user and agent public key to the pending request. The new key names
   the owner's permanent credential. The next write in the same block,
   `System.ApproveAgentSession`, records approval.
4. Poll `CollectAgentSession` with the pickup secret. Check the pending
   key, owner and cluster. Within fifteen minutes of approval the agent
   signs activation using its private key. The leader enables the bearer
   in `System.ActivateAgentSession` in the same block.
5. The bearer and signing key each last up to six hours from activation.
   Agent core writes and `RevokeAgentSigningKey` require signatures. The owner
   or agent can end read access separately with `RevokeAgentSession`
   using the authenticated connection alone. Close both to withdraw
   both kinds of access.

## Operational limits

- For signed and unsigned proposals, the [replay rule](../../spec/index.html#replay-protection)
  rejects a second accepted `(author_kind, author, author_time, nonce)`
  in this cluster, including earlier writes in the same block. A refusal
  consumes no request identity. Log recovery restores recent request
  identities. A bare checkpoint excludes proposals authored at or before
  its time until recovery restores the window. After a lost reply, keep the
  proposal unchanged, including its time and nonce. A fresh passkey
  assertion can cover the same proposal. A duplicate is refused without
  returning the original receipt. Check the outcome before generating a
  new nonce, which may apply the change again.

- A proof states an author time that is not after the block clock and at
  most five minutes before it. A write of the root has seven days, so
  its signers can sign at different times. Any intervening control
  decision requires a new proposal. For administrator admission or
  recovery the signers must also review and sign again if `C` changes.
  A browser signs the time the primary issued.
  A node signs a time two seconds before its own clock, because the clocks
  of two machines differ. A node whose clock runs further ahead of the
  primary has its signed writes refused, and it reconnects after each.
- The browser uses the candidate keys returned by the leader. Confirm
  the recipient's fingerprint independently. Keep spare recovery
  credentials.
- In both modes the [worker](../../rust/crates/worker/src/store.rs)
  signs node reports, instance statuses, instance-session creation and
  ACME submissions with its signing key. A co-located
  worker receives an in-memory signer from the primary. The leader signs
  the key inventory of its own node with the same key. Every node signs
  its requests for key material, and the sender signs the transfer.
  Custody minting retains its dedicated signed offer and recovery digest.
  Only a full reader can compare the wrap in the redacted partition
  with that digest.
- The [Rust workload client](../../rust/crates/client/README.md#service-account-writes)
  requests a fresh session with an Ed25519 public key and bearer digest.
  The node signs the creation of that session. The workload uses its private
  key to sign each subsequent core write. A bearer alone still supports
  authorised reads. Both modes require a fresh workload key on every
  new session. An older unkeyed session cannot author a write.
- [Entities mode](../../rust/crates/worker/README.md#core-history-and-custody)
  checks the supplied full node, profile and assigned deployment versions
  against the body commitments derived from core history. This includes
  superseded versions still pinned by instances. The worker is sent every
  version of its own node and takes a changed profile only from an
  `EntityWrites` write, which its author signs over the full node. An
  ordinary supplied projection remains trusted.
- The block clock bounds the author time and determines expiry. A malicious
  leader can withhold, backdate or fork history. A valid prefix gives no
  independent evidence of current time, global agreement or completeness.
  A worker cannot derive the full state root from hidden inputs.
- A trusted client must display and sign the intended operation. The leader
  can deliver browser software. An independently installed client can
  verify the control sequence against a pinned cluster ID. Fetching images,
  other runtime inputs, updates and remote commands has additional trust
  requirements. This feature alone cannot establish that a compromised
  provider cannot execute code on a worker.
- A change of [root signing](../../spec/index.html#control-authorisation)
  requires the root threshold and the threshold of the incoming signers.
  A grantee cannot make it. A change of a [recovery recipient](../../spec/index.html#recovery-recipients)
  takes effect with its decision in both modes, while retained keys
  still lack a copy for it. The key reconciler asks a holder for each
  missing copy, and `root status` shows the coverage. A copy for an
  earlier recipient stays until the root retires it. The client checks
  that the current copy opens first. An old backup retains the recovery copies
  it contained at the time. See [the root](secrets.md#the-root).
- A verified control sequence gives continuity from the pin. It gives
  no proof that a peer disclosed the latest decision. A worker keeps the
  pin it started with.

See the [signed-history tests](../../rust/crates/engine/src/integration/authority.rs),
[proof tests](../../rust/crates/engine/src/integration/authority/proofs.rs),
[Chromium fixture](../../testing-vms-rust/e2e/flows/signed-authority.spec.js)
and [remaining design work](../future-work/user-invite-links.md).
