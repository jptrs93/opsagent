# Key design

**Status — partly built.** The keys of a node, the scopes and the sealing
of a secret are built. [Key custody](../engineering/secrets.md) describes
the code. [Control, authority and key custody](control-and-custody.md) and
the [specification](../../spec/index.html#control-sequence) are the design
for the root, recovery and transfers of key material. This note keeps the
reasons behind the keys, [what is not built](#what-is-not-built) and the
[open questions](#open-questions).

The design follows five rules.

1. **The cluster sees only public keys of the root.** How the private
   halves are made and stored is the holder's choice.
2. **Signing and recovery use separate keys.** Signing is shared by counting
   signatures. Recovery is shared by splitting a key outside the cluster.
3. **The log holds key material only when it is sealed to a recovery
   recipient.** No machine key opens anything in a backup.
4. **Key material moves in one way.** The sender seals it to a one-time
   key of the receiver.
5. **Every stored secret takes one path.** The system's own credentials
   use the same sealing as the secrets of a space.

## The keys

| Key | Type | Held by | Purpose |
| --- | --- | --- | --- |
| Root signers | Ed25519 or ECDSA P-256, with a threshold | People, on separate devices | Control decisions and writes of the root |
| Custody recovery key | X25519 | Offline | Opens the recovery copies of scope keys |
| Guard recovery key | ML-KEM-768 with X25519 | Offline | Opens the recovery copies of the guard key |
| Node signing key | Ed25519 | Each node | Reports, transfers and, on the leader, block seals |
| Node TLS key | ECDSA P-256 | Each node | Connections between members |
| Node WireGuard key | X25519 | Each node | The workload network |
| Machine key | Symmetric | Each node, never shared | Encrypts the node's local store |
| Scope key | Ristretto255, one per scope and epoch | The custodians of the scope | Opens the data keys of secrets |
| Guard key | Symmetric, versioned | The leader and standbys | Outer layer around every wrapped data key |

The cluster CA and the workload CA are ordinary secrets in the
[leader scope](#scopes).

A signature threshold cannot protect a decryption key, because decryption
has no verifier to count approvals. Each recovery key is therefore a single
key. A group shares one by splitting it with Shamir outside the cluster.

Neither recovery key opens a secret alone, because every secret has
[both layers](#sealing-a-secret). Giving them to different people requires
two people for any recovery. Each key then needs its own backup.

The root takes no part in the rotation of a scope key or of the guard key,
because a recovery copy needs only the public key of its
[recipient](../../spec/index.html#recovery-recipients).

One [phrase](../../spec/index.html#root-bundle-and-phrase) of 24 words
derives a signing key and both recovery keys for a small cluster. The
phrase is always generated, never chosen, so it needs no salt of its own
or password hashing. The cluster cannot tell a phrase from separate keys.
Whoever holds the phrase holds every key it derives.

## Node keys

A node keeps one secret on disk, the [node seed](../../spec/index.html#node-seed),
in `node.seed`. The leader and a worker on the same host share it. The
seed derives the signing key, the TLS key, the WireGuard key and the
machine key.

One seed means that a machine is replaced as a whole. Whoever can read one
key file on a machine can usually read the others. If the seed may have
leaked, evict the node and enrol it again. A certificate renewal keeps the
TLS key. A new algorithm uses a new derivation label with the same seed.

The machine key encrypts what the node holds for others. None of it is part
of the node's identity.

- The scope keys, or shares of them, that the
  [custody entitlement](../../spec/index.html#custody-entitlements) of its
  principal covers.
- The runtime inputs of its workloads.
- On the leader and standbys, the guard key and the leader scope.

A node that loses its local store and keeps its seed asks another holder for
the material. If no holder is left, a root signer supplies it from a
recovery copy. See [assisted recovery](../../spec/index.html#assisted-recovery).

The operator compares the fingerprint of the signing key shown on the
machine with the one on the approval screen. The signing key is the one to
compare because the history checks the node's later signatures against it.
The [enrolment signature](../../spec/index.html#node-enrolment) of the
pending [`Node`](../../datamodel/entities/core/node.dm) covers the TLS key
fingerprint and the WireGuard key, so one comparison vouches for all three
keys. Approval binds the node to the control principal that has its
signing key, if one exists.

## Scopes

A scope key belongs to a scope and an epoch, not to a node. Custodians hold
copies of it under the Standard suite and shares of it under TDH2a.

| Scope | Protects | Holders |
| --- | --- | --- |
| Space | The secrets of one space | Principals whose entitlement covers the space |
| Ingress | Certificate keys issued through ACME | Principals whose entitlement names ingress |
| Leader | The cluster's own credentials | The leader and every standby |

The leader and the standbys hold the leader scope by role, and no
entitlement names it. The role alone gives them no complete key of a
space or of ingress. The leader scope uses the suite of the cluster.
Under TDH2a the leader holds both halves, which gives no extra protection
and keeps one code path. See [sealed secrets](../../spec/index.html#sealed-secrets).

## Sealing a secret

```text
value → data key → scope key (public key) → guard key (symmetric)
```

The writer encrypts the value with a fresh data key and wraps that key to
the public key of the scope. The leader adds the
[guard seal](../../spec/index.html#guard-seal) before it records the write.
This holds for every secret, including the credentials in the cluster
settings and the internal ones. No client sends a secret value in plain
text.

### Post-quantum protection

The guard key is the post-quantum layer. An attacker with an old backup and
a quantum computer can derive scope keys from their public keys, but still
faces the symmetric guard seal.

This decides which recovery copies need a post-quantum scheme.

- **The guard key needs one.** Its recovery copy is in every backup, and
  everything rests on it.
- **Scope keys do not.** Their public keys are in the log. A stronger wrap
  around the private key would protect nothing.

The guard does not protect against the leader, which holds it. A leader
with a quantum computer could read secrets without the custodians. The
claim that a provider cannot read a customer's secrets must state this limit.

### Choice of scheme

ML-KEM-768 with X25519 is the construction known as
[X-Wing](https://datatracker.ietf.org/doc/draft-connolly-cfrg-xwing-kem/).
It holds while either part holds. The IETF research group for cryptography
specifies the same construction as
[MLKEM768-X25519](https://datatracker.ietf.org/doc/draft-irtf-cfrg-concrete-hybrid-kems/),
which is the name used here. Every wrapping key states its scheme, so a
later scheme can replace it.

A recovery copy of the guard key takes about 1.2 KB. The number of copies
is independent of the number of spaces.

## Out of scope: post-quantum connections

TLS and WireGuard keep their classical key exchange in this design. The
guard protects stored secrets only. Someone who records a secret being
written or released could decrypt it later with a quantum computer. The
[transfers of key material](../../spec/index.html#key-material-transfers)
are not exposed, because their envelope is post-quantum itself.

A later change to the TLS key exchange is independent of this design and
needs no history rewrite.

## Out of scope: post-quantum signatures

All signatures and certificates here are classical. A quantum computer could
derive a private key from its public key and then act as a node, a user or
the root. Recording traffic gives no head start, because the forgery
must happen while the key is still trusted. The change can therefore wait,
but it must finish **before** such a computer exists. Afterwards an old
signature cannot approve a new key.

[ML-DSA](https://csrc.nist.gov/pubs/fips/204/final) is the likely scheme. An
ML-DSA-65 signature takes 3,309 bytes and its public key 1,952, against 64
and 32 for Ed25519. The order follows how long each key is trusted.

1. **Root signers.** They are trusted longest and sign rarely, so the size
   matters least. A new signature scheme and a change of the root signers
   are enough.
2. **Node signing keys**, including the leader's block seals. The cost is
   about 3 KB for each block and signed report.
3. **Cluster CA and node TLS keys.** They are internal and short-lived in
   the history, so they can follow library support.
4. **User keys.** Passkeys depend on device and browser vendors.

Old signatures need one more step. A new verifier that starts from genesis
could be shown a different history with forged classical signatures. The
hash chain stays sound, so the root signs the current block hash with the
new scheme while the old signatures can still be trusted. New verifiers
start their trust from that signature.

Every public key states its scheme. Nothing else is prepared for this change.

## What an attacker gains

| Stolen | Gives |
| --- | --- |
| A backup | Metadata and plain values. No secrets, even with a quantum computer. |
| Recorded traffic | Nothing without a quantum computer. With one, the secrets written or released on those connections. |
| Fewer root signers than the threshold | The list of administrators, the key inventory and the sealed recovery copies, without key material |
| The signing threshold | Control of the cluster. Secrets through a new administrator while the leader and custodians are running. A recovery recipient of the attacker's choice, to which holders then seal the keys they hold. |
| One recovery key and a backup | No secrets. The guard recovery key opens them with a quantum computer. |
| Both recovery keys and a backup | Every retained secret |
| The phrase of a cluster with one signer, and a backup | Every retained secret, and control of the cluster |
| A worker | Its own workloads' inputs and the scope keys of its entitlement. The scope keys open nothing in a backup without the guard key. |
| The leader | Its own credentials, and every scope whose keys it holds |

A change of a recovery recipient [takes effect at once](control-and-custody.md#rotation-and-reconciliation).
A deployment that needs a delay arranges it around its signers.

A cluster that must exclude its leader from the secrets of a space gives
the principal of the leader no entitlement for that space.
[Independent custody](secret-keys-shares-and-guard.md) covers what
custodians check before a release.

## What is not built

Each item is **planned**.

- **Restore of a lost leader.** A cluster that loses its leader and has no
  standby cannot be restored. `root replace-leader-identity` refuses a
  machine without the node seed of the leader. See
  [leader identity and root recovery](leader-identity-and-root-recovery.md).
- **A custodian with no node.** A principal holds keys through the node
  that is bound to it. [Control and custody](control-and-custody.md)
  describes a custodian that a customer runs apart from the cluster.
- **A production path for promotion.** The engine and the runtime promote
  a standby in their tests. The node binary starts no follower and no
  command proposes a promotion. See
  [failover and acceptance](primary-replication-and-acceptance-rule.md).
- **Automatic retirement of old recovery copies.** A copy for an earlier
  version of a recipient stays until the root retires it with
  `root retire-recovery-copies`. The evidence that permits an automatic
  retirement is an [open decision](control-and-custody.md#open-decisions-and-checks).
- **Migration of existing clusters.** The
  [history rewrite](../../rust/crates/history-rewrite/README.md), the
  [import of a Go primary](../../rust/crates/primary-migration/README.md)
  and the [conversion of a Go worker](../engineering/go-worker-migration.md)
  stop with one error where they would write the founding decision, key
  material or a node seed. The conversion has to settle the cluster ID,
  which is the control head of the founding decision, and the author
  signatures over the secrets that it seals again.
- **Post-quantum signatures.** See
  [above](#out-of-scope-post-quantum-signatures).
- **Hardware custody of the root.** The model and the verifier accept an
  ECDSA P-256 key of a principal. The commands and the browser make and
  use Ed25519 keys only. A managed service may need a hardware security
  module or a customer's own key service.

## Open questions

- **New keys for an existing node.** A control decision gives a principal
  another signing key, and only a
  [leader replacement](../../spec/index.html#leader-replacement) changes
  the TLS key and the WireGuard key of a node. Which decision approves new
  keys for an enrolled worker, and how does the node prove that it is the
  same machine? The migration needs this.
- **Secret releases.** Should a reveal and a runtime input use the
  envelope of a [key transfer](../../spec/index.html#key-material-transfers)?
  Uniformity favours it, at about 1.1 KB for each release.
- **Timing of post-quantum signatures.** What triggers the move of the root
  signers, and do both schemes sign during the change?
- **Review.** The `x-wing` crate has no independent audit. Who reviews it and
  the envelope before a customer relies on them?
