# Signed core replay

## Trust by epoch

The [control policy](../../datamodel/entities/core/control_record.dm)
selects one mode for each epoch. Custody is independent.

| Mode | Ordinary core writes | Block seal |
| --- | --- | --- |
| `TrustedPrimary` | The primary authenticates callers and enforces permissions and laws. Author proofs are optional. | Both stream heads, no signature required |
| `VerifiedWrites` | Independent authors supply proofs. Primary consequences are covered by the leader's seal. | Both stream heads and the leader's Ed25519 signature |

Every live successor, including a downgrade, requires authorisation under
the preceding policy. Only its control root can change modes. The first
block of the new epoch uses the incoming policy. Its exact parent fixes the
accepted prefix. An upgrade trusts the existing permanent credentials and
member keys, including migrated passkeys. It cannot establish who made
earlier writes. Review the accepted head and its keys before signing.

An upgrade revokes user and agent signing keys, invalidating their link
copies, and ends instance sessions. User and agent read sessions remain.
Fresh proof is required to establish write authority again. Custody contributions and primary material
transfers retain their own checks in both modes.

## Credentials

On a primary with WebAuthn configured,
choose **Create a passkey administrator with a local root signature** on
the root key page. The [browser](../../frontend-rust/core/src/signing.rs)
checks the founding public key, signs a new user, administrator grant and
ES256 credential locally and submits `AdmitAdmin`. Sign in separately.
The normal root list, reset and password paths still exist, and so does
the passkey a session registers. They cannot bootstrap independently
verifiable write authority.
For an end-to-end check, run [the signed browser fixture](../../testing-vms-rust/README.md#native-and-browser-checks).
It includes a worker pinned before serving starts and checks that the
worker accepts the real browser's history through logout. A second worker
enrols with a signed copy and verifies the history with the supplied pins.

The [asynchronous primary](../../rust/crates/runtime/src/dispatch.rs)
checks each signed write against the [staged engine state](../../rust/crates/engine/src/verifier/admission.rs)
before accepting its mutations. Direct ID lookups follow each temporary
key to its permanent parent. Existing reverse references enumerate
dependants. A separate trust tree would duplicate these indexes. Sealing
and appending the pending block need no second author check. The
[synchronous harness](../../rust/crates/engine/src/verifier/submit.rs)
also preflights and replays whole frames for experiments.

User and agent read sessions live in reported. Their numeric IDs serve
as public handles in core. Bearer hashes, pickup secrets and the read
session records play no part in independent signature verification.
Every passkey is a permanent key: sign-in verifies the assertion against
the [UserKey](../../datamodel/entities/core/user_key.dm) of the credential,
and the user record holds no passkey. An account with only a password
must register a passkey before it can sign. The
[converter of a Go primary](go-primary-migration.md) converts existing
ES256 passkeys without accessing authenticators.
See the [signature input](../future-work/entity-partitions-and-write-acceptance.md#signature-input)
and the [Chromium test](../../testing-vms-rust/e2e/flows/signed-authority.spec.js).

## What the worker checks

Start with a trusted digest of the founding control statement obtained
independently. Each control successor must resume at the preceding accepted
block. The preceding policy authorises the successor. In VerifiedWrites the incoming leader
signs the block seal. For each [core mutation](../../datamodel/wire/core_stream.dm)
the worker derives the body commitment from `unredacted` and the ordered
`commitments` list. It checks the chain of core event hashes and the
binding of the initial administrative root to genesis. It keeps the
reported head digest for seal checking.

A signed write uses [WriteProof](../../datamodel/wire/authority.dm) in the
event signature slot. The [challenge](../../rust/crates/datamodel/src/authority.rs)
binds the cluster, key ID, fresh nonce, author, session, operation, author
time, ordered mutation headers and body commitments. It also covers the
admission digest for a user approval. For allocated
creates and clones, sign ID zero. Replay restores the
proposal from assigned IDs, the typed references supported by the
operation, prescribed preservation and the inner custody commitments.
The block still commits to the complete accepted result. There is no
general field retention instruction. For a workload secret the client
encrypts before signing and the keeper adds the outer seal. A keyed
browser rejects primary-owned `_system` secret writes. The primary
would have to turn the plaintext into a ciphertext that the client
could not independently predict.

The owner signs an Ed25519 delegation with a passkey on the first write
in a tab. The private signing key stays in memory. A reconnect can reuse
it while the tab retains it. Registration of a second passkey requires
endorsement by an existing permanent key. A new browser registration
exports its ES256 public key. This establishes the signer's choice of key.
Authenticator attestation and signature counters are outside this profile.

Each proof is evaluated immediately before its event. Later events see
earlier changes in the same block. Failure rolls back the whole frame.
Visible permission checks reuse grant and template evaluation, including
denies and delegation. They cover ordinary entity changes, declared file
dependencies, placement and ingress policy. Primary-authored consequences
are constrained by operation shape and visible transition rules. The worker
does not reproduce the scheduler or prove every consequence was emitted.

## Authority paths

| Action | Evidence required by authenticated replay |
| --- | --- |
| Found or recover an administrator | The independent administrative Ed25519 key committed by genesis signs the user and exact credential records. Creation includes a grant for the built-in administrator template. Recovery requires an existing administrator. |
| Add or revoke a permanent [UserKey](../../datamodel/entities/core/user_key.dm) | A live permanent key of the same active user signs the change. A temporary write key alone cannot enrol a permanent key. |
| Enable writes | A permanent credential signs the exact [UserSigningKey](../../datamodel/entities/core/user_signing_key.dm) create, including its public key, session association and expiry. It may cover a new read session in the same operation. |
| Write as a user | The temporary Ed25519 key signs the event. Check user status, parent credential, session, key lifetime and permissions at that position. |
| Approve a user | An administrator signs the decision and any grants, plus a commitment to all live candidate keys in ID order. A different key in a pending request invalidates that signature. |
| Enrol a worker | A user with `node.enrol` signs a [NodeInviteKey](../../datamodel/entities/core/node_invite_key.dm) create. Its holder signs the pending node. An authorised user signs the decision on that node. |
| Act as a node or instance | A member signs a node operation. An instance write uses the key bound by its node to an instance session. Check the pinned service account, membership, instance lifetime, session age and grants. The workload client must supply the signing key and produce its own proofs. |

The verifier supports a restricted [WebAuthn assertion](https://www.w3.org/TR/webauthn-3/#sctn-verifying-assertion)
profile. It checks ES256, the signed challenge, local origin and RP ID pins,
user presence and verification, backup flag consistency and a same-origin
client. It accepts no extensions. Registration ceremonies, authenticator
attestation, counters and server-side challenge management belong to the
login service. The library can also allow external Ed25519 credentials.
The worker configuration keeps them disabled.

Revoking a permanent key invalidates the user and agent signing keys
bound to it immediately. Outstanding link copies then fail the live
issuer check. Earlier admissions, sibling credentials and read sessions
survive. A separate agent delegation also survives logout of its approver.

**Sign out** signs revocation of every live user signing key for that
session. The primary closes its reported bearer in the same operation.
A read-only session can close using its bearer. A lost private key,
disconnect or expired tunnel never authorises the primary to revoke
a signing key. If logout cannot be confirmed the browser warns the user,
clears its local state and leaves revocation available from another login.

## Copies, approval and recovery

[Copy in the browser](../../frontend-rust/core/src/signing/links.rs)
and the [native client](../../rust/crates/auth/src/authority.rs) generate
a fresh Ed25519 pair locally. The parent record has an empty `link_key`.
The URL uses `/invite/signed#…` or `/recover/signed#…`. The private seed
and a signed `AuthoredWrite` travel in the fragment. Keep the fragment
private. Copy and preview write nothing to core.

Under `VerifiedWrites` a user who holds a key makes links of this form
alone. Under `TrustedPrimary` the proof is optional: the engine also takes
a link with a `link_key` from such a user, and the browser makes that
form, so an invited user can choose a password.

1. The administrator's `UserSigningKey` signs an ordinary `EntityWrites`
   create of a [UserInviteKey](../../datamodel/entities/core/user_invite_key.dm)
   or [UserRecoveryKey](../../datamodel/entities/core/user_recovery_key.dm)
   with ID zero. It binds the parent ID, issuer and public key. Recovery
   also binds the exact user ID.
2. `CheckSignedLink` checks the signed create, issuer and parent without
   reserving an ID. The browser verifies the issuer signature and creates
   the passkey locally before submitting any write. The browser generates
   the WebAuthn challenge. The primary receives the public credential in
   the signed redemption and does not verify a registration ceremony.
3. `RegisterLinkKey` submits the pre-signed create. The
   [primary](../../rust/crates/engine/src/permissions/links.rs) rechecks
   the live issuer and parent, commits the key and returns its assigned ID.
   A retry for the same copy returns that ID. A public key cannot be
   registered twice, even across invitation and recovery records.
4. `SubmitSignedLink` carries a fresh `AcceptInvite` or `RedeemRecovery`
   write. Its author is the parent. Its `WriteProof.key_id` selects the
   registered copy. Each use still needs a live issuer with administrator
   rights and an open parent. An invitation use has an adjacent primary
   counter update.

If the browser stops after registration, the immutable copy key remains
in core. Registration alone consumes no use, changes no credentials and
grants no access. Only the deferred create may predate the five-minute
window or a checkpoint. Permanent public key uniqueness prevents replay.

Authenticated replay [checks both events](../../rust/crates/engine/src/verifier/authority/links.rs).
With optional invitation proofs, a worker may also accept an unsigned
request for a locked user. It still checks the request
shape, parent, expiry and adjacent usage update.
None of those requests alone admits a principal. A user subsequently signs
the admission. The approver must independently establish whose key they
are admitting, for example by comparing fingerprints out of band.

**Recovery is never skipped.** An administrator signs creation of the
targeted recovery record. Registration verifies the issuer’s signed key
create. Redemption verifies the holder’s signature and rechecks the
issuer’s authority. It must consume the matching open record, revoke
every live old credential, add replacement credentials and lock the user
in one event. The writer ends
sessions in the same block. The grants remain. Approval binds the
replacement set before the user can sign in again.

## Node invitations

1. A user with `node.enrol` creates a [NodeInvite](../../datamodel/entities/core/node_invite.dm)
   with an empty `link_key`. Creating a link or choosing **New link**
   generates a fresh Ed25519 pair in the browser. The user's current
   signing key signs a deferred `NodeInviteKey` create with ID zero,
   binding the invite, issuer, copy public key and cluster CA fingerprint.
   The install URL carries the CA pin and genesis digest in the query
   and the private seed and signed create in the fragment.
2. The installer creates the worker’s TLS, signing and WireGuard keys.
   The [worker](../../rust/crates/worker/src/enrollment.rs) polls for an
   existing request by TLS identity first. For a new request it checks the
   pins and calls `CheckSignedLink` and `RegisterLinkKey`. Registration
   reuses the assigned ID on retry. Only the signed public create travels
   to the primary.
3. The copy key signs the [EnrollmentRequest](../../datamodel/protocols/client/enrollment.dm)
   for this exact pending node. The parent invite is the author and the
   assigned copy ID selects the verification key. Registration and use
   both require a live issuer with `node.enrol` and an open parent.
   Each successful request consumes one use across all copies in the
   adjacent primary event. Rejection after submission leaves it counted.
4. The primary checks two additional proofs outside the log. The worker
   signs the bytes of `OpenDeploy worker enrollment v1` followed by the
   32-byte proposal challenge with its permanent signing key. Its TLS key
   signs the CSR whose single organisational unit contains the lowercase
   hex signing public key. Both displayed fingerprints remain SHA-256 of
   DER SubjectPublicKeyInfo, one for the cluster CA and one for worker TLS.
5. Compare the machine identifier with the worker independently before
   signing approval. Approval preserves the keys on the pending node.
   The worker checks the certificate against the CA pin and its TLS key.
   Before using a snapshot it checks the approved node’s TLS identifier
   and signing key against its own.

Authenticated replay requires both logged signatures even when optional
user invitation checks are off. It checks approval independently. Only
the primary sees the CSR and worker possession proof. Replay cannot prove
the operator compared fingerprints. Obtain the install link and software
through trusted channels. The link supplies the worker’s genesis and
origin pins, so a party controlling the entire handoff could replace them.
Legacy bearer enrolment remains available for unsigned histories.

## Agent request and pickup

1. A write-capable agent generates its Ed25519 pair locally. It includes
   only the public key in the pending session request. A read-only request
   omits it.
2. Within ten minutes the owner signs an [AgentSigningKey](../../datamodel/entities/core/agent_signing_key.dm)
   create. The primary matches its public key to the reported request
   and approves the session atomically. The independent reader checks
   the owner, permanent parent and expiry against core. It cannot see the
   original request.
3. Poll `CollectAgentSession` with the pickup secret. After approval it
   returns the pending public key. The [agent](../../rust/crates/auth/src/authority.rs)
   checks the owner and key, signs its activation and repeats the call
   within fifteen minutes. Only successful collection issues a bearer.
4. Check the activated key, its expiry, parent credential and delegated
   rights on every core write. The primary additionally checks the read
   session. Owner revocation closes the key and session together.

## Operational limits

- The primary and replay reader reject duplicate signer nonces for the
  five-minute submission window. Reopening a materialised checkpoint
  rejects ordinary proofs authored at or before the checkpoint time. Reissue
  an in-flight proposal with a new nonce after reconnecting.
- A proof states an author time that is not after the block clock and at
  most five minutes before it. A browser signs the time the primary issued.
  A node signs a time two seconds before its own clock, because the clocks
  of two machines differ. A node whose clock runs further ahead of the
  primary has its signed writes refused, and it reconnects after each.
- In VerifiedWrites a link the primary redeems and the root reset cannot
  replace the keys of a user, because each is an unsigned core change. In
  TrustedPrimary they revoke every live key of the user.
  A keyed candidate needs signed approval in VerifiedWrites. The browser uses the candidate
  keys returned by the primary. Independent confirmation of the recipient's
  fingerprint remains a separate step. Keep spare recovery credentials.
- A pinned [worker](../../rust/crates/worker/src/store.rs) signs node
  reports, instance-session creation and ACME submissions with its local
  member key. A co-located worker receives an in-memory signer from the
  primary. A standby signs inventory and the replacement keyslot.
  Custody minting retains its dedicated signed offer and recovery digest.
  Only a full reader can compare the wrap in the redacted partition
  with that digest.
- The [Rust workload client](../../rust/crates/client/README.md#service-account-writes)
  requests a fresh session with an Ed25519 public key and bearer digest.
  The node signs the creation of that session. The workload uses its private
  key to sign each subsequent core write. A bearer alone still supports
  authorised reads. Unpinned machines still have transport-authenticated routes. Some
  auxiliary browser operations also still use legacy handlers. In VerifiedWrites
  these routes cannot submit unsigned core changes.
- [Entities mode](../../rust/crates/worker/README.md#core-history-and-custody)
  checks the supplied full node, profile and assigned deployment versions
  against the body commitments derived from core history. This includes
  superseded versions still pinned by instances. An ordinary supplied projection remains trusted.
- The block clock bounds the author time and determines expiry. A malicious
  leader can withhold, backdate or fork history. A valid prefix gives no
  independent evidence of current time, global agreement or completeness.
  A worker cannot derive the full state root from hidden inputs.
- A trusted client must display and sign the intended operation. The current
  primary can handle root codes and deliver client software. Fetching images,
  other runtime inputs, updates and remote commands has additional trust
  requirements. This feature alone cannot establish that a compromised
  provider cannot execute code on a worker.
- The current administrator reset path can replace a lost recovery code
  without its predecessor. Authenticated replay rejects root rotation until
  its continuity and lost-key policy are defined. Control-root replacement
  remains governed by the previous control policy.

See the [signed-history tests](../../rust/crates/engine/src/integration/authority.rs)
and [remaining design work](../future-work/user-invite-links.md).
