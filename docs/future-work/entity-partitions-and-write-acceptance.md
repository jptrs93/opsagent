# Authored writes, signatures and acceptance

**Draft target for review.** The author signs one ordered write. The
primary proves how it turned that proposal into the accepted mutations.
The block seal commits to the result and the evidence. The primary checks
each write [before accepting it into the pending block](signed-writes-and-verification.md#admission-at-the-primary).
An independent reader checks the same relationship in global write order.

The [specification](../../spec/index.html#write-proofs) defines the digest
used by the [Rust implementation](../engineering/signed-core.md). The [common protocol](../../datamodel/protocols/common.dm)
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
D = H("OpenDeploy/authored-write/v3" || tenant
      || BE64(key_id) || H(E) || flags || admission
      || BE32(count) || M[0] || ... || M[count-1])
```

- `tenant` is the 32-byte cluster ID, the control head of the founding
  decision.
  A mixed write has one event and one proposal digest. Both branches
  commit to the complete event hash and position.
- `E` is the [encoded event header](../../rust/crates/datamodel/src/block_codec.rs)
  with author kind (tag 1), author ID (2), optional session (3), signed
  author time in milliseconds (4, zigzag), full operation ID (5) and
  fresh 8-byte request nonce (6).
  Require the proposal's operation ID to match the permitted write.
  Convert the six proposal fields to EventHeader before hashing, with
  the nonce present. Only workloads include their instance session
  in a new proposal. User and agent authors use their distinct kinds
  and the same user ID. Never include a bearer or a pickup secret.
- The operation and author kind select exactly one
  key namespace. `key_id` names that record in this tenant. A user key
  enrolment, credential revocation or write activation selects `UserKey`.
  Ordinary user and agent writes select `UserSigningKey` and
  `AgentSigningKey` respectively. An instance uses the signing key
  bound to the named instance session. For a signed invitation or recovery
  it names the `UserInviteKey`, `NodeInviteKey` or `UserRecoveryKey`. The author names
  the parent `UserInvite`, `NodeInvite` or `UserRecovery`. For a member node
  or root it equals the author ID. Reject ambiguous combinations. The
  signer is resolved from the state immediately **before** this write.
- `flags` is two bytes,
  a reserved zero followed by the presence of `admission` (0 or 1). An absent field
  contributes zero bytes. A present field contributes exactly 32 bytes
  as defined [below](#identity-and-delegation). The operation determines
  the flags. `count` counts all proposed mutations in order.
- Ed25519 signs the 32 bytes of `D` directly. Native P-256 uses `D` as
  its ECDSA digest. WebAuthn ES256 uses the challenge `R || D` with a
  fresh 16-byte prefix `R` from the leader. The [passkey profile](../../spec/index.html#passkey-writes)
  defines exact reconstruction and verification using the public origin
  immediately before the write. The live leader also checks and consumes
  the issued prefix. Login uses an independent 32-byte challenge and
  its assertion stays out of the log. HPKE recipient keys have no
  signing role.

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
          || H(encoded_canonical_proof))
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
signature field contains the stored proof for an ordinary signed event.
Hash its [canonical form](../../spec/index.html#canonical-write-proof),
or the empty string where absence is allowed. The author's own signature, leader
clock, sequence and block seal are outside `D`.

### Encoding example

For a core `EntityWrites` delete of Space 7 producing version 4, take
user 5, no session, time 1700000000000, operation `0x0001001c`,
key 9, tenant bytes `00..1f` and nonce bytes `20..27` in ascending order.
Both flags are zero. This tests encoding independently of permissions.

```text
E  080110052080a0abfef962289c800432082021222324252627
T  0808100318072004
M  537cbd4d82a4bf1d372fb640fcd1f637229713c83580c764321b87ec09d05f00
D  1f2e8bd5e8394213b4878c6fdbcfac32ad2060da17954af444be26cf27f61465
```

### Time and replay

The [encoding test](../../rust/crates/engine/src/integration/authority.rs)
checks the example. The author signs the entire proposal. The leader
commits to all accepted mutations.
A redacted core reader can authenticate the included reported mutations
but lacks the reported history needed to check their predecessors.

Use one nondecreasing block time `t`. For ordinary proofs require
`0 ≤ t − author_time ≤ 300000 ms` and a live key at `t`, with expiry
exclusive. A backdated author time cannot revive a key. Never accept a
future-dated revocation as continued authority. Revocation takes effect
at its global write position.

The [replay rule](../../spec/index.html#replay-protection) covers both
signed and unsigned proposals. The cluster rejects a duplicate
`(author_kind, author, author_time, nonce)`, including an unchanged
proposal with a fresh proof. Rejection does not return a receipt.
Check the outcome before building a new proposal. Rust uses a conservative
cutoff at a materialised checkpoint. `RegisterLinkKey` uses permanent
public key uniqueness instead of the ordinary time window.
[Independent freshness and forks](signed-writes-and-verification.md#freshness)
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
| `RevokeLink` | Update a complete invite or recovery record at its next version. Only the change from Active to Revoked is allowed. The signature binds the entire record, including both partitions where present. |
| Self-rename through `EntityWrites` | Submit the complete user, including the unchanged handle and email. Only the name may change. |
| `ResetNixStore` | In `TrustedLeader` the leader builds the generation create or update after checking access. `VerifiedWrites` requires a signed proposal. |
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
  secret guard seals the inner wrap against the resolved identity and content.
  The last digest in `C` is the stored `wrap_hash`. Check it on opening.
  The public proof binds the encrypted input. It cannot prove that the
  guard stored a usable wrap or that a move kept the same plaintext.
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
  key wrap. TDH2a has custodian share then leader share.

## Identity and delegation

### Rust operation mapping

Both trust modes check signatures on live core proposals from users,
agents, nodes and workloads.
`TrustedLeader` can replay unsigned historical writes. The
[client protocols](../../datamodel/protocols/client/authentication.dm)
use `AdmitAdmin` for local root admission and `PasskeyLogin` or `KeyLogin`
to create a reported read session. `ResumeSession` rebinds an existing
session. [Separate writes](../../datamodel/protocols/client/writes.dm)
authorise temporary keys (`EnableWrites`), manage permanent credentials
(`RegisterUserKey` and `RevokeUserKey`) and revoke temporary keys
(`RevokeUserSigningKey`). A rename submits the complete user via `EntityWrites`.
The owner receives the handle in the user projection.

[Signed link exchanges](../../datamodel/protocols/client/links.dm)
carry ordinary signed writes. `CreateSignedLink` submits the user
invite or recovery parent. Nodes use `EntityWrites` for the parent,
the same check and registration operations, then `EnrollmentRequest`.
`CheckSignedLink` checks the signed create and copy holder proof without reserving an ID.
After local passkey creation, `RegisterLinkKey` submits the issuer’s
signed create with that same operation ID and returns the committed copy ID. The browser
signs `AcceptInvite` or `RedeemRecovery` with that ID and submits it
through `SubmitSignedLink`. For each write use its own
logical operation ID for the digest. An approval or recovery status
change includes the complete user and commits to its actual
profile partition. Revoke old credentials explicitly, in ascending ID order,
on recovery.

Check an admission signature against the authority at admission. A later
revocation leaves admitted users, permanent credentials and grants intact.
The only continuing children of a `UserKey` are the owner's
`UserSigningKey` and `AgentSigningKey` records with that `user_key_id`.
Checking the parent on use enforces the [revocation boundary](user-invite-links.md#what-revoking-a-user-key-affects)
without rewriting child records or traversing past approvals.

Each [copy registration](../../spec/index.html#link-key-registration)
uses an ordinary signed create with ID zero. It binds the parent ID,
issuer's temporary signing key ID and fresh public key. Recovery also
binds the target user. `ClusterIdentity` in the control state binds the
internal cluster CA.
Apply the normal freshness window and permanent public key uniqueness.
For every subsequent use require an active user, active permanent
credential, current authority and open parent. Temporary key expiry
or revocation leaves previously issued copies usable.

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
| `AdmitAdmin`, `RecoverRootAdmin` | At least the threshold of the root signers sign the complete grant, user and credential changes in a [root write proof](../../spec/index.html#root-write-proofs) over the current control head, without a session. On create, reference the newly created user by position in the grant and keys. On recovery retain the existing administrator's ID and grants, revoke all old credentials and delegations, replace the keys, end reads and restore active status atomically. |
| `RewrapRecovery`, `RetireRecoveryCopies` | The root signers sign the exact creates or deletes of recovery copies in a root write proof. |
| `SubmitControl` | A control decision changes the root signers, a recovery recipient or another part of the control state in both modes. It carries its own signatures. See [control authorisation](../../spec/index.html#control-authorisation). |
| `RegisterUserKey`, `RevokeUserKey` | A live permanent credential of the same active user signs the new permanent key or explicit revocation. Keep at least one active credential. Reject a temporary key as sole proof. Require immutable public material and owner. |
| `PasskeyLogin`, `KeyLogin` | Verify a fresh proof of the permanent key, recheck ownership and status, then issue a reported read session. |
| `ResumeSession` | Bind the connection to an existing read session. A bearer alone grants no human signing authority. |
| `EnableWrites` | A permanent key signs the temporary key, lifetime and ownership. |
| Ordinary user or agent write | Resolve the typed key and active owner, check the parent credential, check activation, expiry and revocation. Verify current rights, including denies and the delegated subset for an agent. A valid signature alone grants no permission. |
| `RevokeSession`, `RevokeAgentSession` | End read access without changing signing authority. An agent may revoke only its own session. See [session revocation](#session-revocation). |
| `Logout` | Clears the tunnel binding. The browser requests explicit revocation when the user clicks **Log out**. No core authority follows from the tunnel message. |
| `CreateInvite`, `CreateRecovery` | An authorised user signs the policy, limits and target where applicable. Always verify the administrator's creation of a recovery. Check the matching node and agent invite policies on ordinary entity writes too. |
| `RegisterLinkKey` | Register one copy key before sharing. Return its ID without consuming a use. |
| `AcceptInvite` | The invitation copy signs the locked user and initial key. Bind new user references by position and consume one shared use in the next event. |
| `EnrollmentRequest` | The registered `NodeInviteKey` signs the pending node. The primary also checks [worker and TLS possession](../engineering/signed-core.md#node-invitations). Approval is a separate signed update. |
| `RedeemRecovery` | Always verify both proofs. Consume the single-use parent for that target, revoke all live permanent keys, install the signed replacement and lock the user. The leader ends sessions and revokes open agent invitations via `System.EndSessions` in the same block where needed. Preserve grants. Require a separate approval to unlock. |
| `UserApproval` | The administrator’s permanent key signs activation, the admission digest and all grant creates. Permit grants only on initial approval. Rejection grants nothing. Recovery approval restores access without changing grants. |
| `RequestAgentSession` | Verify the invitation key’s signature on the [request intent](../engineering/signed-core.md#agent-request-and-pickup). Create a pending session with an inactive bearer and count one use. |
| `ApproveAgentKey` | The owner’s temporary key signs the requested agent key, naming its permanent parent. The leader records the matching session approval separately. |
| `CollectAgentSession` | In both modes the approved agent key signs its own activation within fifteen minutes. The leader then activates the bearer. |
| `RevokeUserSigningKey`, `RevokeAgentSigningKey` | Sign the revocation of exactly one owned key. An agent can sign revocation of its own key. |

See the [read-session split](user-invite-links.md#session-association-and-verification).
The primary checks the connection. A core subscriber can verify the
key's authorisation and activation without the reported session.

### Session revocation

The owner or agent proposes a single complete next-version update,
preserving the projected token hash. The leader checks the authenticated
caller and the exact status transition. Neither mode requires a signing
key for closing a read session. This requires no core write. To revoke both kinds of
access the client submits a key revocation and closes the session
separately. A lost reply on either operation does not establish the
outcome of the other.

## Machine and primary operations

`AcquirePrimaryMaterial` writes nothing. The leader checks the signed
[key request](../../spec/index.html#key-material-transfers) of the
standby. `AcquireCustody`
minting retains its dedicated `OpenDeploy/node-write/v1` proof over the
original contribution, including its signed recovery digest. The worker
can verify that proof and the public recovery identity. Comparing the
recovery wrap itself requires full material.

Both modes require signed node reports, instance statuses, ACME
submissions, instance session creation and service-account writes. Use
`D` for ordinary machine proposals. Primary consequences are separate
events with their own operation IDs. Unless an explicit signature is
required below, the verified leader seal authenticates primary authorship.
Validate the leader, operation shape, preconditions, ordering and
completeness of required groups independently. Never extend another
author's mutation list to include a primary decision.

| Operation | Authority, signed input or permitted consequence |
| --- | --- |
| `NodeReport`, `NodeStatus`, `InstanceStatuses` | A current member signs its own exact reported facts or statuses for assigned instances. Check permitted fields. A core Node update and reported status belong to separate events. |
| `InstanceSession` and service-account writes | The workload supplies a fresh Ed25519 public key. The assigned node signs the instance, pinned service account, session and public key. Resolve that instance key for subsequent writes. Check membership, instance lifetime, session age and account permissions. Today's combined instance record stays in core until equivalent authority evidence is split out. |
| `AcmeAttemptReport`, `AcmeAttemptFailure`, `AcmeAttemptCertificate` | The assigned issuer signs the exact attempt transition. Success also signs the custodial secret first, for the ingress scope, and binds its exact pin. Check the assignment and attempt before accepting. |
| `Cluster.AcquireCustody` and `System.AcquireCustody` | The holder, a node whose principal has an entitlement for the scope, signs one contribution create with its reserved offer and recovery wrap hash. Verify the leader's offer over `H("OpenDeploy/custody-mint/v2" \|\| enc(MintTerms))` and its terms against the control state. The next core event must be the leader's establishment of that epoch, recovery and first pair if applicable. It has no separate event signature. Match both against the reservation and verify the contribution proofs. |
| `Cluster.RewrapCustody` | The holder signs the create of one recovery copy for the current custody recipient. Check the recipient reference against the control state. |
| `ApplyControl` | Check the signatures over the [control head](../../spec/index.html#control-digest) against the preceding control state, or the founding decision against the pinned cluster ID, before trusting the new seal. Require the first write of its block, the correct predecessor and exactly the [effects](../../spec/index.html#applying-a-control-write) of the decision. |
| `BootstrapAccess`, `ProvisionSettings`, `BootstrapCluster` | Genesis only. Match the initial configuration, built-in access and initial resources to the authorised bootstrap. No implicit administrative credential. Use root-signed admission for a human administrator. |
| `ConsumeNodeInvite`, `ConsumeUserInvite`, `ConsumeAgentInvite` | Count one use of the matching parent per successful request. Check adjacency for node and user requests. The agent request is in reported and its invitation signature is transient. A core verifier can check the counter transition alone. |
| `EndSessions` | Close only the read sessions required by an authorised operation such as account recovery. Check the affected set against pre-state. This event confers no independent authority to revoke signing keys. |
| `ScheduleInstances`, `ObserveNode` | Permit only legal assignments, lifecycle transitions and observations. A worker checks eligibility and the pinned workload. It need not repeat the scheduling algorithm. |
| `ReconcileCertificates`, `RenewPrimaryCertificate` | Match desired certificate state, scope and permitted attempt lifecycle or the primary's own certificate replacement. |
| `RegisterAssetContent`, `AttachAssetContent`, `ReconcileChunks`, `ArchiveChunks` | Restrict to the content or archive lifecycle. Bind upload ownership, size, digest and expiry. A signed asset reference alone cannot authenticate bytes fetched later without checking their digest. |
| `PrepareCustody` | Restrict pending keys, pairs and node changes to the permitted provisioning transition. A later join cannot create a new epoch under an old offer. |
| `System.Prune`, `SetManagedRetention` | Reserved [block rules](../../datamodel/block/block.dm). Require explicit leader proofs over `D`. A prune block has one zero-mutation event affecting both branches at block time. Managed retention allows exactly one eligible settings update. Reject until supported. |

The [node-specific signature](../../rust/crates/datamodel/src/signing.rs)
for minting covers
`H("OpenDeploy/node-write/v1" || tenant || BE32(operation) || node_write_v1)`.
The [fixed signing fields](../../spec/index.html#signing-inputs) preserve
existing proofs across changes to the proposal envelope.
The complete contribution is public, so a worker can restore ID zero.
Keep the control, offer and transfer signatures separate.

Read operations, polling and transport exchanges do not sign log writes.
Use the separate [transient request](../../spec/index.html#secret-releases)
for reveals and node inputs. Its digest binds the cluster, requester,
operation, observed block, expiry, exact secret version and recipient
key. The leader checks rights and assigned pins. A remote custodian
in `VerifiedWrites` checks the signature, signing authority, custody source
and the material against the exact version's commitments.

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
