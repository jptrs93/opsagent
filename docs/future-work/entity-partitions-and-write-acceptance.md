# Authored writes, signatures and acceptance

**Draft target for review.** The author signs one ordered write. The
primary proves how it turned that proposal into the accepted mutations.
The block seal commits to the result and the evidence. The primary checks
each write [before accepting it into the pending block](signed-writes-and-verification.md#admission-at-the-primary).
An independent reader checks the same relationship in stream order.

The [Rust implementation](../engineering/signed-core.md) uses the digest
below in the browser, primary and replay reader. The [common protocol](../../datamodel/protocols/common.dm)
defines the positional references. The remaining operation catalogue
includes target rules for incomplete workflows. Never retry a failed
proof against a different interpretation.

## Signature input

Use SHA-256 for `H`, concatenation for `||`, literal ASCII without a
terminator for quoted strings and unsigned fixed-width big-endian
integers for `BE32` and `BE64`. Use the [canonical codec](../../rust/crates/codec/src/lib.rs)
in increasing tag order for `enc`. Reject malformed or noncanonical
records, unknown fields, duplicate fields, invalid unions, extra proof
material and out-of-range integers. Hash bytes directly, never their hex
or JSON representation.

```text
D = H("OpenDeploy/authored-write/v1" || tenant || BE32(stream)
      || BE64(key_id) || nonce || H(E) || flags || admission
      || BE32(count) || M[0] || ... || M[count-1])
```

- `tenant` is the 32-byte pinned founding control statement hash.
  `stream` is the core field tag (3) for `WriteProof`. A write spanning
  both streams repeats the header and proof in two atomic events.
  Each event hashes its own accepted mutations. Only the proposed core
  mutations enter the challenge.
- `E` is the [encoded event header](../../rust/crates/datamodel/src/block_codec.rs)
  with author kind (tag 1), author ID (2), optional session (3), signed
  author time in milliseconds (4, zigzag) and full operation ID (5).
  Require a known, nonzero operation ID. The header is identical on
  proposal and acceptance. Encode the session as a typed numeric
  handle (user 1, agent 2, instance 3). User and agent IDs are the public
  numeric IDs of their reported records. Core binds them through the
  signing keys. Never include a bearer or a pickup secret.
- The operation, author kind and session alternative select exactly one
  key namespace. `key_id` names that record in this tenant. A user key
  enrolment, credential revocation or write activation selects `UserKey`.
  Ordinary user and agent writes select `UserSigningKey` and
  `AgentSigningKey` respectively. An instance uses the signing key
  bound to the named instance session. For a signed invitation or recovery
  it names the `UserInviteKey`, `NodeInviteKey` or `UserRecoveryKey`. The author names
  the parent `UserInvite`, `NodeInvite` or `UserRecovery`. For a member node
  or root it equals the author ID. Reject ambiguous combinations. The
  signer is resolved from the state immediately **before** this write.
- `nonce` is a fresh, nonzero 32-byte random value. `flags` is two bytes,
  a reserved zero followed by the presence of `admission` (0 or 1). An absent field
  contributes zero bytes. A present field contributes exactly 32 bytes
  as defined [below](#identity-and-delegation). The operation determines
  the flags. `count` counts the authored core mutations in order.
- Sign the 32 bytes of `D` as the message with
  [Ed25519](https://www.rfc-editor.org/rfc/rfc8032#section-5.1.6).
  For a WebAuthn credential, use `D` as the challenge. The primary issues
  the single-use nonce for the intended ceremony. Keep the original
  client data, authenticator data and signature. Follow the
  [WebAuthn assertion checks](https://www.w3.org/TR/webauthn-3/#sctn-verifying-assertion)
  with the registered ES256 key, pinned RP ID and origin, presence and
  verification required. Replay checks the assertion and challenge.
  Server-side challenge issuance remains a login-service check.
  HPKE recipient keys have no signing role.

### Mutation and event commitments

Use the [block headers](../../datamodel/block/block.dm) and
[partition rules](../../rust/crates/datamodel/src/redacted.rs) on each
side of acceptance. Let `T` be the encoded mutation header with entity
type, kind, entity ID, resulting version and clone source ID. Omit zero
scalar fields as in the codec. `body(x)` encodes a `MutationBody` with
tag 1 present and payload `x`, including when `x` is empty.

```text
M     = H(H(T) || B)
B     = H(empty)                                          delete
      | H(body(unredacted))                               unsplit
      | split(unredacted, commitments)                    split
split(unredacted, commitments) =
        H("OpenDeploy/parts/v2" || H(body(unredacted)) || commitments)
event = H(H(E) || accepted_M[0] || ... || accepted_M[n-1]
          || H(encoded_event_signature))
```

In [CoreMutation](../../datamodel/wire/core_stream.dm), `unredacted`
contains the complete encoded entity for an unsplit record and the
canonical unredacted partition for a split record. Only a delete omits it.
In the formula, `commitments` concatenates the digests in order, without
a count or length prefix. For a split record, start with `H(redacted)`,
even for an empty redacted partition, then append any custody digests
below. Unsplit records and deletes have an empty list.

Apply the specified substitutions to compute authored
`M` for `D`. Use the actual resolved log record for `accepted_M`. The
signature field contains the complete encoded proof for a proof-bearing
event. Hash its exact bytes once in the event commitment, or the empty
string where absence is allowed. The author's own signature, leader
clock, sequence and block seal are outside `D`.

### Encoding example

For a core `EntityWrites` delete of Space 7 producing version 4, take
user 5, user session 1, time 1700000000000, operation `0x0001001c`,
key 9, tenant bytes `00..1f` and nonce bytes `20..3f` in ascending order.
Both flags are zero. This tests encoding independently of permissions.

```text
E  080110051a0208012080a0abfef962289c8004
T  0808100318072004
M  537cbd4d82a4bf1d372fb640fcd1f637229713c83580c764321b87ec09d05f00
D  ce5e859426b589e8c94eb1463157f8b59b55345dd2f6dcf4d748d01c04df9a56
```

### Time and replay

The [encoding test](../../rust/crates/engine/src/integration/authority.rs)
checks the example. The implementation counts only the core mutations of
a combined operation. Approval, activation or revocation of a read session
may add a reported change. A redacted core reader cannot attest to it.

Use one nondecreasing block time `t`. For ordinary proofs require
`0 ≤ t − author_time ≤ 300000 ms` and a live key at `t`, with expiry
exclusive. A backdated author time cannot revive a key. Never accept a
future-dated revocation as continued authority. Revocation takes effect
at its position in the stream.

A normalized create can be replayed under a new ID. Rust stores a
signer-scoped nonce marker and author time. It rejects duplicates and
uses a conservative cutoff on checkpoint restore. The following additional
receipt cache could support idempotent retries. For every accepted
`D` keep the signing namespace, key ID, nonce and digest within its
tenant and stream through `author_time + 300000` inclusive. Use the copy key’s
namespace and assigned ID for redemption. Reject a second log
entry for the same nonce. An exact network retry can return the original
receipt. Stage this index with the operation and retain unexpired entries
through checkpoint, restart and promotion. Apply additional once-only
checks to pending offers, admissions and pickups. This bounds replay
within one history. [Independent freshness and forks](signed-writes-and-verification.md#freshness)
remain separate problems.

## Assignment and preservation

1. For an allocated create or clone, sign version 1 and ID zero in both
   header and payload. A clone names the real source. For updates and
   deletes sign the actual ID and the next version. Require that the
   predecessor at that ID is live at version `v − 1`. Verify body and
   header agree. Reject version overflow, duplicate targets and extra
   mutations. Only an explicitly ordered reported status batch may
   repeat a target, with consecutive versions checked in order.
2. Allocate the next consecutive ID per type in mutation order. Reserve
   IDs from `2^52` upwards for placeholders. Where the operation allows
   it, reference an earlier create by `2^52 + i`, where `i` is its
   zero-based position among **all** mutations. Check the target type,
   slot, version and bounds. Reject forward references, guessed IDs and
   substitutions outside declared fields. A pin to a new entity uses
   version 1.
3. Keep resolved values in the log. Replay checks allocation and reverses
   just those typed substitutions to reconstruct the proposal. All
   rewritten slots must be visible to the verifier. Preserve slot order
   and private index values. If a required rewrite is hidden, require
   disclosure or reject that operation for this profile.
4. Carry forward a field only where the operation prescribes it. Require
   its canonical absent/default representation on input, then copy from
   the exact predecessor. For a fully preserved redacted partition,
   sign its canonical empty/default encoding and compare the entire
   `commitments` list with the predecessor's. Whole-record edits instead
   sign the complete new partition. There is no discretionary path list,
   per-field hash or general `Retain` in this profile. Clearing and
   preserving must never share an encoding within an operation.
5. Check that applying the forward rules reproduces the accepted result.
   A full reader checks every field. A redacted reader can check equality
   of a whole redacted partition, but cannot infer which of its fields
   changed from a changed digest. Require the full record where a relied-on
   rule needs that distinction. Never accept a leader-supplied digest
   of an alleged proposal as proof of its relationship to the result.

The predecessor is fixed by ID and version within the verified history.
This does not distinguish two forks with different contents at that same
version. A guarantee that a write applies only to a particular observed
history would require an additional state or predecessor commitment.

### Ordinary operations and moves

The [write protocol](../../datamodel/protocols/client/writes.dm) and
[move implementation](../../rust/crates/engine/src/submission/moves.rs)
supply the entity-specific constraints. Unless listed, require exact
content. Check current authority over every target and referenced scope.

| Operation | Authored input and acceptance |
| --- | --- |
| `EntityWrites` | Sign each eligible mutation in full. No references to same-write creates. A pin can name the resulting version of a pre-existing entity updated here. Operator updates to Node omit and preserve `reported.key_material`. Only a node report replaces that inventory. Node admission binds the exact requested machine identity and signing key. |
| `ViewedUpdates` | For invite and recovery revocations change only revocation state. Preserve any stored link secret. Read-session edits preserve bearer material and move to reported. The owner can rename their profile by signing the complete resulting record. Agent approval follows the delegation rule below. Disallow other edits through this shortcut. |
| `RenameAccount` and self-rename via `ViewedUpdates` | Once credentials are separate, sign the full resulting user profile, including the unchanged email. Only the name may change. A full reader checks that restriction. Refuse this form while a writer lacks part of the profile. Never reveal a hidden credential to enable a rename. |
| `ResetNixStore` | Sign the exact generation create or next-version update under the operation's access rule. |
| `DeploymentMove` | Sign any leading grant/template changes removing source references, clone a stopped deployment across spaces, keep the old volume identity (old ID if unset), update address space/ID, volume and network-policy references, then delete the source. Retarget or delete incoming ingresses first. |
| `PlainValueMove`, `AssetMove` | Clone across spaces, allow the specified destination directory, preserve content, rewrite relevant dependency pins and delete the source last. |
| `SecretMove` | Clone a workload secret across spaces with destination placement and fresh encryption. Rewrite deployment and ingress pins. Delete the source last. System secrets cannot move. |

Moves require administrator authority, the current source version fixed by
the final delete, the complete set of required referring edits and no
unrelated changes. Reject historical pins where the move requires the
current version. Full validation can use operational information such as
reported runner status that a core-only worker cannot check.

### Secret writes

- `SecretPlacement` signs each target, next version and new placement
  with `value` and `sealed` absent. Use the ordinary split commitment
  for that blank proposal, without custody digests. Copy the predecessor's
  seal and require an identical `commitments` list. A rename cannot
  change the key epoch.
- For custodial `SecretValue`, `SecretMove` and `AcmeAttemptCertificate`,
  mutation 0 is the secret. Start with the normalized blank proposal
  above. Before encryption set the wrap origin to
  `H("OpenDeploy/custody-origin/v1" || H(E) || BE64(0) || M_blank[0])`.
  Check the scope, suite and current key. Compute
  `C = H(varint(key_id)) || H(encrypted_value) || H(enc(DataKeyWrap))`
  using the minimal unsigned varint and raw encrypted bytes.
- For this mutation only, the authored `B` is `split(unredacted, C)`.
  The accepted `B` is `split(resolved_unredacted, H(redacted) || C)`. The
  keeper seals the inner wrap against the resolved identity and content.
  The last digest in `C` is the stored `wrap_hash`. Check it on opening.
  The public proof binds the encrypted input. It cannot prove that the
  keeper stored a usable wrap or that a move kept the same plaintext.
  Never log plaintext, a plaintext digest or the unsealed inner wrap.
- A `SecretValue` create stands alone. An update can also repin existing
  deployments and ingresses. Include every such repin, move deletion or
  ACME attempt update in `D`. For instance, clone secret 6 at position 0,
  repin deployment 5 to `(2^52, 1)` and delete 6. If the next ID is 12,
  replay restores `(12, 1)` to `(2^52, 1)` in the typed dependency slot.
  Redirecting the pin or changing a private environment index changes
  the signed commitment. ACME uses the attempt's certificate pin.
- The [custody helper](../../rust/crates/datamodel/src/signing.rs)
  currently computes a separate `OpenDeploy/custodial-write/v1` digest.
  This draft uses its mutation rules inside `D`. There is one outer
  author proof. For `CustodialKeyRecovery`, append the digest of each
  encoded wrap to `commitments` in order. Standard has the private
  key wrap. TDH2a has custodian share then primary share.
- A primary-owned `PrimarySealed` system secret binds the final ciphertext
  under primary authorship. A client cannot authenticate a transformation
  from plaintext to opaque ciphertext by signing blank metadata. Exclude
  that client write from the authenticated profile until its approval
  statement and sealing boundary are specified.

## Identity and delegation

### Rust operation mapping

The [client protocols](../../datamodel/protocols/client/authentication.dm)
use `AdmitAdmin` for local root admission, `EnableWrites` for a passkey
delegation, `RegisterUserKey` and `RevokeUserKey` for permanent credentials
and `RevokeSigningSession` for a signed session close. Passkey login and
resume by themselves only establish reported read sessions. The account
rename path signs the complete resulting profile via `ViewedUpdates`.
The primary restores the private handle before checking the signature.

[Signed link exchanges](../../datamodel/protocols/client/links.dm)
carry ordinary signed writes. `CreateSignedLink` submits the user
invite or recovery parent. Nodes use `EntityWrites` for the parent,
the same check and registration operations, then `EnrollmentRequest`.
`CheckSignedLink` checks the signed create without reserving an ID.
After local passkey creation, `RegisterLinkKey` submits the issuer’s
`EntityWrites` create and returns the committed copy ID. The browser
signs `AcceptInvite` or `RedeemRecovery` with that ID and submits it
through `SubmitSignedLink`. For each write use its own
logical operation ID for the digest. An approval or recovery status
change preserves the digest of the predecessor's redacted profile
partition. Revoke old credentials explicitly, in ascending ID order,
on recovery.

Check an admission signature against the authority at admission. A later
revocation leaves admitted users, permanent credentials and grants intact.
The only continuing children of a `UserKey` are the owner's
`UserSigningKey` and `AgentSigningKey` records with that `user_key_id`.
Checking the parent on use enforces the [revocation boundary](user-invite-links.md#what-revoking-a-user-key-affects)
without rewriting child records or traversing past approvals.

A copy key create and its redemption both sign the ordinary `D`.
The issuer signs one create with ID zero and version one. Bind the
parent ID, issuing signing key ID and public key. Recovery also binds the
target user. A node invitation binds the cluster CA fingerprint. Verify the standalone create against the issuer and open
parent at registration. Return the original ID on retry. Reject mixed
or future-dated creates and any second registration of the same public
key. This permanent uniqueness constraint allows the pre-signed
create to predate the normal window and checkpoint cutoff. Verify the
holder’s fresh signature using the assigned key ID. On every use check
the original issuer’s live authority, parent, target, expiry, revocation
and remaining uses.

The [approval digest](../../rust/crates/datamodel/src/authority.rs)
supplements the ordinary challenge.

- `UserApproval` supplies
  `admission = H("OpenDeploy/admit-user/v1" || H(enc(k1)) || ... || H(enc(kn)))`
  for the nonempty set of live candidate `UserKey` records of that user,
  in ascending ID order immediately before the decision. Recompute from
  state. A different set requires another signature. The signed user
  update binds the target and predecessor. Preserve the profile in full.

| Operation | Required authority and effect |
| --- | --- |
| `AdmitAdmin`, `CreateRootAdmin`, `RecoverRootAdmin` | The administrative root bound to pinned genesis signs the complete grant, user and credential changes, without a session. On create, reference the newly created user by position in the grant and keys. On recovery retain the existing administrator's ID and grants, revoke all old credentials and delegations, replace the keys, end reads and restore active status atomically. |
| `RotateRootKey` | Fail closed pending a continuity and lost-key decision. The existing administrator reset path cannot prove continuity. Control succession is a separate protocol. |
| `PasskeyRegister`, `DeletePasskey` | A live permanent credential of the same active user signs the new permanent key or explicit revocation. Verify new registration at enrolment. Reject a temporary key as sole proof. Require immutable public material and owner. |
| `PasskeyLogin` and deferred write activation | A live permanent credential signs the exact temporary key create, including owner, parent, public identifier, public key and expiry. Set the header's user session to that identifier. The primary binds it to a matching read session, new or existing. Read-only login creates no core key. |
| `PasswordLogin`, `ChangePassword`, `ResumeSession` | Legacy password changes and bearer authentication confer no write authority. A resumption proves read access to the primary. A later write still requires a live signing key. |
| Ordinary user or agent write | Resolve the typed key and active owner, match the session and parent, check activation, expiry and revocation. Verify current rights, including denies and the delegated subset for an agent. A valid signature alone grants no permission. |
| `RevokeSession`, `RevokeAgentSession` | Verify the owner's signed revocation of the target session's keys. An agent may revoke only its own session. See [session revocation](#session-revocation). |
| `Logout` | Clears the tunnel binding. The browser requests explicit revocation when the user clicks **Log out**. No core authority follows from the tunnel message. |
| `CreateInvite`, `CreateRecovery` | An authorised user signs the policy, limits and target where applicable. Always verify the administrator's creation of a recovery. Check the matching node and agent invite policies on ordinary entity writes too. |
| `AcceptInvite` | The invitation copy signs the locked user and initial key. Bind new user references by position and consume one shared use in the next event. |
| `EnrollmentRequest` | The registered `NodeInviteKey` signs the pending node. The primary also checks [worker and TLS possession](../engineering/signed-core.md#node-invitations). Approval is a separate signed update. |
| `RedeemRecovery` | Always verify both proofs. Consume the single-use parent for that target, revoke every old credential, install the signed replacements, lock the user and end delegations and reads together. Preserve grants. Require a separate approval to unlock. |
| `UserApproval` | The administrator signs the decision, admission digest and all grant creates. Permit grants only on initial approval. Rejection grants nothing. Recovery approval restores access without changing grants. |
| `RequestAgentSession`, `CreateAgentSession` | A copy or the owner initiates a request. The agent generates its pair locally. A pending request conveys no authority. For write access the owner signs an exact delegation, either directly or at approval via `ViewedUpdates`. Bind owner, permanent parent, session identifier, key, expiry and pickup deadline. Never give the agent the owner's private key. |
| `CollectAgentSession` | The approved agent key signs its own one-time activation before the deadline. Require the signed binding and live parent. Issue the read bearer separately. After activation the delegation has its own lifetime independent of the owner's temporary key. |

For simultaneous sign-in and key creation, allocate a fresh public session
identifier before the challenge. The permanent key signs the **core**
create. The primary separately records the read session in reported.
Likewise the agent signs the core activation and the primary records read
access. A reported row ID, token hash or later change to either cannot
alter the signed core operation.

The [read-session split](user-invite-links.md#session-association-and-verification)
is essential here. The primary checks the connection, public association,
read lifetime and request matching. Key expiry cannot exceed the linked
read lifetime. Core contains the evidence for independent write authority,
including agent activation and revocation. A core reader cannot check
whether a reported read expired early, a reported request was identical
or the primary honoured a logout it never published. The reported head in
a seal commits to the stream without disclosing individual events.

### Session revocation

For [browser logout](user-invite-links.md#browser-logout), the current
signing key signs its own revocation. A user can also sign from another
live session to revoke one of their sessions. The header identifies the
**signing** session. Each signed key update binds the **target** session
by its immutable public identifier, owner and key ID.

Check the signer immediately before the write, so self-revocation works.
Require exactly the live signing keys of the target session. Commit
their core revocations with the reported read-session closure. Subsequent
writes in the same block see the revocations. If there are no live signing
keys, the primary can close the authenticated read session in reported
without a core event.

Loss of a private key or a connection causes no revocation. A bearer
cannot substitute for a required signature. The primary has no authority
to revoke a live signing key on the user's behalf. A core verifier can
check the revocations independently of reported session state.

## Machine and primary operations

For `AcquirePrimaryMaterial` the standby signs the new machine slot with
ID zero. The accompanying retirements must be exactly the old slots for
that standby, purpose and version. Preserve the leader's copy. Recheck
the signed transfer request separately at the primary. `AcquireCustody`
minting retains its dedicated `OpenDeploy/node-write/v1` proof over the
original contribution, including its signed recovery digest. The worker
can verify that proof and the public recovery identity. Comparing the
recovery wrap itself requires full material.

Use `D` for ordinary signed core machine writes. Primary consequences are separate
events with their own operation IDs. Unless an explicit signature is
required below, the verified leader seal authenticates primary authorship.
Validate the leader, operation shape, preconditions, ordering and
completeness of required groups independently. Never extend another
author's mutation list to include a primary decision.

| Operation | Authority, signed input or permitted consequence |
| --- | --- |
| `NodeReport`, `NodeStatus`, `InstanceStatuses` | A current member signs its own exact reported facts or statuses for assigned instances. Check permitted fields. A core Node update and reported status belong to separate events. |
| `InstanceSession` and service-account writes | The assigned node signs the instance, pinned service account, session and public key. Resolve that instance key for subsequent writes. Check membership, instance lifetime, session age and account permissions. Today's combined instance record stays in core until equivalent authority evidence is split out. |
| `AcmeAttemptReport`, `AcmeAttemptFailure`, `AcmeAttemptCertificate` | The assigned issuer signs the exact attempt transition. Success also signs the custodial secret first, for the system scope, and binds its exact pin. Check the assignment and attempt before accepting. |
| `Cluster.AcquireCustody` and `System.AcquireCustody` | The assigned holder signs one contribution create with its reserved offer and recovery wrap hash. Verify the leader's offer over `H("OpenDeploy/custody-mint/v1" \|\| enc(MintTerms))`. The next core event must be the leader's establishment of that epoch, recovery and first pair if applicable. It has no separate event signature. Match both against the reservation and verify the contribution proofs. |
| `AcquirePrimaryMaterial` | Sign the replacement slot create. Validate the implied retirement set against the pre-write state. Only delete previous slots for the same standby, purpose and version. Require the leader to retain a matching copy. |
| `ApplyControl` | Check the signed `H("OpenDeploy/control/v1" \|\| enc(ControlStatement))` under the previous control policy or pinned founder before trusting the new seal. Require the first core event, correct predecessor and only the corresponding membership and slot changes. |
| `BootstrapAccess`, `ProvisionSettings`, `BootstrapCluster` | Genesis only. Match the root commitment, initial configuration, slots, built-in access and initial resources to the authorised bootstrap. No implicit administrative credential. Use root-signed admission for a human administrator. |
| `ConsumeNodeInvite`, `ConsumeUserInvite`, `ConsumeAgentInvite` | Count one use of the matching parent per successful request. Require adjacency within core. If the agent read request moves to reported, keep its signed request evidence in core for independent counting or exclude that counter from the verifier's claim. |
| `EndSessions` | Close only the read sessions required by an authorised operation such as account recovery. Check the affected set against pre-state. This event confers no independent authority to revoke signing keys. |
| `ScheduleInstances`, `ObserveNode` | Permit only legal assignments, lifecycle transitions and observations. A worker checks eligibility and the pinned workload. It need not repeat the scheduling algorithm. |
| `ReconcileCertificates`, `RenewPrimaryCertificate` | Match desired certificate state, scope and permitted attempt lifecycle or the primary's own certificate replacement. |
| `RegisterAssetContent`, `AttachAssetContent`, `ReconcileChunks`, `ArchiveChunks` | Restrict to the content or archive lifecycle. Bind upload ownership, size, digest and expiry. A signed asset reference alone cannot authenticate bytes fetched later without checking their digest. |
| `PrepareCustody` | Restrict assignments, pending keys, pairs, slots and node changes to the permitted provisioning transition. A later join cannot create a new epoch under an old offer. |
| `System.Prune`, `SetManagedRetention` | Reserved [block rules](../../datamodel/block/block.dm). Require explicit leader proofs over `D`. A prune block has one zero-mutation event per stream with matching headers and block time. Managed retention allows exactly one eligible settings update. Reject until supported. |

The [node-specific signature](../../rust/crates/datamodel/src/signing.rs)
for minting covers
`H("OpenDeploy/node-write/v1" || tenant || BE32(operation) || enc(unsigned AuthoredWrite))`.
The complete contribution is public, so a worker can restore ID zero.
Standby slot installation uses the partition commitment in `D`. Keep
the control, offer and transfer signatures separate.

Read operations, polling and transport exchanges do not sign log writes.
For `PrepareReveal` and `RevealSecret` use the separate
[release request](../../datamodel/protocols/client/secrets.dm) and
[request digest](../../rust/crates/custody/src/lib.rs) over the canonical
context and recipient. Bind tenant, requester and proof of authority,
purpose, observed head, time limits, exact secret version and content
hash, recipient key and unique request ID. Check current rights, key
assignment and, for workloads, the assigned deployment version's declared
pin. Verifying this request cannot be replaced with a signature on a
previous write or a bearer alone.

## Verification boundary and checks before integration

Reject unsupported operations and transformations. A redacted verifier
checks the protocol laws needed for its guarantees. It must have all
relevant authority records, including denies. A worker can omit invite
proofs only for inert pending requests where a separate verified decision
binds the complete admitted identity. Always verify recovery. A worker
receiving [full relevant records](../../datamodel/protocols/cluster/connection.dm)
matches the exact versions and commitments before using their private
fields. It cannot establish what an undisclosed environment actually
uses, whether an author trusted the correct person, or whether this is
the freshest history.

Preserve the verified head, control state, allocation counters, authority
and revocation state, current permissions, active replay entries,
relevant predecessors and pinned versions at a trusted checkpoint. Keep
the originating header, ordered mutations, commitments and proofs where
independent later verification is required. A seal or proof hash alone
cannot replace a discarded author signature.

Before enabling the profile, require matching client, writer, full replay
and redacted replay test vectors. Include a grant followed by use and
revocation in one block, failed-operation rollback, replay after restart,
two same-type creates, a moved secret with a redirected pin, a rename with
a changed seal, substituted candidate keys, missing companion events,
and later disclosure of a previously hidden deployment. Independently
review the canonical encodings, special-case inverses and proof domains
before freezing the wire format.
