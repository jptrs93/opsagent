# Signed writes and independent verification

The Rust primary checks sessions and permissions. Members authenticate
their connection. [Redacted history](../../datamodel/wire/core_stream.dm)
drives custody reconciliation. Workers consuming core history check
[disclosed state transitions](../../rust/crates/engine/README.md#redacted-core-state)
before accepting new frames. Rust verifies control signatures, block seals,
mint contributions and primary material transfers. The [signed writer and authenticated verifier](../engineering/signed-core.md)
check the shared proposal digest. The asynchronous primary and browser
support the permanent credential path, signed user invites and recovery.
The [signed copy key create](../engineering/signed-core.md#copies-approval-and-recovery)
commits independently. The holder signs redemption with its assigned ID.
[Node enrolment](../engineering/signed-core.md#node-invitations) uses
the same pattern with separate worker and TLS possession proofs.
Complete machine client coverage and independent freshness remain open.

The following author and seal signature requirements apply in
[VerifiedWrites](../engineering/signed-core.md#trust-by-epoch).
Control successors require signatures in both modes.

## Control signatures

Verify the [control chain](../../datamodel/entities/core/control_record.dm)
from pinned genesis. Each successor has its own signatures over one
canonical statement. Verify them under the preceding policy before
accepting the first block of the new epoch. The leader's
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
opens the reply. Custody material comes from a separate assignment.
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
| Carry forward existing fields | [User approval](../../rust/crates/engine/src/submission/users.rs) preserves credentials. A [secret rename](../../rust/crates/engine/src/submission.rs) preserves the seal. | Use the exact predecessor. Distinguish an instruction to retain a field from clearing it or setting a default. |
| Add specified material | The [keeper](../../rust/crates/auth/src/vault.rs) seals the writer's inner wrap. | Check the writer's content commitment independently of the leader's seal. Check the recovered wrap against its hash when opened. |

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
keeper seal. Preserve the hash for verification. Never log the unsealed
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

In `install_replica_slot` the replica signs
one slot create. The leader can include deletions of superseded slots
in the same event under that signature. The [draft](entity-partitions-and-write-acceptance.md#machine-and-primary-operations)
puts those deletions in an atomic primary-authored companion event.
The current signature covers the proposed create alone.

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
an [independent release](secret-keys-shares-and-keeper.md#releasing-a-version)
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
