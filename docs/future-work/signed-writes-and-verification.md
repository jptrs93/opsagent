# Signed writes and independent verification

The Rust primary checks sessions and permissions. Members authenticate
their connection. [Redacted history](../../datamodel/wire/core_stream.dm)
drives custody reconciliation. Workers consuming core history check
[disclosed state transitions](../../rust/crates/engine/README.md#redacted-core-state)
before accepting new frames. Rust verifies control signatures, block seals,
mint contributions and transfers of key material. The [signed writer and authenticated verifier](../engineering/signed-core.md)
check the shared proposal digest. The asynchronous primary and browser
support the permanent credential path, signed user invites and recovery.
The [signed copy key create](../engineering/signed-core.md#copies-approval-and-recovery)
commits independently. The holder signs redemption with its assigned ID.
[Node enrolment](../engineering/signed-core.md#node-invitations) uses
the same pattern with separate worker and TLS possession proofs.
[Agents](../engineering/signed-core.md#agent-request-and-pickup) sign
activation and each core write. [Workloads](../engineering/auth.md#the-session-of-an-instance)
sign their writes under session keys endorsed by their nodes. Independent
freshness remains open.

Both modes require signed live core proposals from users, agents, nodes
and workloads. They also require signatures on node reports, ACME
submissions and control decisions. [VerifiedWrites](../engineering/signed-core.md#trust-modes)
additionally requires independent author verification during replay
and a leader signature on the seal. `TrustedLeader` permits unsigned
history and certain [leader-constructed writes](../engineering/write-paths.md#account-changes).

## Write modes and consumer levels

**Decided on 21 December 2026.** There is no trust mode between
`TrustedLeader` and `VerifiedWrites`. A worker can check a deployment
only if its author signed it and the worker enforces that requirement.
The earlier proposal, `VerifiedProvenance`, left ordinary writes unsigned.
A compromised leader could then fabricate a deployment that declares a
secret, and a custodian could not tell it from an authorised one.

Two independent choices decide what a cluster guarantees.

| Choice | Set by | Values |
| --- | --- | --- |
| Write mode | The [verification policy](../../spec/index.html#trust-modes) in control, from the block of the decision that changes it | `TrustedLeader`, `VerifiedWrites` |
| Consumer level | Each worker or custodian | [Projection, Redacted or Entities](../../rust/crates/worker/README.md#core-history-and-custody), and authenticated replay |

The primary selects the consumer level by default. A worker that must
verify fixes its level locally and rejects any other. A custodian
suspends service when it receives a projection alone. A consumer cannot
check more than the write mode recorded. The verification policy also
records a minimum level for a worker and for a custodian. A worker
refuses to run below it. The check of a member's level by the leader is
**planned**.

Under `VerifiedWrites` each guarantee follows from who verifies.

| Guarantee | Requires |
| --- | --- |
| The leader cannot obtain a secret by requesting it | Custodians apart from the leader verify core history and check each [signed release](../../spec/index.html#secret-releases). **Planned:** for a runtime input they also check the signed deployment version that pins the secret and the node it permits. |
| The leader cannot run its own code on a node | The workers that run workloads use Entities with authenticated replay. They run a deployment version only when a user signed it in full and its executable is fixed by content. |
| Every change can be audited | A verifier holds the full history. |

A runtime secret is released to the node that runs its consumer. A node
on a supplied projection runs whatever the leader sends it with that
secret. The first guarantee therefore covers a runtime secret only on
nodes that meet the second. Redacted alone is insufficient for a worker,
because it still trusts the supplied projection.

### What the guarantees still need

- **Runtime releases.** The custodian check above is the open
  [independent permission check](secret-keys-shares-and-guard.md#what-a-custodian-verifies).
- **Executables fixed by content.** A Nix source names a repository and
  a commit. [`RemoteImage.version`](../../datamodel/entities/core/deployment.dm)
  is a free string. A tag lets the registry replace the bytes, so the
  guarantee needs a digest. A node that fetches a build from a cache
  trusts the keys of that cache.
- **A signing route for every author.** A migrated user without a
  permanent key needs [recovery](user-invite-links.md#redeem). Single
  sign-on is undecided. One option has the identity
  provider's token vouch for a session key by carrying its hash in the
  nonce. That adds the provider to the trust root.
- **Agent keys.** Today a user’s temporary key signs approval of an
  agent key. The agent delegation can outlive the approving key.
  Decide whether approval should require a permanent credential.

### Controlled sources

A signed policy of approved repositories and image keys cannot replace
signed deployments. With an approved executable the leader still chooses
`override_command`, the environment, host mounts, host networking, the
user and the secret pins. Most images contain a shell or an interpreter,
and many runtimes load code named in the environment. Closing these
means signing the whole deployment.

A source policy answers a different question. It limits what a legitimate
author, or a stolen user key, may deploy. Add it later as a law that the
leader and verifiers check. See the [sources item](opendeploy-to-address.md).

### A lighter worker subscription

**Deferred.** Build this only if core history proves too heavy for a
worker or discloses too much to it. The worker receives its projection,
the control sequence, the key history and the author's proof on each
version it runs. It receives no other core history.

A signature proves who wrote a record. It proves nothing about when.
Only the leader's seal states the order, and only a control decision,
signed outside the leader, fixes it. This level therefore claims
authorship alone. It checks no order, permission or freshness.

- **Key history.** It holds the writes to user keys, session keys,
  agent keys and link keys. Under `VerifiedWrites` each carries a proof,
  so the history proves itself from pinned genesis. The primary revokes
  keys in two cases, and each follows from a signed record. The
  revocation on upgrade follows from the control decision that changes
  the write trust.
  [`System.RevokePasskeys`](../engineering/signed-core.md#credentials)
  follows from a change of the public origin, so the key history must
  also carry that settings write.
- **No head in the seal.** A sequence number or hash for the key history
  is assigned by the leader, so it gives nothing against the leader. A
  sequence signed by each author fails too. The holder of a stolen key
  signs an old number and the leader places the write there. A separate
  key stream would lose the order between a revocation and a write in
  one block.
- **Ended and distrusted keys.** A key that expired or was signed out
  has ended. Its writes stay valid. A key named in a control decision
  is distrusted. The worker accepts nothing that traces through it,
  whenever it was signed. The rule needs no notion of earlier or later.
- **The decision.** A control decision carries the list of distrusted
  keys. Every author signature includes the control head. A leader that
  withholds the decision must then withhold every honest write made
  after it. Binding every write to the control head is
  [deferred](control-and-custody.md#open-decisions-and-checks).
- **Endorsement before the decision.** `Endorse` (working name) is a
  mutation holding a header alone. It names an existing retained version
  and leaves the version number unchanged. Its body commitment equals
  that of the version, so the new signature covers the same bytes. An
  update would start a rollout and break every pin. A decision can list
  a key only when no record in use traces through it. This includes the
  admission of another user's key.

An incident runs in three steps. Revoke the key. Endorse the records
that are legitimate and delete or replace the rest. Sign the decision.

Accepted limits: a stolen session key that nobody suspected can be
backdated by a compromised leader. A leader can stop sending to a
worker or show it a different history. Nothing proves the projection.

Not confirmed: a principal signs the decision under a new control
permission, an endorsement requires the permanent key, and signed invite
and recovery links are exempt from the control head.

## Control signatures

Verify the [control sequence](../../spec/index.html#independent-verification)
from a trust pin. Each [decision](../../datamodel/entities/core/control_write.dm)
has its own signatures over its control head. Verify them against the
preceding control state before accepting the block that holds the
decision. The leader's
event and block signatures are distinct from permission to change
control. See the [exact handover rule](primary-replication-and-acceptance-rule.md#acceptance-rule).

## Signed mutations

The author signature binds the change the author authorises.
Use one signature per write, covering the cluster, operation, author,
session when applicable, author time and ordered [authored mutations](../ubiquitous-language.md#writes-and-the-log).
Bind the targets, version preconditions, references and supplied content
or commitments. Make any instruction to preserve a field unambiguous.
The operation itself can prescribe that instruction.

A session signing key authenticates an operation. For a reveal the
signature binds a fresh recipient public key. The matching private key
opens the reply. Custody material comes from a custody entitlement.
These roles are independent of how sessions are organised.

Keep the verification keys and authority history needed for replay.
Validate permission at the applicable point in the ordered history.
The [draft signature input](entity-partitions-and-write-acceptance.md#signature-input)
specifies a local replay window. Independent clock policy, key
replacement and delayed operations still need review.
For deployable content decide who resolves mutable image and branch
names and which digests a worker must check.

## Acceptance

For each operation, specify how the leader resolves each authored mutation
into its accepted version. The block seal binds the accepted result and
the evidence needed to check that resolution. A verifier checks the
signature, the author's authority immediately before the write and the
permitted relationship between proposal and result. Reject unexplained
changes even if the leader signed the block.

| Permitted step | Example | Check |
| --- | --- | --- |
| Assign IDs and resolve references | A [move](../../rust/crates/engine/src/submission/moves.rs) clones a secret and updates deployments that refer to it. | Check the next ID for the type, the create position and every relevant substitution. |
| Carry forward existing fields | A [secret rename](../../rust/crates/engine/src/submission.rs) preserves the seal. | Use the exact predecessor. Distinguish an instruction to retain a field from clearing it or setting a default. |
| Add specified material | The [secret guard](../../rust/crates/auth/src/vault.rs) seals the writer's inner wrap. | Check the writer's content commitment independently of the leader's seal. Check the recovered wrap against its hash when opened. |

**Assignment example.** In a secret move, mutation 0 clones secret 6,
mutation 1 updates deployment 5 to pin the result of mutation 0 at version
1, and mutation 2 deletes secret 6. If the next secret ID is 12, the
accepted deployment pins secret 12. The signature binds the reference to
mutation 0. The leader cannot redirect it to an existing secret.

For a custodial secret move, the [Rust implementation](../../rust/crates/datamodel/src/signing.rs)
restores the placeholder in the unredacted deployment dependency table
and any ingress certificate pins. ID assignment leaves the slot order and
the private environment indexes intact. The digest of the redacted
partition is the same in the authored and accepted versions. Checking
the move also requires comparing the unredacted pins with the predecessor
to ensure that only the permitted pins changed.

The [draft](entity-partitions-and-write-acceptance.md#assignment-and-preservation)
keeps resolved references in the log. Both the logical entity and full
log entity represent that resolved value. Reversing their partition
recovers it. Recovering the authored reference additionally needs the
originating write, assignment rules and operation-specific evidence.

**Secret sealing.** The [Rust custody digest](../../rust/crates/datamodel/src/signing.rs)
binds the placement, key ID, encrypted value and inner wrap hash.
The [block commitment](../../datamodel/block/block.dm) also binds the
guard seal. Preserve the hash for verification. Never log the unsealed
inner wrap or plaintext as evidence of authorship. The seal alone cannot
prove that the right wrap will be recovered. This pattern also applies
to [ACME issuance](../../rust/crates/engine/src/operators/certificates/reports.rs).

### Carrying forward redacted fields

Prefer operation-specific rules. For a secret rename, the client signs
`SecretPlacement`, the target, the version precondition and the new
metadata. The operation requires the leader to copy the predecessor's
seal. The client needs no seal hash or list of retained paths. A verifier
can compare the `commitments` lists across versions. The log can encode the
result in full or as a delta independently of the request.

Defer a general `Retain` instruction unless an operation needs a choice
that its signed inputs cannot otherwise express. Omission alone must
never leave it ambiguous whether the author meant to keep or clear a field.

Keep viewer permissions independent of the partition. The [Rust viewer](../../rust/crates/projection/src/render.rs)
can show a user's name and email while withholding credentials.
[Redacted replay](../../rust/crates/datamodel/src/redacted.rs) also hides
the name and email. A rename then changes part of the redacted partition.
Once credentials are separate, the [draft](entity-partitions-and-write-acceptance.md#ordinary-operations-and-moves)
has the owner sign the complete resulting profile. A full verifier
checks that only the name changed.
A change in the redacted partition digest cannot tell a verifier
which fields changed. Require further evidence if its guarantee depends
on that distinction.

### Primary-authored events

A consequence such as [counting an invite use](../../rust/crates/engine/src/submission/invites.rs)
is an ordinary event authored by the primary. Check its authority and
preconditions separately. Where the protocol requires a companion event,
check its presence, ordering and atomicity. For example, [custody minting](../../rust/crates/engine/src/custody.rs)
pairs the holder's contribution with the leader's establishment event.

## Admission at the primary

**Implemented for signed writes.** The primary relies on its admitted
prefix and a trusted local checkpoint. On restart or promotion, independent
verification of a recovered prefix back to pinned genesis remains a target.
Rebuild derived indexes from that state. A previous leader's seal alone
does not establish the authority of each author.

1. Use [the writer's staged view](../../rust/crates/engine/src/writer.rs)
   immediately before the write. It contains committed state and earlier
   accepted writes in this block. Check the submitting connection where
   required. Resolve the signing record by tenant, kind and ID. Check its
   binding to the author and session, lifetime at block time and continuing
   dependencies. Verify one proof for the entire ordered write. Do this
   before accepting any mutation.
2. Check current grants, denies, delegation, preconditions and mutation
   laws. A candidate grant or key cannot authorise its own creation or
   another mutation in the same write. Use the candidate view for result
   invariants, including references and exact proposal-to-result checks.
3. Stage the write, replay protection, mandatory consequences and
   [index changes](../../rust/crates/engine/src/laws.rs) atomically.
   Discard the operation on rejection, including tentative IDs. If an
   internal failure prevents rollback of a group, abort the pending block.
   Never append half a group.
4. Seal only admitted events. Keep the [commit path](../../rust/crates/engine/src/commit.rs)
   responsible for block integrity, leadership, replication and durability.
   It need not rerun author verification. Independent readers still verify
   their own history. A receipt follows successful commit.

For a user write, resolve `UserSigningKey → UserKey → User`. Verify the
issuer's signature at admission and check the binding, revocation and
active status again on use. An earlier write enabling K can authorise
the next write in this block. Revoking its parent then disables K for
every subsequent write, even with an earlier author time. Earlier valid
writes stand.

Prefer these bounded lookups to a second trust graph. Use
[reverse references](../../rust/crates/engine/src/references.rs) to enumerate dependants
for cleanup and add a lookup by public session identifier for logout.
Looking up just the leaf is sufficient only if every invalidation is
reflected there atomically. Any cache of usable IDs or decoded public
keys must follow the same staging, discard and rebuild rules. Cache
membership alone cannot attest to time or current permissions.

The [native prototype](../../rust/crates/engine/src/verifier/submit.rs)
preflights a frame and replays it on commit. The [ordinary writer](../../rust/crates/engine/src/verifier/admission.rs)
checks the staged key records and proof before accepting each signed write.

## Verifier nodes

A customer verifier starts from pinned genesis or an independently
[trusted checkpoint](write-log-state-hash-and-protocol-version.md#who-vouches).
It checks signed blocks, stream continuity, each relevant write and its
authority in order. A verifier with complete inputs can derive the state
and a [local projection](node-projection-tree.md#the-projection-tree-as-a-local-concern).
A worker receiving projection leaves trusts its distributor. An
[Entities worker](../../rust/crates/projection/README.md#local-worker-projection)
derives those leaves and checks full versions against the body commitments
it derives from core history.
It trusts the supplied history unless authenticated replay is configured. The main
use of [redacted verification](../ubiquitous-language.md#redacted-verification)
is to let the worker verify its own projection. It checks the authority
chain and all decisions on which that projection depends, including
relevant changes originating on other nodes. It can fetch a full version
separately and check it against the commitment in history. If a version
becomes relevant later, check the author's rights as of the original write.

For example, the executing worker checks the file references in its
assigned deployment version. Resolving a peer's address requires facts
about the peer's identity, space and network mode. It requires no access
to the peer's environment. The [entity inventory](redacted-verification-inputs.md#deployment-fields-by-decision)
distinguishes local checks from checking every deployment in the cluster.

A redacted verifier needs every fact used in its decision. Specify which
facts it reads from `unredacted` and which require a full version checked
against the derived body commitment. Include grants, templates,
denies, identity changes, revocations, signing delegations, assignments and
relevant pins and policies. The target verifier needs no reported read
sessions. A digest alone cannot evaluate a hidden rule. Refuse
an [independent release](secret-keys-shares-and-guard.md#releasing-a-version)
if any required fact is unavailable.

### Freshness

Persist the last verified head. A primary can still withhold a newer
revocation or show different histories to different holders. Decide
how independent parties compare heads, how long a checkpoint remains
acceptable, how to report a fork and how to restart after rollback.
A fallback to an unverified source changes the trust boundary.

### Deny rules and omission

Omitting an allow can block access. Omitting a deny can grant access.
Verify completeness of the authority set before evaluating either. For
derived network maps, require enough inputs to reconstruct the decision
or trust the distributor. See [scoped proofs](entity-state-trees.md#proofs-for-a-scoped-reader).

## Claims, clients and key custody

A managed provider controlling the browser code can substitute its own
key or copy a value during a legitimate reveal. A stronger claim needs
independently distributed clients and device keys outside the provider's
web origin. Account recovery and enrolment must preserve that boundary.
A central sign-in alone cannot establish a customer's signing key.

A provider able to place a workload, replace its image or update its
worker can also obtain secrets through authorised execution. Specify
who approves those changes and which code the customer controls before
promising provider exclusion. Root recovery, collusion and previously
delivered values are separate exceptions.
