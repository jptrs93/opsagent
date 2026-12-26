# Independent custody and signed releases

[Self-hosted Rust](../engineering/secrets.md) implements Standard and
TDH2a, local recovery, changes of the holders and encrypted releases.
A [custody entitlement](../../spec/index.html#custody-entitlements) in
control states who may hold the keys of a scope. The leader of a
self-hosted cluster founds with an entitlement for every space and for
ingress, and holds the first custodian's material.
Signed minting, standby provisioning and signed releases are implemented.
Independent customer provisioning and permission checks remain planned. The [TDH2a diagram](secret-key-structure.html)
shows the intended separation. The [custody crate](../../rust/crates/custody/README.md)
owns the implementation details of both suites.

## Independent provisioning

The [mint contract](../../datamodel/entities/core/custodian_contribution.dm)
applies to both suites. The offer binds the principal of the leader, the
leadership epoch, the holder, the scope, the key epoch and the recovery
recipient. The custodian checks the signed offer and signs its create
with the key of its principal. The engine records it and the
establishment as adjacent core events. Full replay checks the two
signatures and the recovery wrap commitment. Redacted replay checks the
offer, the signature of the custodian and the recipient of the recovery
copy. It cannot compare the withheld recovery ciphertext with its hash.
A join or a change of a recovery recipient preserves the original mint
evidence.

Provision the first custodian under customer control. A custodian that
is no node of the cluster is **planned**. It authenticates the scope,
key epoch, suite and entitlement from the control sequence and the key
metadata it has verified, independently of the leader. See
[control, authority and key custody](control-and-custody.md#custody-and-the-boundary-of-control).
Decide how existing holders can help an offline customer join.

- **Standard** entrusts the entire private key to each designated holder.
  Authenticate the encrypted transfer and proof of possession. Every
  holder that serves a reveal can read that value.
- **TDH2a** requires a matching leader share and custodian share. Keep the
  transfer between the inviting and joining holders confidential from the
  leader.
  Verify both public contributions against the unchanged scope key before
  activation. Test interruption, competing joins and readmission after loss.
  Have a cryptographer review the independent pairs, proofs, envelope
  and retirement across epochs. The [earlier review](../security-reviews/secret-custody-independent-review.html#tdh2a)
  explains the limits of the published result.

## Writing and storing a secret

The writer must authenticate the current public key from verified state.
A substituted key defeats either suite. Follow the [signed event](signed-writes-and-verification.md#signed-mutations)
and [proposed commitments](../../datamodel/proposed/secret_keys.dm).
Bind the placement, key ID, encrypted value and exact inner wrap including
the proof. Check the writer's commitment separately from the block's
commitment to the guard seal. Preserve the original content binding
through renames and version pins.

## Releasing a version

The [release protocol](../../spec/index.html#secret-releases) binds the
requester, cluster, operation, exact version, recipient key, expiry and
observed block. The requester can sign directly. The custodian checks
the material against its own history and binds the reply to the request
digest. Two custodians may answer the same valid request for the same
recipient. Local replay checks cannot guarantee one global release.

### What a custodian verifies

Use [verified core history](signed-writes-and-verification.md#verifier-nodes)
to evaluate effective authority, including delegation, leases, revocations
and service accounts. Require a live entitlement that covers the scope
and the right key epoch.
Worker requests must match a pinned workload input or an eligible ingress
publisher. Refuse missing, stale or conflicting evidence. Recheck pending
releases on revocation. Decide how to establish freshness while disconnected.

## ACME certificates

Bind the challenge answer to the designated issuer's signature before
publishers serve it. Bind the issued chain and encrypted internal key to
the same [attempt](../../datamodel/entities/core/acme_issuance_attempt.dm).
Verify current publication and check the recovered key against the
certificate. Former publishers can retain keys they already received.

## Recovery and limits

- A change of the root signers and a change of a
  [recovery recipient](../../spec/index.html#recovery-recipients) are
  separate control decisions. The rotations of a custodial key and of the
  guard key are signed operations of their own. Review their handling of
  interruption, concurrent changes and lost credentials during disaster
  recovery exercises.
- The Rust follower uses [hybrid material transfers](../../datamodel/protocols/cluster/primary.dm)
  and checks [standby readiness](primary-replication-and-acceptance-rule.md#secrets)
  at the handover block. Review recovery after a change of leader and the
  retirement of obsolete shares. An old backup can preserve a matching
  pair, join offsets or a recovery path.
- The leader and every standby run the [secret guard](../../spec/index.html#secret-guard).
  Its symmetric seal protects archived wraps against future quantum
  attacks on the inner encryption only while the guard key remains secret.
  It cannot protect an inner wrap already observed or a compromised client.
  See [managed service claims](signed-writes-and-verification.md#claims-clients-and-key-custody).
- Measure catch-up, inventory and rotation with explicit holder policies.
  For 1,000 spaces and the ingress scope, one epoch needs 3,003 TDH2a pairs
  with three holders or 100.1 million with 100,000 holders. Worker count
  alone should not determine custody coverage.
