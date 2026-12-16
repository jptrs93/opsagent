# Independent custody and signed releases

[Self-hosted Rust](../engineering/secrets.md) implements Standard and
TDH2a, local recovery, membership changes and encrypted releases.
The primary holds the first custodian's material and controls admission.
Signed minting and standby provisioning are implemented. Independent
customer provisioning, signed client releases and full verification remain
planned. The [TDH2a diagram](secret-key-structure.html)
shows the intended separation. The [custody crate](../../rust/crates/custody/README.md)
owns the implementation details of both suites.

## Independent provisioning

The [mint contract](../../datamodel/entities/core/custodian_contribution.dm)
applies to both suites. Enrolment binds the signing key. The custodian
checks the signed offer and signs its create. The engine records it and
the establishment as adjacent core events. Full replay checks the two
signatures and recovery wrap commitment. Redacted replay still needs the
corresponding checks. A join or a root
rotation preserves the original mint evidence.

Provision the first custodian under customer control. Authenticate the
scope, key epoch, suite, assignment and endpoints independently of the
primary. Require an authorised change for every holder, including a
replacement identity or personal custodian. Decide who may appoint a
holder, what happens when the last one leaves and how existing holders
can help an offline customer join.

- **Standard** entrusts the entire private key to each designated holder.
  Authenticate the encrypted transfer and proof of possession. Every
  holder that serves a reveal can read that value.
- **TDH2a** requires a matching primary and custodian. Keep the transfer
  between the inviting and joining holders confidential from the primary.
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
commitment to the keeper seal. Preserve the original content binding
through renames and version pins.

## Releasing a version

Sign the cluster, requester and session, purpose, exact version and
content commitment, recipient key, request ID, expiry and observed head.
Authenticate each response against that request and the current
assignment or pair. The [candidate payloads](../../datamodel/proposed/secret_release.dm)
need to cover both suites. Keep the exchange transient. Two custodians
may answer a still-valid request for the same recipient. Local replay
checks cannot guarantee one global release.

### What a custodian verifies

Use [verified core history](signed-writes-and-verification.md#verifier-nodes)
to evaluate effective authority, including delegation, leases, revocations
and service accounts. Require current assignment and the right key epoch.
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

- Complete the [root proof and staged rotation](../../datamodel/protocols/client/bootstrap.dm).
  Keep derivation and symmetric rewrapping on the customer's device.
  Check the entire recovery inventory before confirming a replacement.
  Test interruption, concurrent changes and loss of the old code.
- Implement [primary material transfer](../../datamodel/protocols/cluster/primary.dm)
  and check [standby readiness](primary-replication-and-acceptance-rule.md#secrets)
  at the handover block. Retire obsolete shares on every replica. An old
  backup can preserve a matching pair, join offsets or a recovery path.
- All primary members host the keeper. Its symmetric seal offers a
  fallback for stored wraps only while its key remains secret.
  It cannot protect an inner wrap already observed or a compromised client.
  See [managed service claims](signed-writes-and-verification.md#claims-clients-and-key-custody).
- Measure catch-up, inventory and rotation with explicit holder policies.
  For 1,000 spaces and system custody, one epoch needs 3,003 TDH2a pairs
  with three holders or 100.1 million with 100,000 holders. Worker count
  alone should not determine custody coverage.
