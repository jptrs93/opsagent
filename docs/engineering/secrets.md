# Key custody in the Rust primary

See [who can open a secret](../../user-docs/src/routes/design/values-and-assets/+page.svelte),
the [stored record](../../datamodel/entities/core/secret.dm) and the
[custody crate](../../rust/crates/custody/README.md) for the two algorithms.
The specification gives the rules of [custody](../../spec/index.html#secret-custody)
and of [control](../../spec/index.html#control-sequence), and the
[terms](../ubiquitous-language.md#secret-custody) are fixed. This
supplement covers how the Rust implementation carries them out and every
operator procedure that uses a `root` command.

The leader of a self-hosted cluster runs the secret guard and, from the
founding decision, a custodian for all spaces and ingress. It can decrypt
alone in either suite.

Every secret takes one path. Its writer seals the value to the key of
its [scope](../../datamodel/control/scope.dm), and the leader adds the
guard seal. The log holds no plain value and no seal that only the
leader's machine opens.

| Scope | Secrets | Holders |
| --- | --- | --- |
| A space | The secrets of that space | The principals whose [custody entitlement](../../datamodel/control/policy.dm) covers the space |
| Ingress | System secrets whose key starts with `internal.acme.cert.` | The principals whose entitlement includes ingress |
| Leader | Every other system secret, including the cluster CA and the workload CA | The leader and the standbys, by role |

## Secret guard

The [secret guard](../../spec/index.html#secret-guard) adds symmetric
protection to the wrapped data key in the block log and backups. Its
purpose is to protect archived wraps even if future quantum computers
can defeat the inner public-key encryption. This depends on the guard
key and its recovery material remaining secret. Copies of the inner
wrap made before sealing or during a release are outside this protection.

The guard key has versions. A [`GuardKey`](../../datamodel/entities/core/guard_key.dm)
states a version and a commitment to the key, and the leader holds the
key itself in its local store. The [vault](../../rust/crates/auth/src/vault.rs)
seals a wrapped data key under the newest established version and opens
it under the version the seal names. The [guard seal](../../spec/index.html#guard-seal)
binds the encrypted wrap to the secret ID and content. Its associated
data starts with the exact bytes `OpenDeploy/keeper/v2`.

The founding block creates version 1 with one
[recovery copy](../../datamodel/entities/core/guard_key_recovery.dm),
sealed to the guard recipient of the [recovery policy](#recovery-recipients).

## From space creation to a usable key

The [entity write](../../rust/crates/engine/src/submission.rs) accepts all
mutations before running its consequences. The [custody operator](../../rust/crates/engine/src/custody.rs)
reserves a pending epoch in the same block as the space. The founding
block does the same for the ingress scope and the leader scope. A
control decision applies its [effects](../../rust/crates/engine/src/control/effects.rs)
in its own write: it binds nodes to principals, retires pairs and
reserves epochs.

The leader holds the leader scope from the founding block. It
[mints the key](../../rust/crates/runtime/src/secrets/leader.rs) alone in
that block and then seals the cluster CA, the leader's cluster
certificate and the workload CA to it, each with its private key. Under
TDH2a the pair of the leader scope names the leader and the standbys as
its holder and no entitlement.

A principal may hold the keys of the scopes that its
[custody entitlement](../../spec/index.html#custody-entitlements) covers,
in every retained epoch. Enrolment creates no entitlement. The founding
decision of the installer gives the leader's principal one for all
spaces and ingress. Every other principal gets one from a
[control decision](#making-a-node-a-custodian).

On publication the custodian of each entitled principal initiates
[AcquireCustody](../../datamodel/protocols/cluster/connection.dm). A
custodian has two hosts and one set of [decisions](../../rust/crates/auth/src/custodian.rs):
which shares its entitlement asks for, whether a mint or join offer is
the one it asked for, and to whom it gives a share.

| Node | Host | Custody records | Shares | Exchange |
| --- | --- | --- | --- | --- |
| A worker | The [worker](../../rust/crates/worker/src/custodian.rs) | Its stored redacted history | Its own store, under the machine key of its seed | Over its connection |
| The leader | The [engine](../../rust/crates/runtime/src/secrets/local.rs) of the leader's node | The state of the engine | The vault | A call to the coordinator |

The custodian of the leader runs wherever the leader's principal holds
an entitlement, also on a leader installed with `--no-local-worker`. The
worker of the leader's node never runs a custodian. The leader's
custodian moves one key in an engine turn, ahead of the requests of that
turn. It mints a pending key and joins an established one from a
connected holder. A join that finds no holder is tried again after two
seconds.

A node states its key inventory in its own signed `NodeReport`. The
leader does the same for its node, in the block of the acquisition.
Under Standard a custody write updates no node. Under TDH2a it keeps
the leader shares of the leader's node, because a pair and its leader
share change together. A verifier refuses a custody write that updates
a node other than its author's.

The [coordinator](../../rust/crates/runtime/src/secrets/acquire.rs)
reserves a pending epoch for one exchange for up to 30 seconds. Other
callers receive a retry delay. Disconnect or timeout releases the
reservation. Confirmation rechecks the entitlement, the epoch, the
control head and the current custody recipient. The custodian signs its
contribution over the signed leader offer, proof and recovery copy
commitment. The contribution precedes the leader’s establishment event
in the same block. Both suites retain that evidence. Only TDH2a creates
a pair. A request for the current write key returns `Unavailable` while
the latest epoch is pending. Retained values still refer to their
original key IDs.

The proofs of a [pair](../../spec/index.html#custodian-pairs) cover the
current control head. The leader and the custodian each take it from
their own verified control state. If a decision is accepted during the
exchange, the proofs fail and the custodian asks again under the new
head. The verifier checks the proofs when the pair is created. A later
decision leaves a live pair valid.

For an established epoch the leader selects a donor. The custodian of
the leader answers by a call. A remote donor receives a reverse transfer
request and encrypts its contribution for the requesting holder, which
can be the leader. A lost receipt can be resolved from committed state.
A leader that lost the keys of its own entitlement still starts. It
retires its TDH2a pairs with a missing share and joins the keys again
from any holder that connects. It does not start without the guard key
and the key of the leader scope. If every holder is lost, see
[restoring custody](#restoring-custody).

### The key reconciler

The [key reconciler](../../rust/crates/engine/src/custody/reconcile.rs)
derives the pending key work from the control state, the key inventory
in core and the holdings that nodes report. Nothing stores the desired
holdings, so a decision changes the work in the block that applies it.
A principal whose node has not reported yet neither lacks nor holds a
key. The keys of a deleted space call for no work.

| Work | Carried out by |
| --- | --- |
| A principal is entitled to a key and does not hold it | Its own custodian, in its acquisition loop |
| A standby does not hold a guard version, a key of the leader scope or a leader share | The standby, through `AcquirePrimaryMaterial` |
| A custodial key has no recovery copy for the current custody recipient | A holder. The leader seals the copy of a key its own principal holds and asks the node of another holder over its connection |
| A guard version has no recovery copy for the current guard recipient | The leader |
| No principal with a node may mint a pending custodial key | An operator, with an [entitlement](#making-a-node-a-custodian) |
| No holder can supply the material | An operator, with a [recovery key](#recovery-recipients) |

The [driver](../../rust/crates/runtime/src/secrets/reconcile.rs) on the
leader carries out the copies only. A holder that does not answer a
request for a copy within 30 seconds is asked again. Work that takes an
operator stays in the list. At its start the leader logs one warning
for each such item, for example `No holder can supply custodial key 7.
Run opendeploy-node root status for what it takes`.

`opendeploy-node root status` prints the list under `Key work:`, and the
Control page of the browser shows it under **Key work**. See
[recovery recipients](#recovery-recipients) for the lines and what each
calls for.

### Key requests and transfers

Scope keys, guard versions and leader shares move in
[one envelope](../../rust/crates/custody/src/envelope.rs). The requesting
principal signs a `KeyRequest` that names itself, the control head, the
material it asks for, the appointment that permits it and a one-time
recipient key. The appointment is the custody entitlement for a key of
a space or of ingress, and the standby assignment for control material.
The sender seals the material to that key and signs the `KeyTransfer`
over the hash of the request. See
[key material transfers](../../spec/index.html#key-material-transfers).

The leader checks each request before it relays it: the node of the
connection, the principal bound to it, the control head, the appointment
and the signature. It checks again when the transfer arrives and at
confirmation. A request on another control head is refused as stale,
and the requester signs again on the current one. The donor custodian
and the receiver check both signatures against the signing keys in
their own verified control state. The leader therefore cannot substitute
a recipient key. Under TDH2a the envelope holds the masked share, and
the mask travels to the leader beside it.

A transfer with no sender and no signature is the form of a holder of a
recovery key. A node takes it only as the answer to its own request and
checks the material against the commitment of the key. The leader
relays one only while a root signer [restores custody](#restoring-custody)
for the principal of that node.

The transfer envelope and the recovery copy of the guard key use
[RustCrypto X-Wing 0.1.1](https://docs.rs/x-wing/0.1.1/x_wing/).
The library implements draft 06 and has no independent audit. Guard
recovery and key transfer should be included in the cryptographic review.

## Trace a write and reveal

1. The [client](../../rust/crates/client/src/secrets.rs) gets the current
   public key for the scope of the secret, encrypts the value with a
   fresh DEK and wraps the DEK. [SecretValue](../../datamodel/protocols/client/writes.dm)
   carries the encrypted parts. A user signs the write of a system secret
   in both trust modes. A placement edit preserves the seal.
   A cross-space move first reveals the source to the client.
2. The [runtime](../../rust/crates/runtime/src/dispatch.rs) has the secret guard
   seal the wrap against the assigned secret ID and content commitment.
   The leader seals its own credentials the same way, to the key of the
   leader scope.
3. The requester builds a [release request](../../datamodel/protocols/client/secrets.dm)
   for an exact version, with a fresh recipient key, the observed block
   sequence and a short expiry. The [digest](../../rust/crates/datamodel/src/authored.rs)
   identifies the exchange. In both modes the end requester signs
   the digest. A user with only a bearer first enables a signing key.
4. The [runtime](../../rust/crates/runtime/src/secrets.rs) checks permissions
   and opens the guard seal. If the custodian of the leader holds the
   material, it can answer locally. Otherwise the leader forwards the
   unchanged request and the encrypted parts to a connected holder and
   rechecks eligibility before returning its response. The leader opens
   a secret of the leader scope itself, with no release. No workload
   receives one.
5. A [remote custodian](../../rust/crates/engine/src/verifier/authority/release.rs)
   checks the exact version's commitments, source, expiry and observed
   block. It verifies the signature and signing authority in both modes.
   In `TrustedLeader` it trusts the leader for the signing key history.
   In `VerifiedWrites` it verifies that history independently. The leader
   still decides access and scheduling. An observed block provides a
   lower bound on history and cannot detect a withheld revocation.
6. Standard returns the value encrypted by a custodian that saw the
   plaintext. TDH2a returns two encrypted contributions. Each
   contribution names the principal that made it and its source, which
   is an entitlement under Standard and a pair under TDH2a. The recipient
   verifies both against the same pair, recovers the DEK and opens the
   value. A release leaves no log entry.

## Membership and recovery

Enrolment admits a worker and gives it no custody. Custody comes from
[control](../../spec/index.html#custody-entitlements): a custody
entitlement names one principal and the scopes whose keys it may hold.
The root authorises an entitlement, or one principal whose control grant
holds `ManageCustodyEntitlements`. A fresh self-hosted cluster has one
custodian, the leader.

A remote [worker](../../rust/crates/worker/README.md#core-history-and-custody)
with an entitlement reconciles its keys from redacted history. Compare
the entitlements, retained epochs and live pairs with the
[reported inventory](../../datamodel/README.md#key-material-report).
Reports contain IDs. They cannot prove possession, deletion or availability.
A missing report differs from an empty report.

### Making a node a custodian

One decision creates the principal of a node and its entitlement. Take
the signing key of the node in hex. The worker logs it at its start as
`Worker identity <fingerprint> signing key <hex>`, and the node
inspector of the Cluster page shows it as **Signing key in hex**.

```sh
opendeploy-node root propose entitlement "${root[@]}" \
  --key "$NODE_SIGNING_KEY" --all-spaces --ingress
```

Under a root of one signer the command prints `The leader accepted the
decision`. A root with a higher threshold collects its
[signatures](#decisions-and-signatures) through a file. The
[examples](#creating-a-root) define `root` and `cluster`.

| Option | Scopes |
| --- | --- |
| `--all-spaces` | Every space, including spaces made later. Not ingress. |
| `--space N` | One space by its number. Repeat it for several. |
| `--ingress` | The ingress scope, whose key opens the TLS private keys of issued certificates. |

`--key` creates the principal, so it is for a node that has none. A
principal that exists is named with `--principal ID`. `root status`
lists each principal with its key as `Principal 3: ed25519 <hex>`, and
the Control page shows the node bound to each. The scopes of the command
are the whole entitlement afterwards, so repeat the ones to keep.

**Start the worker with `--verify-history` before you entitle it.** Under
[`VerifiedWrites`](signed-core.md#trust-modes), the mode of a new
cluster, a custodian checks each release against the signed history from
block 1. An entitled worker without that history could use none of its
keys, so it ends its session before it asks for one, whatever
`--custodian-minimum` states. Its log repeats `the cluster requires
verification level AuthenticatedReplay of a custodian`. Containers that
run go on with the inputs they have, and the worker takes no new
deployment until it is restarted with the flag or its entitlement ends.
The worker keeps the flag for later starts.

A worker enrolled with `--trusted-checkpoint` cannot take the flag, and
an enrolled worker cannot change its checkpoint. Enrol the machine again
with the cluster ID and `--verify-history` to make it a custodian under
`VerifiedWrites`. Under `TrustedLeader` such a worker can be a custodian.

The write of the decision binds the node to its principal. The
custodian of that node then asks for each key the entitlement covers,
in every retained epoch. It mints a pending epoch and joins an
established one from a connected holder. Until its node reports the
key, `root status` lists the work as `Principal 3 is entitled to
custodial key 5 and does not hold it yet`. A key that no connected
holder has stays missing until a holder connects or the root
[restores custody](#restoring-custody).

A principal holds keys through the node that is bound to it. A
custodian with no node is **planned**. See
[what is not built](../future-work/key-design.md#what-is-not-built).

### Narrowing or removing an entitlement

The same command with fewer scopes narrows an entitlement, and with no
scope it deletes it.

```sh
opendeploy-node root propose entitlement "${root[@]}" --principal 3 --space 7
opendeploy-node root propose entitlement "${root[@]}" --principal 3
```

The write of the decision acts on each scope the principal loses.
Standard reserves the next epoch of the scope, where its latest epoch is
established. TDH2a retires the pairs of that entitlement for the keys of
the scope, and other pairs of the same keys still open existing wraps.
A worker keeps only the material its entitlement covers and deletes the
rest from its store when it verifies the decision, in every subscription
mode. The leader does the same with the keys it held by its own
entitlement. It keeps what it holds by its role: the leader scope, the
guard versions and the leader shares of live pairs.

Under Standard the pending epoch takes no encrypted value. The scope
accepts secret writes again once an entitled custodian mints the epoch,
which a connected one does without an operator. **A scope that no
entitlement covers stays pending.** Its status line starts `No principal
with a node is entitled to make custodial key 9`. The line names the key
by its ID, and the `Entitlement` lines above it show which scopes are
covered. [Give a principal an entitlement](#making-a-node-a-custodian)
for the scope that is not.

Under TDH2a the epoch stays and takes values. A key whose last pair is
retired opens none of them until a custodian joins it again from a
recovery copy, by [restoring custody](#restoring-custody).

Removal does not undo what a holder received. Under Standard a former
holder with a retained key and an old inner wrap can open that value.
Under TDH2a a retained matching leader share can defeat retirement.
Neither suite retracts plaintext. Rotate an exposed underlying
credential.

Evicting a node is refused while its principal holds an entitlement, a
standby assignment or the leader assignment. Remove the entitlement
first and wait until the node has connected again, then evict the node.

The worker holds the leader to that rule. A worker whose verified control
state still appoints its principal deletes nothing when the leader states
that it is evicted. It repeats `the control state that this node verified
still appoints its principal 3` in its log. This is an eviction that the
rule forbids, or a real one that the node cannot verify: it was offline
while its appointment ended and it was evicted. Check with `root status`
from a device of the root that the principal has no appointment. Then
stop the worker and remove its data directory, which the message names.

### Standbys and departures

A standby assignment gives a principal the
[control material](../../spec/index.html#control-material) and no
entitlement. A standby uses [AcquirePrimaryMaterial](../../datamodel/protocols/cluster/primary.dm)
to take each guard version, each live leader share and the material of
the leader scope. It states the versions it holds in its own
`NodeReport`. A change of leader between the leader and a provisioned
standby leaves the scope keys, pairs and recovery copies unchanged.

```sh
opendeploy-node root propose standby "${root[@]}" --add-key "$NODE_SIGNING_KEY"
opendeploy-node root propose standby "${root[@]}" --remove 4
```

`--add-key` takes the signing key of an enrolled node and creates its
principal, and `--add ID` names a principal that exists. The leader
refuses the key of a machine that is no node of the cluster.

**The commands record the assignment and nothing serves it.** The node
binary starts no follower. The leader offers the node of a standby the
full log, and a worker refuses that with `worker cannot act as a full
replica`, so a worker appointed a standby stops following until the
assignment is removed. A node that runs as a standby and a production
path for promotion are **planned**. See
[what is not built](../future-work/key-design.md#what-is-not-built).

A leader or standby that leaves may keep the guard key and the key of
the leader scope. The `System.ApplyControl` write of the decision that
removes it therefore reserves the next guard version and the next epoch
of the leader scope. It reserves neither while one is pending. The
leader then establishes both as after a [rotation](#rotating-the-guard-key).
The same write evicts the node of the departing principal when the node
has no capability. That node does not verify the decision before it is
evicted, so it [keeps its data](#narrowing-or-removing-an-entitlement)
until the operator removes its data directory. A [leader replacement](#replacing-the-leaders-identity)
is not a departure. See the
[protocol rules](../../spec/index.html#rotation-after-a-leader-or-standby-leaves).

## Rotating custodial keys

[`RotateCustodialKeys(76)`](../../spec/index.html#on-demand-custodial-rotation)
accepts one signed create for the next pending epoch. The client reads
the established key with `CustodialKey(58)`, which names a space, the
ingress scope or the leader scope. The caller needs `custody.rotate` on
the target. The built-in `cluster_admin` grants it without agent
delegation. Only a cluster-wide rule includes the ingress scope and the
leader scope.

The usual request and write-byte limits apply. While the reserved epoch
is pending the scope accepts neither another rotation nor encrypted
values. Publication wakes the existing custody exchange. Standard
establishes a key and TDH2a establishes a pair. The leader establishes
the key of the leader scope alone. Each established key has one
recovery copy, sealed to the current custody recipient. The caller
receives no private material. Check the current epoch after a lost
receipt before submitting another proposal.

The Spaces page has **Rotate custodial keys** for each space. In
Settings, **Cluster custody** has it for the ingress scope and for the
leader scope.

## Rotating the guard key

[`RotateGuardKey(81)`](../../datamodel/protocols/client/writes.dm) accepts
one signed create of the next guard version, with no commitment. The
caller needs `custody.rotate` across the cluster. One version can be
pending at a time.

The leader [establishes](../../rust/crates/runtime/src/secrets/local.rs)
the pending version in its own write, `System.EstablishGuardKey(25)`,
before it serves the next request. It generates the key, states its
commitment and writes one recovery copy for the current guard recipient.
Seals made afterwards use the newest established version. A write
sealed under an earlier version is refused as stale. Existing values
keep the version that sealed them, and the vault keeps every version.

Only the [client library](../../rust/crates/client/src/operations.rs)
sends the operation. A command and a browser action for it are
**planned**. Settings shows the current version and whether the node
holds it.

## The root

The root of a cluster is the signers of its
[root signing policy](../../datamodel/control/policy.dm) acting by its
threshold. It authorises every [control decision](../../spec/index.html#control-authorisation)
and a few writes. The cluster stores no private key of the root and no
phrase.

| Part of the control state | Holds | Purpose |
| --- | --- | --- |
| Root signing | The principals that sign for the root, and a threshold | Control decisions and writes of the root |
| Custody recipient | A public key for HPKE with X25519 | Seals the recovery copies of custodial keys |
| Guard recipient | A public key for ML-KEM-768 with X25519 | Seals the recovery copies of guard versions |

A [phrase](../../spec/index.html#root-bundle-and-phrase) of 24 words
derives one signing key and one private key for each recipient. A
cluster founded from one phrase has that phrase as its only signer and
as the holder of both recovery keys. Signers and recipients change
independently afterwards, and a phrase keeps deriving the keys it
derived at the start.

The root signs four kinds of request.

| Request | Signed form | Operations |
| --- | --- | --- |
| A control decision | The signature of each signer over the [control head](../../spec/index.html#control-digest) | Every change of control. `SubmitControl(80)` relays one, `RotateClusterCa(77)` carries a change of the cluster CA, and a [leader replacement](#replacing-the-leaders-identity) is applied offline |
| A write of the root | [`RootWriteProof`](../../datamodel/entities/core/root_bundle.dm) | `AdmitAdmin(64)`, `RecoverRootAdmin(17)`, `RewrapRecovery(83)`, `RetireRecoveryCopies(84)` |
| A read of the root | The answer of one signer to a one-use challenge | `RootAdmins(15)`, `RootRecovery(73)`, `RecoveryCopies(82)` |
| A transfer from a recovery copy | The signature of one signer over the request | `RestoreCustody(79)` |

A [control grant](../../spec/index.html#delegated-control-permissions)
lets one principal sign some decisions alone. It gives no access to a
read or a write of the root.

A write of the root names the current control sequence number as its
author. The leader accepts it for seven days after its author time, so
signers can sign at different times. Every other author has five
minutes. A control decision accepted in between makes both a decision
file and a root write file stale. The request is then prepared and
signed again.

The model and the verifier accept an ECDSA P-256 key of a principal.
The commands and the browser make and use Ed25519 keys only. P-256
signers in the tooling are **planned**.

### Creating a root

The [root bundle](../../datamodel/entities/core/root_bundle.dm) is an
installation file with the public keys of the root: the signers, the
threshold and the two recipients. Make it on a trusted device and give
the installer only that file.

```sh
opendeploy-node root create \
  --phrase-file /private/root.phrase \
  --bundle /private/root.bundle
opendeploy-node install primary --root-bundle /private/root.bundle
```

`root create` makes a phrase and writes two owner-only files. It
refuses to overwrite an existing one. Without `--phrase-file` it prints
the phrase once. It prints `Bundle digest: <hex>`, which identifies the
bundle.

A root of several signers takes one phrase for each. Each other signer
makes its phrase on its own device and gives the founder the signing
key that the command prints.

```sh
opendeploy-node root key --new --phrase-file /private/signer2.phrase
```

The founder lists those keys and states the threshold. The signer of
the phrase that `root create` makes is signer 1, and the others follow
in the order given.

```sh
opendeploy-node root create \
  --phrase-file /private/signer1.phrase \
  --bundle root.bundle \
  --signer "$SIGNER2_KEY" --signer "$SIGNER3_KEY" --threshold 2
```

The file then holds the signature of signer 1. It passes to each other
signer, who adds its own.

```sh
opendeploy-node root sign-bundle root.bundle --phrase-file /private/signer2.phrase
```

`root sign-bundle` prints the bundle digest and a line such as `Signed
root.bundle as signer 2. It has 2 of 3 signatures`. Each signer compares
the digest with the one the founder printed. The installer refuses a
file that lacks a signature with an error that contains `founds no
cluster`. **The phrase of signer 1 derives both recovery keys.** The
other signers hold a signing key only. To give the recovery keys to
another holder, [rotate each recipient](#recovery-recipients) after the
founding.

Without `--root-bundle` the installer generates a phrase and prints it
once, before it writes the first block. That server has then seen the
phrase. Nothing stores it. Whoever holds the phrase of a root of one
signer can sign for the root and open every recovery copy, so keep it
off every node.

The installer prints `Cluster ID: <hex>` when it founds the cluster.
The cluster ID is the control head of the founding decision and is
fixed for the life of the cluster. It is the
[trust pin](../../spec/index.html#trust-anchor) of every command below.
Record it apart from the cluster. The examples use two Bash arrays.

```sh
cluster=(--url wss://cluster.example.com/tunnel --trusted-genesis "$CLUSTER_ID")
root=("${cluster[@]}" --phrase-file /private/root.phrase)
```

Each online command replays the control sequence from the trusted
genesis before it signs or reports anything. With
`--trusted-checkpoint SEQ:HEX` it starts at that
[control checkpoint](../../spec/index.html#control-checkpoints) in place
of genesis. The leader logs `control checkpoint <seq>:<digest>` at its
start and after each decision. `root status` with both pins verifies
from each and requires the same control state. It then prints `The
checkpoint <seq>:<digest> leads to the control state verified from
genesis`. Run it once before a checkpoint from the log is given to a
worker as `--trusted-checkpoint`.

The browser takes the phrase for the actions it offers and signs
locally, which requires trusting the application served to that
browser.

An existing cluster of the Go implementation or of an earlier log
format cannot be converted to this form. The migration of existing
clusters is **planned**. See
[what is not built](../future-work/key-design.md#what-is-not-built).

### Decisions and signatures

`root status` shows the verified control state.

```sh
opendeploy-node root status "${root[@]}"
```

It prints `Cluster ID:`, `Control sequence:` and `Control head:`, then
one line for each fact of the control state: the root with its
threshold, the leader with the leadership epoch, the standbys and
distributors, the write trust, the two verification minimums, the
cluster CA fingerprint, the two recipients, and each principal,
entitlement and grant. For a root signer it adds the
[recovery coverage and the key work](#recovery-recipients).

Under a root of one signer, a `root propose` command signs the decision
and submits it in one call. It prints `The leader accepted the
decision`.

Under a higher threshold a decision passes between the signers as a
file. `--out` saves it with the signature of the proposer in place of
sending it.

```sh
opendeploy-node root propose entitlement "${root[@]}" \
  --key "$NODE_SIGNING_KEY" --all-spaces --out decision.txt
```

Each other signer reads the file against its own verified control
state, signs it, and passes it on.

```sh
signer2=("${cluster[@]}" --phrase-file /private/signer2.phrase)
opendeploy-node root status "${signer2[@]}" decision.txt
opendeploy-node root sign "${signer2[@]}" decision.txt
```

`root sign` prints the same report of the file as `root status FILE` and
asks before it signs. `--yes` skips the question. Without a terminal and
without `--yes` it signs nothing and stops.

The report begins with `Decision N of the control sequence`, each
line of the control state that the decision removes with `-` and each
line it adds with `+`. A recipient and a principal are printed with
their full public keys. A decision that updates the leader assignment
adds `The leader resumes from block N` with the head of that block, and
a control-only node that the decision admits has a line with its name,
address and signing key. The report then names who signed, as `Signed by: signer 1
of the root`, and what is missing, as `Takes 1 more signature of the
root, of signers 2, 3`. Once the signatures suffice it prints `The
signatures authorise the decision. Send it with opendeploy-node root
submit`. **Read the `-` and `+` lines before signing.** They are derived
on the signer's device from the control sequence it verified.

Anyone sends the finished file. `root submit` takes no key.

```sh
opendeploy-node root submit "${cluster[@]}" decision.txt
```

A [write of the root](#the-root) passes the same way. The commands that
make one take `--out`, and `root status FILE`, `root sign` and `root
submit` take the file. The report begins with `Write of the root on
control sequence N:` and says what the signature permits.

| Write | Lines of the report |
| --- | --- |
| Admission of a cluster admin | The name of the user, and the credential by kind and SHA-256 fingerprint. An Ed25519 key is printed in full |
| Recovery of a cluster admin | The user by name and ID, the credentials that it revokes and the new one |
| Rewrap | The custodial keys and guard keys of the new copies, their recipient, and whether it is the current one |
| Retirement | The material and the IDs of the copies that it deletes, and their recipient |

The name of a recovered admin and the material of a deleted copy come
from the leader. Everything else is read from the file. A mutation that
is not of the form its operation makes is printed as `NOT RECOGNISED:`
with its payload. **Do not sign a file with such a line.**

A file is text with one line for a decision, `decision <hex>`, or one
line for each write, `write <hex>`. A rewrap or a retirement of many
copies makes several writes, because a client with no session may send
messages of 64 KiB at most. `root sign` signs all of them. `root submit`
sends them in order and prints `The leader accepted N of M writes of the
root`. A submission that stops halfway can be sent again. The leader
then takes nothing from the writes it already has, and the command says
how many those are. No `--out` overwrites an existing file. Without `--out` under a
higher threshold, a command stops with an error that ends `Collect them
through a file`.

The commands read the control sequence in an exchange that only a root
signer can open. The holder of a control grant, and a signer that a
decision adds to the root, work from a copy that a root signer saves.

```sh
opendeploy-node root status "${root[@]}" --control-out control.txt
```

The reader of the file verifies it from its own trust pin, so a changed
file is refused. A file saved under `--trusted-checkpoint` starts at
that checkpoint and is read with the same pin. The next decision makes
the file stale.

The Control page of the browser shows the control state under
**State**. A session with `cluster.view` sees it as the leader states
it. **Verify** takes the phrase of a root signer, replays the control
sequence in the browser and shows the cluster ID to compare with the
recorded one. Under **Signatures** a signer opens a decision file or a
root write file, reads its changes, signs it and submits it. The
browser signs with a phrase only.

### Signers, grants and write trust

A [control grant](../../spec/index.html#delegated-control-permissions)
is a decision of the root. Its holder signs with a key file, which
holds the 32 bytes of an Ed25519 seed. No command makes one.
`root key --key-file` prints its signing key for the decision that
creates the grant.

```sh
(umask 077; head -c 32 /dev/urandom > /private/grantee.key)
opendeploy-node root key --key-file /private/grantee.key
opendeploy-node root propose grant "${root[@]}" \
  --key "$GRANTEE_KEY" --permission manage-custody-entitlements
```

The permissions are `promote`, `manage-standbys`,
`manage-custody-entitlements` and `manage-distributors`. The same
command with `--principal ID` and other permissions replaces the grant,
and with no permission it deletes it. The holder then decides alone,
within its permissions, from a [saved control sequence](#decisions-and-signatures).

```sh
opendeploy-node root propose entitlement "${cluster[@]}" \
  --key-file /private/grantee.key --control control.txt \
  --principal 3 --all-spaces
```

A change of the signers or of the threshold is a decision like any
other, with one addition: it also takes the threshold of the incoming
signers.

```sh
opendeploy-node root propose signers "${root[@]}" \
  --add "$SIGNER4_KEY" --remove 2 --threshold 2 --out signers.txt
opendeploy-node root sign "${cluster[@]}" \
  --phrase-file /private/signer4.phrase --control control.txt signers.txt
```

`--add` takes the signing key that `root key` prints. `--remove` takes
the principal ID of a signer and deletes its principal. The decision
takes the threshold of the root as it is and the threshold of the root
as it will be, and a signer of both signs for both. An added signer is
no root signer yet, so it signs from a saved control sequence with
`--control`. `root status FILE` names that part as `Takes 1 more
signature of the incoming root, of signers 4`. A signing key that left
the root never returns. See
[control authorisation](../../spec/index.html#control-authorisation).

**Rotate the recipients before you remove the signer whose phrase
derives their keys.** The change of the signers leaves both recipients
as they are, and signer 1 of a new cluster derives the founding keys of
both. Work in this order:

1. [Rotate](#recovery-recipients) the custody recipient and the guard
   recipient, and store both key files.
2. Complete the copies for them and run `root check-recovery` with both
   files.
3. Remove the signer.

`root propose signers --remove` prints a warning that names these steps
where the phrase of the removed signer derives the key of a current
recipient, or where the phrase at hand cannot tell. It does not stop the
decision.

A phrase whose signer has left the root cannot connect as a root signer.
It still opens the copies sealed to its recovery keys. Pass its file as
`--custody-recipient-key` and `--guard-recipient-key` beside the phrase
of a current signer.

```sh
opendeploy-node root check-recovery "${root[@]}" \
  --custody-recipient-key /private/signer1.phrase \
  --guard-recipient-key /private/signer1.phrase
```

`root propose trust` changes the verification policy.

```sh
opendeploy-node root propose trust "${root[@]}" --write-trust verified-writes
opendeploy-node root propose trust "${root[@]}" --custodian-minimum entities
```

`--write-trust` takes `trusted-leader` or `verified-writes`. See
[trust modes](signed-core.md#trust-modes) and what a
[change of trust mode](../../spec/index.html#changes-of-trust-mode)
requires. `--worker-minimum` and `--custodian-minimum` take
`projection`, `redacted`, `entities` or `authenticated-replay`. A worker
compares its own level with the minimum for its role when it starts to
follow and after each decision. Below the minimum it ends its session
with an error that names `--verify-history`. Under `VerifiedWrites` the
minimum of a custodian is `authenticated-replay` whatever the policy
states. A check of that level by the leader is **planned**.

### Recovery recipients

The [recovery policy](../../spec/index.html#recovery-recipients) selects
two wrapping recipients. Each established custodial key has a recovery
copy for the custody recipient, and each guard version has one for the
guard recipient. A copy names its recipient reference, the ID of the
recipient with the version of its key. `root status` prints the
selection as `Custody recipient: 1` and `Guard recipient: 2`, and each
recipient as `Recipient 1: version 1, hpke-x25519 <public key>`.

The private half of a recipient's key is a recovery key. The phrase of
signer 1 derives the recovery keys of version 1 of both founding
recipients. The cluster holds no recovery key.

**Rotating a recipient key is a decision that takes effect at once.**
The command generates the key pair on the device, puts the public key
in the decision and saves the private key.

```sh
opendeploy-node root propose recipient "${root[@]}" \
  --custody --key-out /private/custody-recipient-v2.key
```

It prints `Saved the private key of the recipient to
/private/custody-recipient-v2.key`. The file holds the 32 bytes of the
private key, owner-only, and is never overwritten. **Nothing else holds
this key.** No phrase derives it and the cluster never receives it, so
keep the file as a phrase is kept. Copies for the version it belongs to
open with this file and with nothing else. `--guard` rotates the guard
recipient the same way. `--new` makes a recipient with an ID of its own
and selects it, in place of a new version of the current one. With
`--out` the key is saved when the decision is prepared, and it opens
nothing unless the decision is submitted. The command saves no key where
the decision cannot go out: when it lacks signatures and there is no
`--out`, or when a file of that name exists.

From the block of the decision every copy that is made names the
current reference. A contribution that names an earlier one is refused
and made again. Existing material keeps its copies for earlier
references, and the [key reconciler](#the-key-reconciler) lists one
rewrap for each key and guard version that lacks a copy for the current
one. The holders make those copies without an operator. The leader
seals the copies of the keys its own principal holds and of every guard
version. For a key that only another principal holds it asks the node
of that principal, which seals the copy from the material in its own
store. Under TDH2a each side seals its own share to the same reference.

`root status` shows the coverage and the pending work for a root
signer, as the leader states them.

| Line | Meaning |
| --- | --- |
| `Custodial key 4: copies for recipient 1 version 1, recipient 1 version 2` | The key has a copy for each listed reference, including the current one |
| `Custodial key 4: copies for recipient 1 version 1; none for the current recipient 1 version 2` | A rewrap is pending |
| `Guard key 1: no recovery copy` | No recovery key opens this version |
| `Key work: none` | Every holder has its keys and every key has a current copy |
| `Principal 3 has yet to seal custodial key 4 to the current custody recipient` | The node of principal 3 has not made its copy. Check that it is connected |
| `Principal 2 has yet to seal guard key 1 to the current guard recipient` | The leader has not made the copy |
| `No holder can supply custodial key 4 of space 7. Run opendeploy-node root restore-custody for a principal with an entitlement that covers it` | Every holder of the key is lost. See [restoring custody](#restoring-custody) |
| `No principal with a node is entitled to make custodial key 9, which is pending. Give one an entitlement that covers it with opendeploy-node root propose entitlement` | The key does not exist yet, so it has no copy to restore. See [making a node a custodian](#making-a-node-a-custodian) |
| `The leader has lost custodial key 2 of the leader scope, which no command restores` | The credentials of the cluster that are sealed to this key stay locked. Their [unlock](../future-work/leader-identity-and-root-recovery.md#unlock) is **planned** |
| `No holder can supply guard key 1, which has no copy for the current guard recipient. Run opendeploy-node root rewrap-recovery with the key of an earlier copy` | The leader does not hold the version. Rewrap it from an earlier copy |

The Control page of the browser shows the same under **Recovery** and
**Key work**, for a session with `cluster.view` as the leader states
them. With a root phrase the **Recovery** tab also checks and rewraps
copies and rotates a recipient. It saves the private key of a rotated
recipient as `custody-recipient-key.bin` or `guard-recipient-key.bin`,
in the form the commands take as a key file.

A listed copy proves nothing about the key that opens it.
`root check-recovery` reads every copy and opens it on the device.

```sh
opendeploy-node root check-recovery "${root[@]}" \
  --custody-recipient-key /private/custody-recipient-v2.key
```

A run holds one recovery key for each purpose: the key of a file where
one is given with `--custody-recipient-key` or `--guard-recipient-key`,
else the key of the phrase. The file holds the 32 bytes that a rotation
saved, or the 24 words of a phrase that derives the key. The command
prints one line for each reference, such as `Copies for recipient 1
version 2, the current one: opened custodial keys 1, 2, 4`, and names
what `did not open`. The line of any other reference says `an earlier
one`. Copies of a reference whose key the run does not hold are listed
as not opened.

**Only copies for the current recipients count.** The command ends with
`The keys of this device recover every custodial key and every guard
key` when such a copy opened for every established custodial key and
every guard version. Otherwise it stops with an error that names the
ones without. Earlier copies that open do not help, since a retirement
deletes them.

Where no holder can make a copy, an operator makes it from an earlier
one. `root rewrap-recovery` opens the earlier copies with the recovery
key it holds and seals copies for the current recipients in a write of
the root, or in several where the keys are many.

```sh
opendeploy-node root rewrap-recovery "${root[@]}"
```

Give it the key that opens the earlier copies. The phrase alone opens
the copies of its own version, and a key file opens the copies of the
version it was saved for. Sealing needs only the public key of the
current recipient. The command prints `New copies for the current
recipients: custodial keys 4, guard keys none`, or `The keys of this
device have no copy to make`. It names what is left as `No copy for the
current recipients and no earlier copy that the keys of this device
open`. With earlier copies under several keys, run it once for each.
Under a higher threshold `--out FILE` saves the writes for the other
[signers](#decisions-and-signatures).

`root retire-recovery-copies` deletes the copies of one earlier
version.

```sh
opendeploy-node root retire-recovery-copies "${root[@]}" --custody --version 1 \
  --custody-recipient-key /private/custody-recipient-v2.key
```

It prints `Deleted N recovery copies`. `--guard` names the guard
recipient. `--recipient ID` names an earlier recipient after a rotation
with `--new`. The command deletes a copy only where the same material
has a copy for the current reference, and the leader refuses any other
delete. Copies of the current reference are never retired.

The command takes the same key options as `root check-recovery`. Before
it deletes anything it opens the current copy of each material and
checks it against the public key or the commitment of that material. It
stops with an error that names the material where one does not open.

Retire in this order. A copy that is recorded and a copy that opens are
separate facts, and a retired copy is not made again.

1. Run `root check-recovery` with the keys in use, and see that it
   succeeds.
2. Rotate the recipient and store the key file in its lasting place.
3. Wait until `root status` shows `Key work: none` and no line with
   `none for the current`. Make any copy that is left with
   `root rewrap-recovery`.
4. Run `root check-recovery` with the stored key file, and see that it
   succeeds.
5. Retire the earlier version with the same key file.

Retirement of superseded copies without an operator is **planned**.
Retiring deletes a copy from the current state. The log and earlier
backups keep it, and an earlier recovery key still opens it there.
Suspected compromise of a recovery key calls for a
[rotation of the keys](#rotating-custodial-keys) themselves and a review
of the exposed credentials and secret values.

### Replacing the leader's identity

Use `root replace-leader-identity` for a planned change of the leader's
keys. It runs offline on the machine that holds the leader's seed. The
node ID, the principal, the cluster CA, the entitlements and the secrets
stay the same. The node gets a new seed, and with it a new signing key,
TLS key, WireGuard key and machine key, and the leadership epoch
advances. See the [protocol rules](../../spec/index.html#leader-replacement).

Stop the service first.

```sh
systemctl stop opendeploy-node
opendeploy-node root replace-leader-identity \
  --data /var/lib/opendeploy \
  --trusted-genesis "$CLUSTER_ID" \
  --phrase-file /private/root.phrase
```

Pass each head seen elsewhere as `--known-head BLOCK:HASH`. A history
that lacks one of them is refused. `--accept-head HASH` names the core
head that the replacement has to extend, and any other head is refused.

The [command](../../rust/crates/primary/src/replacement.rs) replays the
log from genesis and prints the cluster ID, the leader's node with its
leadership epoch and the head. Before a phrase signs, it prints the
changes of the decision as `root status FILE` does. It generates a seed, moves every key of
the local store under it and checks that it opens the cluster CA. It
stages the files under `replacement/` in the data directory before it
writes one block, which the root signs and the incoming identity seals.
It then prints a line such as `Leader node 1 has a new identity since
epoch 2, block 4711`, and any key work that is pending. If it is
interrupted, the service refuses to start. Run the same command again.
It finishes the earlier replacement or starts again, and never writes
two. Keep the phrase off the host afterwards.

A root with a higher threshold takes two or more runs with one decision
file. Save the control sequence before the service stops, for signers
that sign on their own devices.

```sh
opendeploy-node root status "${root[@]}" --control-out control.txt
systemctl stop opendeploy-node
opendeploy-node root replace-leader-identity \
  --data /var/lib/opendeploy \
  --trusted-genesis "$CLUSTER_ID" \
  --phrase-file /private/signer1.phrase \
  --submission replacement.txt
```

The first run stages the seed, writes the decision with the signature
of its phrase and prints `Staged the new identity`, with the number of
signatures the decision still takes. Each other signer adds its own. On
the host it runs the same command with the same `--submission` and its
phrase. On its own device it reads the file against the saved control
sequence and signs it.

```sh
offline=("${cluster[@]}" --phrase-file /private/signer2.phrase --control control.txt)
opendeploy-node root status "${offline[@]}" replacement.txt
opendeploy-node root sign "${offline[@]}" replacement.txt
```

The run that adds the last signature finishes the replacement and
removes the file. Where the last signature was added on another device,
a run with `--submission` and no phrase finishes it.

```sh
opendeploy-node root replace-leader-identity \
  --data /var/lib/opendeploy \
  --trusted-genesis "$CLUSTER_ID" \
  --submission replacement.txt
```

The node does not start while a replacement is staged. To give one up,
remove `replacement/` in the data directory and the decision file.

A machine without the leader's seed cannot run the command. The restore
of a lost leader without a standby, and the unlock that opens its
earlier secrets again, are **planned**. The command still takes
`--backup`, and stops with one error once it finds no seed. See the [restore of a lost leader](../future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader)
and [choosing the history to extend](../future-work/leader-identity-and-root-recovery.md#choosing-the-history-to-extend).

Never start a replaced machine again with its old data. It would extend
its own copy of the history. Reprovision it.

### Restoring custody

A custodial key whose every holder is lost exists only in its recovery
copies. Its secrets stay stored and cannot be revealed or released
until a custodian holds the key again. `root restore-custody` gives the
key to one principal from a recovery copy. This is
[assisted recovery](../../spec/index.html#assisted-recovery).

The principal needs an entitlement that covers the scope, and its node
must be connected. Where none has one, [make a node a custodian](#making-a-node-a-custodian)
first. The leader's principal qualifies where it holds an entitlement.

```sh
opendeploy-node root restore-custody "${root[@]}" --principal 3
```

The node of the principal asks for each key it lacks, as in any
acquisition. Where no holder is connected, the leader hands the request
to the command for ten seconds after each of its calls. The command
reads the recovery copies, opens them on the device, checks the request
of the node against the verified control state and seals the key to the
one-time key of that request. The leader relays the sealed transfer and
cannot open it. Under TDH2a the copy holds both shares, and the join
makes a fresh pair.

The command prints `Principal 3 took 5 custodial keys`, or `Principal 3
already holds every custodial key`. After 90 seconds without progress
it stops with an error that states how many keys are missing and asks
to check that the node is connected. Run it again then. The leader
verifies ten root signatures from one address at once and then one a
second, and the command waits for its turn. A worker asks for its keys
one after the other, which takes about two seconds for each key, so 60
keys take about two minutes. The leader's own custodian asks for all at
once. Afterwards
`root status` shows `Key work: none`, once the node has reported.

The phrase signs the requests of the command. The copies open with the
key of a file where one is given with `--custody-recipient-key`, else
with the custody recovery key that the phrase derives. After a
[rotation of the custody recipient](#recovery-recipients) pass the file
that the rotation saved. After the founding signer has left the root
without one, pass its phrase file.

```sh
opendeploy-node root restore-custody "${root[@]}" --principal 3 \
  --custody-recipient-key /private/custody-recipient-v2.key
```

One run holds one recovery key. At a key whose copies it does not open
it stops with `the custody recovery key of this device opens no recovery
copy of key N`. Where the keys have copies for different versions, first
run `root rewrap-recovery` with the key that opens the earlier ones. The
key of the current version then opens a copy of each.

A leader replacement keeps every key of the leader's local store and
needs no restore. The restore of the keys of a lost leader is
**planned**. See the
[restore of a lost leader](../future-work/leader-identity-and-root-recovery.md#restore-of-a-lost-leader).

### Rotating the internal cluster CA

A signer of the root can use **Settings → Root and recovery → Rotate
cluster CA** or the following commands on a trusted device.
Record the fingerprint first. After a lost response, check the fingerprint
again before attempting another rotation.

```sh
opendeploy-node root cluster-ca-fingerprint "${root[@]}"
opendeploy-node root rotate-cluster-ca "${root[@]}"
opendeploy-node root cluster-ca-fingerprint "${root[@]}"
```

`root rotate-cluster-ca` prints `Cluster CA rotated. New SHA-256 SPKI
fingerprint <hex>`. `root cluster-ca-fingerprint` prints the fingerprint
of the verified control state.

**Cutover disconnects every internal TLS connection immediately.**
Upgrade members first. Check that remote nodes can reach the public
enrolment endpoint using their web trust roots and have a trusted
genesis. The [worker recovery configuration](../../rust/crates/worker/README.md#certificate-recovery)
covers installations with separate release and public hosts.
The leader does not wait for acknowledgements. An unreachable member
stays disconnected until it can recover.

The leader generates fresh CA and server key pairs. The client checks
the leader's signed offer and signs the fingerprint of the offered CA
into a [control decision](../../spec/index.html#cluster-ca-rotation).
The write of the decision also replaces the four internal TLS secrets,
sealed to the leader scope. The web certificate, workload CA and node
identities stay unchanged. Remote members use their existing TLS keys
to request certificates on the public listener. The leader provisions
its own worker locally.

A root with a higher threshold begins with `--out`, and a signer sends
the signed file with `--submit`.

```sh
opendeploy-node root rotate-cluster-ca "${root[@]}" --out ca.txt
opendeploy-node root sign "${cluster[@]}" --phrase-file /private/signer2.phrase ca.txt
opendeploy-node root rotate-cluster-ca "${root[@]}" --submit ca.txt
```

`--out` prints `Saved the decision on the cluster CA with fingerprint
<hex> to ca.txt` and the signatures the decision takes. The leader keeps
the offered CA for a day, or until it restarts or takes another
decision. `root submit` does not send this file, since the leader takes
a cluster CA only in the exchange that offers it. In the browser the
dialog saves `decision.txt` with the signature of its phrase, and the
other signers sign and submit it on the Control page under
**Signatures**.

Rotation leaves historical copies of the previous CA key intact. If the
key of the leader scope may have leaked, [rotate it](#rotating-custodial-keys)
before creating another CA. A node that has yet to learn the decision
cannot detect a peer withholding it solely from its old pin.

## Node keys

Each node derives its keys from one seed of 32 bytes in `node.seed`: its
signing key, TLS key, WireGuard key and the machine key of its local
store. The seed has no recovery copy and never leaves the machine. A
node states its signing key with a scheme, and the key is fixed for the
life of the node. Only a [leader replacement](#replacing-the-leaders-identity)
changes it. The control principal of a node has the same signing key,
which is how a decision names a node. See
[node invitations](signed-core.md#node-invitations) for the proof a node
gives at enrolment.

## Runtime inputs

[Workers](../../datamodel/protocols/cluster/resources.dm) fetch the inputs
pinned by assigned workloads. The [leader](../../rust/crates/engine/src/resources.rs)
authorises exact IDs and versions from the [declared dependencies](../../datamodel/entities/core/deployment.dm)
of each eligible instance assignment, including a still-running older version.
Ingress certificates have a separate publication check. Eligibility for
the system GitHub token depends on the private source of an assigned
Nix build or GHCR image. The public declaration alone cannot establish it.

The reconciler seals cached values under the machine key of the node
seed. The [worker store](../../rust/crates/worker/src/store.rs)
persists the sealed rows. Test an offline restart, then a cache miss
and reconnect. See [worker recovery](../../rust/crates/worker/README.md#application-and-recovery).

## Checks

Run `cargo test -p control -p custody -p runtime -p worker -p client -p node`
in `rust/` and `./run.sh custody` in [testing-vms-rust](../../testing-vms-rust)
for process and browser coverage. See [independent custody](../future-work/secret-keys-shares-and-guard.md)
and the [TDH2a diagram](../future-work/secret-key-structure.html) for the
planned trust boundary.
