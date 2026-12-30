# Rust secret custody

Set `--custody standard` (the default) or `--custody tdh2a` at cluster
initialization. [SystemConfig](../../../datamodel/entities/core/system_config.dm)
records the choice. Clients learn it from the scope key exchange. Restarts
and restores use the original suite. Use fresh development data. There is
no migration for older logs or key files.

| Suite | Who opens the value on a session reveal | What happens when an entitlement loses a scope |
|---|---|---|
| `standard` | A trusted custodian has the full scope private key. It opens the DEK and value and encrypts the value to the recipient. | Rotate affected scopes for future writes. Retained versions keep their historical key IDs. |
| `tdh2a` | The recipient verifies and combines two partial decryptions from the same pair, then opens the DEK and the value. | Retire the affected pairs and remove the matching leader shares. Other pairs and existing wraps stay valid. |

## Trust boundary

**This self-hosted build can decrypt alone.** The leader runs the
[secret guard](../../../spec/index.html#secret-guard) and acts as the
initial custodian: the founding decision holds a
[custody entitlement](../../../spec/index.html#custody-entitlements) of
the leader for every space and for ingress. It has the whole Standard
key or both initial TDH2a shares. It answers a session reveal from this
material and asks no member. Where it lacks the custodian material of a
key, it asks a connected member that holds the key. A standalone custodian follows Core without worker enrolment.

In both modes a remote custodian checks the end requester's signature,
signing authority and exact secret commitments against verified core
history. In `TrustedLeader` it relies on the leader for ordinary write
admission. The leader decides
access. A control decision decides which principal may hold the keys of
a scope. Neither mode alone can establish that the leader has disclosed
the most recent state.

Each contribution to a release names its author and its source and
carries the Ed25519 signature of that principal over the request, the
source, the role, the author and the sealed result. The requester checks
the author against its control state before it decrypts: the leader for
a Leader contribution and for a key of the leader scope, otherwise the
principal of the entitlement that the source names. The crate takes the
signer and the check from its caller, and
[`auth`](../auth/src/custodian.rs) supplies both.

There is no guarantee of secure deletion or exactly-once release. A former
Standard holder can still use a retained key with an unsealed old wrap.
Retained matching TDH2a shares and the recovery copies in the log also matter.

## Common path

- Each space, the ingress scope and the leader scope have separate [public key
  epochs](../../../datamodel/entities/core/custodial_key.dm). The client
  encrypts a new value with a fresh 32-byte data encryption key (DEK).
  The issuer does the same for an ingress ACME private key, in the
  ingress scope. The leader does the same for the cluster credentials,
  in the leader scope, whose key the leader and the standbys hold.
- A writer encrypts the DEK to the public scope key. The secret guard seals
  the entire inner wrap with its own symmetric key. `CustodialSealed`
  stores the key ID, encrypted value, wrap hash and guard seal. Neither
  the private key nor the public key is copied onto each secret.
  [Commitments](../datamodel/src/redacted.rs) and the [author
  digest](../datamodel/src/signing.rs) separate authored content from
  the guard seal. A rename preserves the content. A cross-space move
  requires client decryption and re-encryption under the destination key.
- The requester binds a fresh recipient key, signer, cluster, operation,
  pin, expiry and observed block in the [release digest](../../../spec/index.html#secret-releases).
  The request digest identifies the exchange. After a remote call the
  leader checks the session, the pin, the member and its pair again. A
  workload node whose principal holds an entitlement can use its local
  material for authorised inputs.

## Establishment and recovery

A [custody entitlement](../../../datamodel/control/policy.dm) of the
control state names the scopes whose keys a principal may hold. Only a
control decision changes it, and it is independent of access grants. A
share belongs to one entitlement, or to the leader and the standbys for
a key of the leader scope. A custody context names a principal or an
entitlement and never a node. A [worker](../worker/src/custodian.rs)
whose principal holds an entitlement uses redacted core records to
reconcile its local encrypted inventory.
It reports the IDs it holds in `PrincipalInventory.material`. Reconnects
reuse intact material. A lost TDH2a share requires a fresh pair.

The leader’s custodian runs in the [engine](../runtime/src/secrets/local.rs)
of the leader and keeps its shares in the vault. It makes the same
[decisions](../auth/src/custodian.rs) as the custodian on a worker: which
shares its entitlement asks for, and whether to accept an offer. It
signs a `Cluster.ReportInventory` write as the leader principal.

Each [acquisition](../../../datamodel/protocols/cluster/connection.dm)
starts at the custodian after it sees the committed epoch. The leader
reserves one mint per pending key in memory. It publishes the public
key and recovery together after confirmation. For established keys,
a donor encrypts its transfer to the joining holder. In TDH2a the donor
sends a fresh mask to the leader and the joining holder supplies a
separate offset. Each party proves possession of its new share. The
proof binds the control head, the key, the holder, both points and the
role, so a proof for one entitlement does not verify for another or for
the leader and the standbys, and a leader cannot write a pair again that
a decision retired. The caller gives the head from its own verified
control state. A decision between the offer and the confirmation ends the
attempt, and the custodian asks again under the new head. A Standard mint
makes no pair, and its proof binds the attempt instead of the head. The
specification owns the rules of [custodian pairs](../../../spec/index.html#custodian-pairs).

The independent local storage key seals the local store, which holds the
shares and the guard key versions. The log holds a
[recovery copy](../../../datamodel/entities/core/guard_key_recovery.dm)
of every established guard version and a
[recovery copy](../../../datamodel/entities/core/custodial_key_recovery.dm)
of every retained established epoch. Each [copy](src/recovery.rs) is
sealed to one version of a
[wrapping recipient](../../../datamodel/control/recovery.dm) of the
control state and names that recipient and version: HPKE over X25519
for the custody recipient, X-Wing for the guard recipient. A copy opens
only with the private key of the version it names.

A control decision that gives a recipient another key leaves every copy
in place. For the current version a holder seals a new copy from the
key or the share it holds when the leader asks it over
`Cluster.RewrapCustody`. Under TDH2a the leader supplies the leader
share of the same pair, sealed to the same version. A holder of an
older recovery key can also open a copy on its own device and seal the
material to the current version, with `root rewrap-recovery`. The
functions for both are in [recovery](src/recovery.rs). The
specification owns the rules of [recovery copies](../../../spec/index.html#recovery-copies)
and of [assisted recovery](../../../spec/index.html#assisted-recovery).

A key that no holder can supply comes from its recovery copy. `root
restore-custody` opens the copy on the device of an operator, and the
leader relays the transfer to a principal whose entitlement covers the
scope. This transfer names no sender. The
[custodian](../auth/src/custodian.rs) that asked for the key takes it
where the material matches the established key that its own node holds.
Under TDH2a each join needs a fresh pair. Verifiers retain used points
for each key, including after retirement. Recovery copy retirement
requires a separate root write. The [offline procedure](../../../docs/future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader)
restores a lost leader and unlocks earlier keys.

## Key transfers

[One envelope](src/envelope.rs) carries scope keys, guard versions and
leader shares. The receiver makes a fresh X-Wing recipient key, which
combines X25519 and ML-KEM-768, and signs a
[`KeyRequest`](../../../datamodel/protocols/cluster/connection.dm) with
the signing key of its principal. The request names the control head
that the receiver holds. The sender checks that signature against the
principal in its own verified control state before encapsulating. A
sending holder names its principal and signs the `KeyTransfer` over the
request digest,
encapsulation and encrypted material. The receiver checks that signature
and the request digest before opening. A transfer without a sender is
the form of a holder of a recovery key. Only a custodian that asked for
a custodial key takes one, and a standby refuses it.

Each standby requests missing guard versions individually through
[AcquirePrimaryMaterial](../../../datamodel/protocols/cluster/primary.dm)
and keeps them in its local store under its own machine key. It retains
its own machine keys. It also takes the material of the leader scope and,
under TDH2a, the leader shares of live pairs. Promotion requires all
retained versions, including those needed to open older secrets.

## Cryptographic construction under review

Both modes share Ristretto255, SHA-256 commitments, SHA-512 scalar
challenges, HKDF-SHA256 and XChaCha20-Poly1305 with random 24-byte nonces.
The suite participates in key derivation, wrap authentication and the
content commitment. The application checks canonical scalars, rejects
invalid or identity points, and verifies the writer proof before multiplying
an input point by a secret share. [Proofs](src/proof.rs) and
[join](src/join.rs) are shared by Rust and WASM.

In Standard the holder receives the whole scope key encrypted to its
join recipient and proves possession. There is no leader share.
In TDH2a the enrolling holder takes `a − w − u` and the leader takes
`b + w + u`. The offsets cancel component by component. Both parties
prove possession. Only the public points and proofs enter the pair record.

The TDH2a candidate follows [Shoup, section 3.1](https://cic.iacr.org/p/3/2/5/pdf#page=10).
The second base is the Ristretto uniform map of SHA-512 over the fixed
second-generator domain. A writer proves that `R = rG` and `R′ = rG′`
share the same exponent, binding both ciphertexts and the original context.
Each holder proves that `U = xG + yG′` and `W = xR + yR′` use the same
coordinates. The encrypted answer contains W, a challenge and two responses.
A recipient checks both proofs, the roles, the pair identifier, the
signature of each author and the sum of the verification points.

For two-of-two interpolation at positions one and two, the stored coordinates
already include the weights 2 and −1. [Tests](src/tests.rs) compare this to
ordinary interpolation. The paper's security analysis does not establish
security of concurrent independent pairs, this join, the envelope composition,
or recovery and erasure. See the [independent design review](../../../docs/security-reviews/secret-custody-independent-review.html).
An independent implementation and cryptography review is still needed.

## Running the checks

Run `cargo test --workspace --locked` in `rust`. Run `./run.sh custody`
in `testing-vms-rust` for native processes and Chromium in both modes.
