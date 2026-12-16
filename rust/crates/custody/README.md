# Rust secret custody

Set `--custody standard` (the default) or `--custody tdh2a` at cluster
initialization. [SystemConfig](../../../datamodel/entities/core/system_config.dm)
records the choice. Clients learn it from the scope key exchange. Restarts
and restores use the original suite. Use fresh development data. There is
no migration for older logs or key files.

| Suite | Who opens the value on a session reveal | What happens on eviction |
|---|---|---|
| `standard` | A trusted custodian has the full scope private key. It opens the DEK and value and encrypts the value to the recipient. | Rotate affected scopes for future writes. Retained versions keep their historical key IDs. |
| `tdh2a` | The recipient verifies and combines two partial decryptions from the same pair, then opens the DEK and the value. | Retire the affected pairs and remove the matching primary shares. Other pairs and existing wraps stay valid. |

## Trust boundary

**This self-hosted build can decrypt alone.** The primary hosts the
keeper and initial custodian. It has the whole Standard key or both
initial TDH2a shares. It prefers a connected member for session reveals
and can use its local holder for historical epochs or when no peer is
available. Independent customer provisioning remains future work.

Workers check the cryptographic proofs and authenticate their member
connection. They trust the primary for authorization and key selection.
They consume redacted core history without verifying signatures, continuity,
freshness or forks. A dishonest primary could substitute a key or fabricate
a request. A recipient has no independent proof of who sent a Standard result.
There is no guarantee of secure deletion or exactly-once release. A former
Standard holder can still use a retained key with an unsealed old wrap.
Retained matching TDH2a shares and root recovery copies also matter.

## Common path

- Each space and the system ingress scope have separate [public key
  epochs](../../../datamodel/entities/core/custodial_key.dm). The client
  encrypts a new value with a fresh 32-byte data encryption key (DEK).
  The issuer does the same for an ingress ACME private key. Primary
  credentials use `PrimarySealed` under the primary master key.
- A writer encrypts the DEK to the public scope key. The keeper seals
  the entire inner wrap with its own symmetric key. `CustodialSealed`
  stores the key ID, encrypted value, wrap hash and keeper seal. Neither
  the private key nor the public key is copied onto each secret.
  [Commitments](../datamodel/src/redacted.rs) and the [author
  digest](../datamodel/src/signing.rs) separate authored content from
  the keeper's work. A rename preserves the content. A cross-space move
  requires client decryption and re-encryption under the destination key.
- The requester supplies a fresh recipient key and request ID. The
  primary prepares an exact version, content hash, caller, purpose,
  observed core head and 30-second window. Reverse calls use the existing
  mTLS member tunnel. The engine rechecks entitlement, membership, content,
  expiry and the release source before returning a remote answer. An
  assigned workload node can use its local material for authorized inputs.

## Establishment and recovery

Self-hosted admission assigns each member all spaces and system custody.
[Assignments](../../../datamodel/entities/core/custody_assignment.dm)
are independent of access grants. A designated [worker](../worker/src/custodian.rs)
uses redacted core records to reconcile its local encrypted inventory.
It reports the IDs it holds in `Node.reported.key_material`. Reconnects
reuse intact material. A lost TDH2a share requires a fresh pair.

Each [acquisition](../../../datamodel/protocols/cluster/connection.dm)
starts at the custodian after it sees the committed epoch. The primary
reserves one mint per pending key in memory. It publishes the public
key and recovery together after confirmation. For established keys,
a donor encrypts its transfer to the joining holder. In TDH2a the donor
sends a fresh mask to the primary and the joining holder supplies a
separate offset. Each party proves possession of its new share.

The machine credential opens separate master and keeper [slots](../../../datamodel/entities/core/secret_keyslot.dm).
The root has separate symmetric recovery slots for these two keys and a
[recovery record](../../../datamodel/entities/core/custodial_key_recovery.dm)
per retained established epoch. Offline restore installs fresh machine slots and
establishes fresh TDH2a pairs. See the [independent custody proposal](../../../docs/future-work/secret-keys-shares-and-keeper.md#recovery-and-limits)
for the remaining root protocol work.

## Cryptographic construction under review

Both modes share Ristretto255, SHA-256 commitments, SHA-512 scalar
challenges, HKDF-SHA256 and XChaCha20-Poly1305 with random 24-byte nonces.
The suite participates in key derivation, wrap authentication and the
content commitment. The application checks canonical scalars, rejects
invalid or identity points, and verifies the writer proof before multiplying
an input point by a secret share. [Proofs](src/proof.rs) and
[join](src/join.rs) are shared by Rust and WASM.

In Standard the holder receives the whole scope key encrypted to its
join recipient and proves possession. There is no primary share.
In TDH2a the enrolling holder takes `a − w − u` and the primary takes
`b + w + u`. The offsets cancel component by component. Both parties
prove possession. Only the public points and proofs enter the pair record.

The TDH2a candidate follows [Shoup, section 3.1](https://cic.iacr.org/p/3/2/5/pdf#page=10).
The second base is the Ristretto uniform map of SHA-512 over the fixed
second-generator domain. A writer proves that `R = rG` and `R′ = rG′`
share the same exponent, binding both ciphertexts and the original context.
Each holder proves that `U = xG + yG′` and `W = xR + yR′` use the same
coordinates. The encrypted answer contains W, a challenge and two responses.
A recipient checks both proofs, the roles, the pair identifier and the sum
of the verification points.

For two-of-two interpolation at positions one and two, the stored coordinates
already include the weights 2 and −1. [Tests](src/tests.rs) compare this to
ordinary interpolation. The paper's security analysis does not establish
security of concurrent independent pairs, this join, the envelope composition,
or recovery and erasure. See the [independent design review](../../../docs/security-reviews/secret-custody-independent-review.html).
An independent implementation and cryptography review is still needed.

## Running the checks

Run `cargo test --workspace --locked` in `rust`. Run `./run.sh custody`
in `testing-vms-rust` for native processes and Chromium in both modes.
