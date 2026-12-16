# Key custody in the Rust primary

See [who can open a secret](../../user-docs/src/routes/design/values-and-assets/+page.svelte),
the [stored record](../../datamodel/entities/core/secret.dm) and the
[custody crate](../../rust/crates/custody/README.md) for the two algorithms.
The self-hosted primary also runs the keeper and the initial custodian.
It can decrypt alone in either suite.

## From space creation to a usable key

The [entity write](../../rust/crates/engine/src/submission.rs) accepts all
mutations before running its consequences. The [custody operator](../../rust/crates/engine/src/custody.rs)
reserves a pending epoch in the same block as the space. Cluster genesis
does the same for system ingress and the global space. Membership changes
apply their assignment, pair retirement and rotation consequences inline.

On publication a [remote worker](../../rust/crates/worker/src/custodian.rs)
or the [local custodian](../../rust/crates/runtime/src/secrets/local.rs)
initiates [AcquireCustody](../../datamodel/protocols/cluster/connection.dm).
The colocated participant runs on a later engine turn, even on a primary
installed without a worker. It uses the same mint offers, possession
proofs and recovery envelopes as a remote participant. The managed
bootstrap leaves the primary unassigned.

The [coordinator](../../rust/crates/runtime/src/secrets/acquire.rs)
reserves a pending epoch for one exchange for up to 30 seconds. Other
callers receive a retry delay. Disconnect or timeout releases the
reservation. Confirmation rechecks the assignment, epoch and active root.
The custodian signs its contribution over the signed leader offer,
proof and recovery wrap commitment. The contribution precedes the leader’s
establishment event in the same block. Both suites retain that evidence.
Only TDH2a creates a pair. A request for the current write key returns `Unavailable`
while the latest epoch is pending. Retained values still refer to their
original key IDs.

For an established epoch the primary selects a donor. A remote donor
receives a reverse transfer request and encrypts its contribution for
the new holder. A lost receipt can be resolved from committed state.
If every holder is lost, recover the key from the root copies.

## Trace a write and reveal

1. The [client](../../rust/crates/client/src/secrets.rs) gets the current
   public key for the space, encrypts the value with a fresh DEK and
   wraps the DEK. [SecretValue](../../datamodel/protocols/client/writes.dm)
   carries the encrypted parts. A placement edit preserves the seal.
   A cross-space move first reveals the source to the client.
2. The [runtime](../../rust/crates/runtime/src/dispatch.rs) has the keeper
   seal the wrap against the assigned secret ID and content commitment.
   The [vault](../../rust/crates/auth/src/vault.rs) uses a separate master
   key for primary credentials. Ingress ACME uses system custody.
3. [PrepareReveal](../../datamodel/protocols/client/secrets.dm) identifies
   a version and release context. The client supplies a fresh recipient
   key and request ID. The [runtime](../../rust/crates/runtime/src/secrets.rs)
   opens the keeper seal and coordinates a contribution over the member
   tunnel or uses the local holder. Check eligibility again on a remote
   reply. A release is transient.
4. Standard returns the value encrypted by a custodian that saw the
   plaintext. TDH2a returns two encrypted contributions. The recipient
   verifies both against the same pair, recovers the DEK and opens the value.
   Cryptographic proofs check the computation. Members currently trust the
   primary for key selection and authorisation.

## Membership and recovery

Current self-hosted [admission](../../rust/crates/engine/src/custody.rs)
assigns each admitted worker all spaces and system ingress. A remote [worker](../../rust/crates/worker/README.md#core-history-and-custody)
reconciles keys from redacted history. Compare the assignment, retained
epochs and live pairs with the [reported inventory](../../datamodel/README.md#key-material-report).
Reports contain IDs. They cannot prove possession, deletion or availability.
A missing report differs from an empty report.

[Control-only admission](../../datamodel/entities/core/control_record.dm)
does not confer custody. A standby uses [AcquirePrimaryMaterial](../../datamodel/protocols/cluster/primary.dm)
to provision its own machine slots and copy each live primary share.
Every primary hosts the keeper. A handover between provisioned members
leaves the scope keys, pairs and recovery records unchanged.

On eviction, Standard rotates affected scope keys for future writes.
A former holder with a retained key and old inner wrap can open that value.
TDH2a retires the affected pairs. Other pairs can still open existing
wraps. A retained matching primary share can defeat retirement. Neither
mode retracts plaintext. Rotate an exposed underlying credential.

## The root key

The local credential in `master.key` opens distinct primary and keeper
[machine slots](../../datamodel/entities/core/secret_keyslot.dm).
Root recovery covers both keys and [each retained established epoch](../../datamodel/entities/core/custodial_key_recovery.dm).
The development client presents the code to the primary. See
[root operations](../../rust/crates/runtime/src/root.rs) and
[offline initialisation](../../rust/crates/primary/src/storage.rs).
Online root rotation currently needs a local custodian for every
established epoch. A cluster that relies entirely on remote custodians
would need those holders to prepare replacement recovery envelopes.
Test the restored log with the matching root key and a historical pin.

## Runtime inputs

[Workers](../../datamodel/protocols/cluster/resources.dm) fetch the inputs
pinned by assigned workloads. The [primary](../../rust/crates/engine/src/resources.rs)
authorises exact IDs and versions from the [declared dependencies](../../datamodel/entities/core/deployment.dm)
of each eligible assignment, including a still-running older version.
Ingress certificates have a separate publication check. Eligibility for
the system GitHub token depends on the private source of an assigned
Nix build or GHCR image. The public declaration alone cannot establish it.

The reconciler seals cached values under
its member key. The [worker store](../../rust/crates/worker/src/store.rs)
persists the sealed rows. Test an offline restart, then a cache miss
and reconnect. See [worker recovery](../../rust/crates/worker/README.md#application-and-recovery).

## Checks

Run `cargo test -p custody -p runtime -p worker -p client` in `rust/`
and `./run.sh custody` in [testing-vms-rust](../../testing-vms-rust)
for process and browser coverage. See [independent custody](../future-work/secret-keys-shares-and-keeper.md)
and the [TDH2a diagram](../future-work/secret-key-structure.html) for the
planned trust boundary.
