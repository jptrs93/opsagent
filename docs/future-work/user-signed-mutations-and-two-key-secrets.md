# User-signed mutations and two-key secrets

This note records an exploratory design that reduces the trust placed in the
primary. Users sign their own mutations, nodes verify what they are told to
run, and a secret needs two keys to open: one held by the primary and one held
by an identity (a user or a node).

This note extends [../engineering/secrets.md](../engineering/secrets.md),
[../engineering/auth.md](../engineering/auth.md), and the write contract in
[../engineering/api.md](../engineering/api.md).

## Status

Nothing in this note is implemented. No decision has been made to build it.
The note records a design discussion held on 2026-11-23, including the
conclusions reached, the positions that were corrected, and the questions left
open.

A follow-up on 2026-11-25 and 2026-11-26 added five topics.

| Topic | Section | Standing |
|---|---|---|
| A proof that every recipient of a space key wrap receives the same key | [Consistency of space key wraps](#consistency-of-space-key-wraps) | Proposed |
| A signature over the resulting document when the request is a patch | [Patch requests and result signatures](#patch-requests-and-result-signatures) | Proposed |
| A signature by the primary on each commit | [Acceptance signature](#acceptance-signature) | Proposed |
| What a node can check in its network map | [Network map](#network-map) | Proposed |
| Deny rules when a node verifies its inputs | [Deny rules and omission](#deny-rules-and-omission) | Agreed |

A follow-up on 2026-11-30 changed what is signed.

| Topic | Section | Standing |
|---|---|---|
| The signature of an entity is over its version, the author's time and its canonical encoding, under prune rules that are part of the protocol. The stored bytes are no longer the signed bytes | [What is signed](#what-is-signed) | Agreed 2026-11-30 |

A follow-up on 2026-12-01 added six topics.

| Topic | Section | Standing |
|---|---|---|
| The master password and the code that opened a keyslot become one key, the root key, held as an entity | [Root key](#root-key) | Proposed by the user. Built on 2026-12-07 as a record of the core stream with no keys of its own |
| No root session. Enrolment and recovery are writes signed by the root key | [Root key](#root-key) | Stated by the user |
| A session key signs and does not read. A touch unlocks the user key for a short time | [User key](#user-key) | Proposed by the user |
| The author of a write is a kind and an id, with the session that signed | [The author of a write](#the-author-of-a-write) | Proposed. The kind `RootKey` and one kind for a node and the primary are agreed |
| Signing can be revoked. Reading cannot | [Signing can be revoked and reading cannot](#signing-can-be-revoked-and-reading-cannot) | Recorded |
| After a removal, the material a removed identity would need is deleted, and the cost does not grow with the number of secrets | [Hard deletion after a removal](#hard-deletion-after-a-removal) | Goal stated by the user. Four candidates, none chosen. The split key, shared or one for each member, is to be explored |

A follow-up on 2026-12-02 changed the direction of verification.

| Topic | Section | Standing |
|---|---|---|
| Verification is performed by a holder of the full state. A verifier node consumes the raw writes and builds the state itself | [Verifier nodes](#verifier-nodes) | Stated by the user as the base case. Not built, and not planned for the medium term |
| A distributor node holds the full tree and verifies for the workers it serves | [Verifier nodes](#verifier-nodes) | Stated by the user |
| A node runs as a verifier by a setting. A small cluster can run every node as one. A managed service can leave it off by default on a small plan | [Verifier nodes](#verifier-nodes) | Stated by the user |
| A state tree, its hashes and a signature over its root are three layers, each useful without the next | [A tree, hashes and signatures](#a-tree-hashes-and-signatures) | Stated by the user |
| Verification by a holder of a partial projection stays a possible direction. Its complexity is not worth what it gives | [Partial projection tree verification](#partial-projection-tree-verification) | Stated by the user as the current view |
| A proof of the space key in a signed deployment | [A proof of the space key](#a-proof-of-the-space-key) | Raised by the user, who said it needs more work |
| A node that is not a verifier checks nothing in its partial view | [Verifier nodes](#verifier-nodes) | Confirmed by the user |
| A verifier consumes the raw writes of the core stream. A state tree is not enough to verify from, and the statuses are not needed | [What a verifier consumes](#what-a-verifier-consumes) | Agreed |
| A write carries the certificate of the session key that signed it | [The author of a write](#the-author-of-a-write) | Chosen by the user |
| The node projection tree distributes a partial view and nothing more. It has no hashes and is not in the seal. A verifier builds it from core state and caches it as a local concern | [The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern) | Stated by the user |
| A worker reads from a distributor and writes to the primary. The primary sends the status watermark at the start of the write connection | [Streams of a worker](#streams-of-a-worker) | Stated by the user as the base case |
| The log keeps open a verifier that is sent the bodies of some entities as hashes: a mutation is a header and a body, and the chain hashes them apart. Every policy and grant reaches such a verifier whole | [A verifier that holds some bodies as hashes](#a-verifier-that-holds-some-bodies-as-hashes) | The format is agreed. The verifier is a future option, not designed |

A follow-up on 2026-12-03 settled the form of a session.

| Topic | Section | Standing |
|---|---|---|
| A sign-in creates a read session, which is outside core. The first write steps up and creates a write session, which is an entity of core and holds the key that signs | [Read sessions and write sessions](#read-sessions-and-write-sessions) | Agreed by the user as the final form. Not built, and not to be built now |
| The key of a session need not be post-quantum | [Algorithms](#algorithms) | Agreed |
| A revocation needs no touch | [Revocation](#revocation) | Agreed |
| The fields of a write session, its certificate, its scope, the rule a verifier applies, and the keys that are post-quantum | [Read sessions and write sessions](#read-sessions-and-write-sessions) | Proposed here. Not confirmed |

A second follow-up on 2026-12-03 recorded what can be claimed about secrets.

| Topic | Section | Standing |
|---|---|---|
| Two-key secrets are split knowledge and dual control, not zero-knowledge. Three claims, the first two made with the web UI as it is | [Claims, clients and key custody](#claims-clients-and-key-custody) | Discussed with the user |
| The web UI is the gap only because of the claim. The web app can be turned off, with key operations in a signed client | [Claims, clients and key custody](#claims-clients-and-key-custody) | Stated by the user |
| The signed client holds a device-bound key that no browser unlock reaches, so the primary's origin cannot unlock it at no further cost | [Key custody](#key-custody) | Agreed |

A third follow-up on 2026-12-03 moved the signature from the mutation to the
write event, with the one write endpoint
([one-write-endpoint.md](one-write-endpoint.md)).

| Topic | Section | Standing |
|---|---|---|
| The author signs a write event: one signature for each event, over the hashes of the header and the body of each mutation | [What is signed](#what-is-signed) | Decided by the user. The docs and shapes are set up for it. Signatures stay future |
| A leaf of a state tree holds no signature. A consumer of a state tree does not verify. Verification is by a consumer of blocks | [What is signed](#what-is-signed) | Decided by the user |
| An id that a create in the event assigns is replaced by the position of that create in the signed input | [What is signed](#what-is-signed) | Agreed |

The state hash of the write log, the verification of a snapshot, and the
protocol version that names the rules of the fold are recorded in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md).
Several primaries, failover, the elector, and the control stream that states
who may write are recorded in
[primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md).
The shape of a write and its storage are recorded in
[event-log-storage.md](event-log-storage.md).

The recommended first steps are listed in [Recommended order](#recommended-order).

## Problem

The primary is the single trust point of a cluster.

- It applies every user action to the write log under its own authority. A
  session is an opaque bearer token, and nothing in the log proves that a user
  made a given change.
- Its Secrets Master Key (SMK) opens every secret. `secrets.md` records "root
  on the primary" as game over.
- Nodes run whatever the primary places on them and trust the `NodeProjection`
  they receive.

The goal is a primary that enforces the rules but cannot forge a user's
decision and cannot read a secret alone.

## Threat model

### Compromise classes

| Class | Examples |
|---|---|
| Passive or time-bounded | A database backup, a stolen disk, a VM snapshot, a read bug, an authorisation bypass in one handler |
| Active and persistent | Root on the primary held over time |

The design gives protection against the first class. Against the second class
it turns a silent total compromise into an outage plus an attack that must wait
for a privileged user.

### Limits

- **The primary serves the frontend.** The JavaScript bundle is embedded in the
  primary's binary. An attacker with root on the primary can replace it and
  wait for an administrator to sign in. A browser client therefore cannot
  resist an active, persistent attacker. Resisting one needs a signer outside
  the browser, such as a CLI.
- **Single-node installs gain nothing for secrets.** On a single-node install
  the primary is the node and holds both keys. The secrets model pays off only
  when the primary is a separate machine from the workloads.
- **A primary that runs workloads holds both keys** for the spaces those
  workloads belong to.

### Blast radius

| Compromised | Today | With two-key secrets |
|---|---|---|
| A node | The values its deployments reference | The same |
| The primary | Every secret | Nothing, for spaces whose workloads it does not run |
| A node and the primary | Every secret | Every space that node is eligible for |
| A node key and a database copy | Nothing | Nothing |

No case is worse than today. Space eligibility widens only the collusion case,
which is total today.

## Layers

The design has three layers. Each depends on the one before it.

| Layer | Content | What it changes |
|---|---|---|
| 1. Session signatures | Each session holds a key pair; each request is signed; the signature is stored in the write log | A stolen bearer token cannot write. The log gains a signed audit trail. Trust in the primary is unchanged, because the primary binds the session key to the user at login |
| 2. User keys and node verification | Each user holds a long-term key pair; an authority chain records keys, grants, and node membership; nodes verify signatures before they run or decrypt | The primary cannot forge a deployment, a grant, or a node |
| 3. Two-key secrets | Each space has a key pair wrapped to its members; the SMK is an outer layer | The primary cannot read a secret alone |

Layer 3 depends on layer 2. The primary is the directory of public keys, so
without signed membership a compromised primary substitutes its own key for a
node's and receives the wraps. Layer 3 without layer 2 gives little beyond the
TPM-sealed machine key planned as Phase 3 in `secrets.md`.

## Keys

### Hierarchy

```text
value             --AEAD--> DEK (one per secret version)
DEK               --HPKE--> space public key, epoch e    identity half (inner)
                  --AEAD--> SMK                          primary half (outer)
space private key --HPKE--> each member: user key, node key, recovery key
user private key  --AEAD--> each credential of that user
```

### Intermediate keys

An intermediate key is a key that is wrapped by a key above it and wraps keys
below it.

- A secret value is encrypted once, under its data key (DEK). It is not
  encrypted per identity.
- The DEK is wrapped under an intermediate key. The intermediate key is wrapped
  once per identity.
- A membership change therefore costs one key wrap per intermediate key. No
  secret ciphertext is touched.
- The SMK is an intermediate key today. `secret_keyslots` is its recipient
  list, with `machine_key{node_id}` and `recovery_code{kdf_salt}` wrappings.
- The intermediate key and the two-key requirement are separate mechanisms. The
  hierarchy decides who holds the identity half. The second key is an extra
  layer.

This design is an SMK per space, with `user_key` and `node_key` keyslots
wrapped asymmetrically.

### Space key

- Each space has one key pair. The granularity is the space because one wrap
  per space is the cost of a membership change.
- The space key is a key pair, not a symmetric key. A writer encrypts to the
  public half and cannot read. This preserves `secret : create` without reveal.
- The space key has epochs. The `smk_version` column on a secret version is the
  existing slot for an epoch.

### User key

- A WebAuthn assertion cannot sign each mutation, because every assertion needs
  a user gesture. A per-assertion signature remains usable as a step-up for
  single high-value actions.
- The WebAuthn PRF extension yields a secret per credential. That secret
  unwraps the user's long-term private key at login. Not every authenticator
  and browser supports the extension.
- Each credential of a user is a keyslot on the user's private key, the same
  pattern as `secret_keyslots`.
- The user key certifies a non-extractable session key. The session key signs
  each request.
- Password login is the default sign-in. A password user's key must be derived
  in the client, so the password can no longer be sent to the server. This
  requires the deferred PAKE work or a split derivation, where one output of
  the client-side derivation authenticates and another unwraps the key.
- A user who loses every credential loses the private key. Another member
  re-wraps the space keys to the user's new key.

Proposed by the user on 2026-12-01: the session key signs and never reads, and
the user key is unlocked by a touch and not at login.

- The session key signs each request, a read included. The session row stays
  and holds the public half of the session key in place of a token hash.
  Expiry, revocation and the Sessions page work as they do today. A bearer
  token no longer exists. Replaced on 2026-12-03: a read is made in a read
  session, which has a token and no key, and the key of a write session
  signs writes alone (see
  [Read sessions and write sessions](#read-sessions-and-write-sessions)).
- A touch unlocks the user key. The page holds it for a short time, so several
  reveals need one touch, and then drops it.
- The page relies on its own honesty to drop the key. The primary cannot check
  it.

| Action | Needs the unlocked user key |
|---|---|
| Write a secret version | No. The writer encrypts to the space public key |
| Reveal a secret | Yes |
| Add a member to a space, or change the space key at a removal | Yes. It wraps the space private key |
| Sign a grant or a node approval | Yes. A node checks these against the user key |
| Open a write session | Yes. The user key signs its certificate. Agreed on 2026-12-03 |

### Node key

A node already generates a TLS key before enrolment. Its enrolment identifier
is the SHA-256 of that key's SubjectPublicKeyInfo, and the worker logs it for
the operator to compare (`api.md`, Nodes).

### Recovery key

Each space key is also wrapped to a recovery key derived from the recovery
code. Without it, the loss of every user key loses the secrets.

### Root key

Proposed by the user on 2026-12-01. Built since 2026-12-07 as a record with
no keys of its own: the `RootKey` entity of the core stream
([secrets.md](../engineering/secrets.md), [auth.md](../engineering/auth.md#root-key)).
The public keys, the signatures and the wraps of the space keys below are
not built.

The steps so far:

- **2026-12-03, agreed by the user.** The master password and the root
  session are gone, the installer prints the root key, and the dashboard
  asks the first cluster admin to rotate it. The root key was the code of a
  keyslot on the SMK and no entity.
- **2026-12-07, stated by the user.** The root key is an entity. The table
  below holds what was stated.

| Statement of 2026-12-07 | Standing |
|---|---|
| A root key is a record of the core stream | Stated by the user. Built |
| A cluster admin replaces a root key that is lost, since no other identity holds a key of enough power | Stated by the user. Built: a cluster admin rotates the key, and so does the host command |
| The recovery code is dropped as a concept. There is the root key alone, which creates the first cluster admin and recovers one. No name in the code, the contract, the data model or the docs keeps the term. The recovery of a user is another concept and keeps its names | Stated by the user. Built |
| The key of an existing cluster is promoted to a `RootKey` record with no action of a user. The scheme of the wrap does not change | Stated by the user. Built as a write of the primary's node at an open |
| `opendeploy primary new-root-key` stays while the primary is trusted. It goes when the double encryption and the signatures come | Stated by the user |
| The primary is still fully trusted. The first version holds no public key and checks no signature | Stated by the user |
| A rotation creates a record and revokes the one before. A revoked record keeps its wrap, which the write log holds in any case. A copy of the log and a revoked key still open the SMK. This is a deliberate gap, left to the work on encryption | Stated by the user |
| The primary refuses a revoked key wherever it takes one: the three root admin requests, the unlock of the secrets, and a restore | Stated by the user. Built |
| A write made with a root key names the record by its id | Proposed by the assistant, agreed. Built. The genesis block names no record, since it precedes the first |
| The dashboard asks for a rotation again after the promotion, since the primary's node authored the record | Raised by the assistant, accepted by the user |
| The writes of a root key stay operations of the queue | Raised by the assistant, accepted by the user |

The record as built holds an id, the wrap of the SMK (its version, the
wrapped bytes, the nonce and the salt of the key derivation) and the time it
was revoked. The target record is below.

Until 2026-12-03 an install printed one secret and an admin generated a
second. The master password was checked by the primary against a hash and
opened a root session. A second code opened a keyslot on the SMK. The
proposal replaces both with one key, the root key. The master password
becomes that key, or a recovery phrase that unlocks it.

```text
RootKey {
    id
    created_time
    signing_public_key
    wrap_public_key
    revoked_time
}
```

The user's sketch has one `public_key`. The two public keys are an addition
made here: a key that signs and a key that a space key is wrapped to are
different kinds of key. Both are derived from the one phrase.

| Rule | Standing |
|---|---|
| The first root key is created in the genesis block of a cluster, with the first settings and spaces. The installer prints it | Proposed by the user |
| A cluster may hold more than one root key | Proposed by the user |
| A write that adds or revokes a root key is signed by a root key | Proposed by the user on 2026-12-01. Changed on 2026-12-07: a cluster admin replaces a lost key |
| The write that adds a root key carries a wrap of every space key to the new key. The caller makes the wraps before the write | Proposed by the user |
| A cluster admin replaces the printed key at the first sign-in with one that was never printed | Proposed by the user |
| A revoked root key stays in state, because older writes are checked against it | Proposed here. Built |
| One root key that is not revoked always remains | Proposed here. Built as the rotation, which creates one in the write that revokes the other |
| The root key is the genesis key of the [authority chain](#authority-chain), the [recovery key](#recovery-key), and the key that signs a [manual change](primary-replication-and-acceptance-rule.md#manual-change) of the leader | Proposed here. The notes name these as three keys |

The user raised two forms: an entity, and a list under the cluster settings.
The entity was chosen on 2026-12-07.

- The author of a write refers to a root key by its id (see
  [The author of a write](#the-author-of-a-write)).
- A revoked key has to stay. An entry of a settings list can be removed.
- A user with update on the cluster writes the settings today. A root key is
  written by a root key alone.

What it replaces:

The left column is the code before 2026-12-03. The first three rows and the
last are gone from the code since then, with no key in their place yet.

| Before 2026-12-03 | With a root key |
|---|---|
| The hash of the master password in the cluster settings | A public key. The primary cannot act as the root |
| A root session: a `UserSession` of kind `Root` that names no user | No session. The page holds the key while it is open and signs each request with it, a read included |
| A root session creates a user or a link | A write that creates a user or a link, signed by the root key |
| `POST /v1/auth/open-session` | Probably not carried over. The root key would certify a session for a user whose own key did not. The operator issues a recovery link |
| A keyslot on the SMK that a code opens (the wrap of a `RootKey` record since 2026-12-07) | A wrap of each space key to the root key |
| A user with update on the cluster saves a new master password | Open. See below |

Limits:

- The installer generates the first key on the primary's host, so the primary
  has seen the private key until the first replacement. An installer that
  takes a public key made on the admin's machine avoids this. Not decided.
- The phrase is generated and never chosen. Every node holds the public key,
  so a chosen phrase can be guessed offline. The endpoint that saves a master
  password accepts a supplied one today.
- Revoking a root key does not protect what it could already open.

Answered on 2026-12-07: a cluster admin replaces a root key that is lost,
and a root key is in the core stream. The rule above that a root key alone
adds or revokes one changes with it: a cluster admin does.

Open:

- How a worker that reads no core holds the root key it checks a control
  entry against.
- What a cluster admin signs a replacement with, and what stops a
  compromised primary from stating one. Today the primary is trusted.

### Invites, recoveries and approvals with keys

Invites, recoveries and approvals were built on 2026-12-03 without keys (see
[auth.md](../engineering/auth.md#invites)). Agreed that day: each step gains
its key later with no change of flow.

| Step | Built, without keys | With keys |
|---|---|---|
| An invite or a recovery | Holds the hash of the token in the link | Holds the public key the link's secret derives |
| Following a link | The request presents the token. The user sets a password or a passkey | The create is signed by the link's key and carries the user's public key |
| A locked user's own writes | Checked by the primary | Signed by a write session the user key certified |
| Approval | Grants and the status | Also the wraps of the space keys, after the fingerprint of the user key is compared |
| A root key action | The root key, checked by the primary by opening the wrap of its record | A signature by the root key |

Agreed with the design: one author kind for each entity that signs a write.
`NodeInvite` got its own kind (6) when node invites were built on
2026-12-06, without keys
([api.md](../engineering/api.md#node-enrolment)).

| Step of a node | Built, without keys | With keys |
|---|---|---|
| A node invite | Holds the hash of the token in the link | Holds the public key the link's secret derives |
| The request for enrolment | A write of its own group, which the handler submits as the invite once it has checked the token. The certificate request is beside the write and proves the key of the machine | The write is signed by the link's key, and states the public key of the node |
| Acceptance | A user makes the node a member. The primary signs a certificate for the key on each read by the machine | Also the wraps of the space keys for the node, after the approver compared the identifier |

`AgentSessionInvite` got its own kind when it was built on 2026-12-07,
without keys ([auth.md](../engineering/auth.md)). Stated by the user that
day: a user makes a link before an agent may ask for a session of that
user, the request is a write the link authors, and the user still approves
each request. The primary builds the write in the handler from the token,
so an agent signs nothing. A signature by the link's key is a later step
that an agent then makes.

Read by the assistant on 2026-12-07, against the code, for an invite or a
recovery whose link holds a key:

- **A holder states the create of the user alone.** The id comes from a
  placeholder, and the count of uses is a reaction of the primary, as it is
  for a node invite.
- **A holder states its credential in a form it can make.** The primary
  hashes a password today, and a browser cannot state that hash. The
  credential becomes the public key of the user, or a passkey.
- **The secret of a link reaches the primary.** A link is a path of the web
  UI the primary serves, so the primary reads the secret and can sign as the
  link. The approval, with the fingerprint a cluster admin compares, is the
  gate. A secret in the fragment of the link, which no request carries,
  holds only with a client the primary does not serve.
- **A recovery is harder than an invite.** Its write is an update of a user
  the holder cannot read, with the end of every session of that user. The
  ends are a reaction of the primary, and the update needs a form the
  holder can state without the entity.

Not built:

- A signature on the request for enrolment, and the wraps for a node at its
  acceptance. The node invite itself is built.
- The wraps of space keys at an approval, the fingerprint check, and the move
  of space keys to a new epoch when credentials were stolen.
- More than one root key, and the keys of a root key. The record is built.
- A rule that removes an unapproved user after a time. The user decided on
  2026-12-03 that an unapproved user stays until an admin rejects it.
- A wider rule for who may approve or unlock a user: anyone whose permissions
  are strictly greater than the locked user's. Set aside by the user as more
  complicated to build. A cluster admin alone approves today.

Open:

- Whether a recovering user may be rejected, and whether a user may be
  deleted at all.
- Whether the root key recovery of an admin should lock it for an approval
  when another admin exists.

## Two-key secrets

### Layer order

The identity half is the inner layer. The primary half is the outer layer.

- Layers are removed outer first, and the party that removes the last layer
  sees the plaintext. With the primary's layer inside, the primary would
  perform the final decryption and see the value.
- With the primary's layer outside, the primary removes its layer first and
  hands on a ciphertext it cannot read.
- The primary's layer sits on secret versions only. The wraps of a space
  private key to its members carry no primary layer, so a membership change
  needs nothing from the primary's key.

| Action | What changes | Needs the primary's key |
|---|---|---|
| Add a user or node to a space | The space private key is wrapped to the new member | No |
| Remove a member | A new space key epoch is wrapped to the remaining members | No |
| Write a secret version | The writer encrypts to the space public key; the primary adds its layer | To seal only |
| Read a secret version | The primary removes its layer; the member decrypts | Yes |
| Move a secret to another space | A read, then a write under the destination space key | Yes |

The primary's key is used at two moments: sealing a new version and unsealing
one for a reader. A move is an unseal followed by a seal. Every read therefore
passes through the primary's authorisation check.

- **A membership change hands out the identity half only.** A member, or
  anyone a member wraps the space key to, reads nothing until the primary
  unseals for them.
- **The space key is the cryptographic boundary.** Distinctions inside a space,
  such as reveal on one secret but not another, or a node limited to the
  versions its instances pin, are enforced by the primary's check alone. They
  do not hold against a compromised primary.
- **A cross-space move changes behaviour.** Today a move rewrites the identity
  row and never re-encrypts. Under this design a member of the source space
  re-wraps the DEK of every version to the destination space key, so moving a
  secret requires holding the source space key.

Shamir's secret sharing is not used. It splits a secret among holders who
combine shares to reconstruct it, and the party that combines them sees the
secret. The access rule here is "the primary and any one member", which
layering expresses directly. Shamir's scheme fits one optional use: splitting
the root key among custodians.

### Read path

1. An identity requests a secret version.
2. The primary checks authorisation and removes the outer SMK layer.
3. The primary returns the value ciphertext and the DEK still wrapped to the
   space key.
4. The identity unwraps the space private key with its own key, unwraps the
   DEK, and decrypts the value.

The primary never holds the DEK or the plaintext.

### Write path

1. The writer generates a DEK and encrypts the value.
2. The writer wraps the DEK to the space public key.
3. The writer signs the version (see
   [Secret versions](#secret-versions)).
4. The primary adds the outer SMK layer and commits.

### What the primary half provides

The primary half is an online gate.

- A database copy plus a stolen identity key does not open a secret.
- Every decryption is an event the primary can log.
- Revocation takes effect for every version the identity has not yet fetched.

With several primaries, the leader and its standby hold the primary's key and
unseal only what accepted state permits. See
[Secrets](primary-replication-and-acceptance-rule.md#secrets).

### Node fetch scope

The primary already limits a node to the secret references that its instances pin (`GetV1ClusterSecrets` in
`backend/app/primary/clusterhandler/handler.go`, through
`allowedRefs(...).allSecretsAllowed`). The same check applies to removing the
outer layer. A compromised node alone therefore reaches the values its
deployments reference, as today.

### Access removal

| Case | Outcome |
|---|---|
| Versions the identity already fetched | Knowledge cannot be revoked. The remedy is rotating the credential itself. The primary's fetch log is the exact rotation list |
| Old versions the identity did not fetch | The primary refuses its half. No re-encryption is needed |
| Future versions | The space key moves to a new epoch, wrapped to the remaining members only |

A new epoch covers the case where a removed identity later colludes with a
compromised primary. It does not re-encrypt any secret: it is one new key pair
and one wrap per remaining member.

### Removed identities and forward secrecy

A node that once held a space key and kept it can read that space with the help
of a compromised primary, after its eligibility is removed. Two cases differ.

| Case | Remedy |
|---|---|
| The node was compromised while it was eligible | Rotating the credentials it could read. No key scheme helps, because it could copy the space key |
| The node was honest while eligible and is compromised later | The node deletes what it no longer needs, so a later compromise finds nothing |

The second case is closed without rotating any secret.

- **The node deletes the space key when it loses eligibility.** This follows
  the existing patterns: an evicted node wipes, and the retention sweep drops
  values no instance references.
- **Wraps are addressed to a rotating receive key.** The node's long-term key
  only signs. The node holds one receive key pair at a time, with a generation
  number, and publishes the public half signed by its long-term key. A member
  wraps a space key to the current generation, and the wrap names that
  generation.
- **The node rotates after each delivery.** It unwraps every wrap addressed to
  the current generation, stores the space keys in a local keystore sealed
  under its machine key, and publishes the next generation. It deletes the old
  private key once it has processed the write log past its own publication. The
  wraps in the log then open for nobody.
- **One receive key serves every space.** Several changes in quick succession
  address the same generation. The primary refuses a wrap that names a stale
  generation, and the client retries with the current one. The log's order
  therefore guarantees that no accepted wrap names a deleted key.
- **The node takes no part in the mutation.** The current receive key is always
  already published.
- **An editor never waits for a rotation.** A wrap does not use up the receive
  key. A generation becomes stale only when the next one is published, so a
  usable generation exists at every moment.
- **An offline node keeps its current private key** until it collects the wraps
  waiting for it.
- **Write order matters on the node.** It persists the unwrapped space keys
  before it deletes a receive private key, and persists a new private key
  before it publishes the public half.
- **A derived key does not give the same result.** If a member derives the
  node's next public key from a tweak that is visible in the log, a later
  compromise of the new private key yields the old one.

Re-encrypting existing versions under a new epoch does not close either case.
The write log is never compacted, so the old ciphertexts and their wraps
remain available to a compromised primary.

| Event | Action |
|---|---|
| Routine removal of a node from a space | The node deletes the space key. The space key moves to a new epoch |
| Suspected compromise of a node | The same, and the credentials that node could read are rotated |

The same reasoning applies to a user removed from a space: the user's client
rotates the user key pair at the next sign-in and re-wraps the space keys the
user still holds.

The design defends against a single compromised party and against the later
compromise of a party that was honest while authorised. It does not defend
against a party that was compromised while authorised, or against a compromised
primary that colludes with a current member of a space.

### Signing can be revoked and reading cannot

Recorded on 2026-12-01.

| Power | Who exercises it | Can it be revoked |
|---|---|---|
| Signing | Another party checks the signature, against the log | Yes |
| Reading | The holder decrypts alone, with no other party | No. It can only be prevented in advance |

Signing:

- A revoked key still makes valid signatures. A verifier accepts a write only
  when its key is not revoked at the position of the write in the log.
- The revocation is an entry of the log. The honesty of the key holder is not
  needed.
- The verifier has to have seen the revocation. A primary that withholds it
  from a node is the freeze of [Freshness](#freshness).
- The expiry inside the certificate of a session key bounds that with no
  server.
- The primary needs no key to stop a session. It refuses the session's
  requests, which it can always do.

Reading:

- What an identity fetched stays known to it.
- Each mechanism moves the reliance to one party. None removes it.

| Mechanism | What it protects | It relies on |
|---|---|---|
| A second party that is needed for each read | Versions the identity did not fetch | The primary refusing |
| A new epoch of the space key | Versions written after the removal | Nothing |
| A holder that deletes its key | Old wraps in the log, against a later compromise of the holder | The holder |
| A key held in hardware | The key of the holder | The device |

With two keys, a read after a removal needs both the removed identity and the
primary to act against the rules.

### Hard deletion after a removal

The goal was stated by the user on 2026-12-01. No mechanism is chosen.

The goal: an attacker takes the primary after an identity was removed, holds
its disk and its keys, and has the help of the removed identity. The attacker
opens nothing that the identity had not already fetched, because the material
it needs was deleted.

The discussion called the space key the shared key, because the unit of the
key may not stay the space. This section keeps the name space key.

The design above does not meet the goal. The removed identity kept the space
key of every epoch it held, every DEK is wrapped to one of those, and the
primary's key is on the disk.

What does not meet it:

| Idea | Why not |
|---|---|
| Deleting or zeroing the wrap of the removed identity | The identity kept the space key itself |
| A new epoch alone | The older versions stay wrapped to the old space key |
| A stream of their own for the keyslots | A stream is pruned from its front only |
| Zeroing bytes in the log | Every copy has to be rewritten: the standby, the backups and the bucket. The hash of a block has to be over a form that leaves the bytes out |

The principle that follows: a key is deleted, and the log is not touched. The
key that is deleted is held outside the log.

#### Candidate 1: an outer key for each epoch

1. The primary's outer key is one for each epoch of a space key, in place of
   one SMK for the cluster.
2. It is held in a local key store on the leader and the standby, outside the
   log. A copy wrapped to the root key is in the log for recovery.
3. At a removal the remover's client makes the new space key and wraps each
   DEK of the space to it. The primary seals each under a new outer key.
4. The primary and the standby delete the old outer key.

The old DEK wraps in the log then open for nobody but the root key, and the
new ones need a space key the removed identity never held.

#### Candidate 2: the primary adds a layer

The primary makes the pass alone. It removes the old outer layer of each DEK
wrap, encrypts the result to the new space public key, and seals it under the
new outer key. A reader removes the layer of the new space key and then the
layer of the old one.

| | Candidate 1 | Candidate 2 |
|---|---|---|
| Who makes the pass | A member's client that holds the old space key | The primary |
| Layers on a DEK | One | One more for each removal since the version was written |
| What a remaining member needs | The new space key | The new space key and the older ones |

#### The cost of candidates 1 and 2

Both write one wrap for each secret version of the space at each removal. The
user's objection on 2026-12-01: at the target of 100,000 nodes a cluster has
thousands of developers, and a space may hold 100,000 secrets. A pass of that
size at each removal is not acceptable.

A further layer of keys does not reduce the count. A removed identity kept
every key it could reach. Each ciphertext that stays on the primary's disk and
opens with a key the identity held has to be replaced, and those are the DEK
wraps, whatever key sits above them.

#### Candidate 3: a split key with share refresh

To explore. Not checked by a cryptographer, and not compared with a system
that uses it for this purpose.

The two layers become two shares of one key. The construction is threshold
ElGamal decryption with two parties, with the proactive refresh of the shares.

| Part | Statement |
|---|---|
| The key | A space has one key pair. The private key is `s = a + b`, and nobody holds `s` |
| The shares | The members hold `a`, wrapped to each of them as the space private key is today. The primary holds `b` |
| A write | The writer encrypts the DEK to the public key and cannot read. Unchanged |
| A read | The primary applies `b` to the requested DEK wrap after its check and returns a partial result. The member completes it with `a`. The shares are never combined |
| A removal | A random `r` is chosen. The members' share becomes `a + r` and the primary's becomes `b - r`. The primary deletes the old `b` |

The sum does not change at a removal, so the public key and every DEK wrap
stay as they are.

| After a removal | Result |
|---|---|
| The old `a` of the removed identity with the new share of the primary | They sum to `s - r` and open nothing |
| A remaining member | It receives `r` wrapped to its key and adds it to its share |
| The cost | One wrap for each remaining member, for any number of secrets |

What carries over from candidate 1:

- The primary's share is what is deleted. It is held outside the log, with a
  copy wrapped to the root key in the log.
- A version the removed identity already fetched stays known to it.

What differs from the layered design:

- The remover does not need to hold `a`. It delivers `r`.
- The primary still gates each read of each secret version.
- Shamir's scheme was set aside in [Layer order](#layer-order) because the
  party that combines the shares sees the secret. Here nothing is combined.
- The layered design has a symmetric outer layer. A split key has none (see
  the last row below).

What needs care:

| Point | Statement |
|---|---|
| It is not a library call | HPKE has no split decryption. The arithmetic is short, and it would be written here |
| Creating the key | The primary proves that it knows its share. Without the proof it can choose its public half so that it knows the whole key |
| A wrap carries a proof | The writer proves that it knows the secret of the wrap, bound to the secret version. Without it a member writes a wrap copied from another secret, asks the primary for the partial result, and opens that secret. This is the chosen-ciphertext attack that Shoup and Gennaro close |
| What the primary applies its share to | A wrap stored in the log. Never a value the client supplies |
| A node that is offline | It holds an old share until it applies the refreshes that wait for it. A share has a generation number |
| The value `r` | It is not kept in the clear on the primary or in the log |
| A quantum attacker | The key rests on the discrete logarithm, as the HPKE wraps and the signatures of this note do. A copy of the log with the public key then opens every wrap. A symmetric layer at rest over the wraps, under a key of the primary, restores what the SMK layer gives against a copy of the log |

Background:

- Threshold decryption is from Desmedt and Frankel (CRYPTO 1989), over
  ElGamal.
- The refresh of shares is proactive secret sharing: Ostrovsky and Yung
  (1991) for the model, Herzberg, Jarecki, Krawczyk and Yung (CRYPTO 1995)
  for the scheme.
- Security against chosen ciphertexts is from Shoup and Gennaro (EuroCrypt
  1998), with a proof in the random oracle model.
- [Mediated cryptography](#mediated-cryptography) is the same idea for RSA: a
  key split between a user and an online mediator.

The cost of candidate 3 grows with the members of a space. A removal delivers
`r` to each remaining member, and a space may hold 100,000 nodes. The design
above has the same cost: a new epoch is wrapped to each remaining member.

#### Candidate 4: a share for each member

Raised on 2026-12-01 after candidate 3. To explore, with the same standing.

Each member `i` holds a share `a_i` of its own, and the primary holds a share
`b_i` for each member, with `a_i + b_i = s` for every member. This is the
layout of mediated cryptography.

| Part | Statement |
|---|---|
| A read | As in candidate 3, with the member's own pair of shares |
| A removal | The primary deletes `b_i`. Nothing is sent to another member, and no share changes |
| An addition | An existing member `i`, the new member `j` and the primary make the pair for `j`. `i` picks `w` and sends `a_i - w` to `j` and `w` to the primary. `j` picks `u`, sends it to the primary and keeps `a_j = a_i - w - u`. The primary keeps `b_j = b_i + w + u` and deletes `w` and `u` |
| What each party learns at an addition | `i` does not learn `a_j`. `j` does not learn `a_i`. The primary learns neither |
| The removed member's share with the share of another member on the primary's disk | They differ from `s` by `a_i - a_j`, which was `b_j - b_i`, and `b_i` is deleted |

| | Candidate 3 | Candidate 4 |
|---|---|---|
| Cost of a removal | One wrap for each remaining member | One deletion |
| A member that is offline at a removal | Holds an old share until it applies the refresh | Not affected |
| What the primary holds outside the log | One share for each space | One share for each member of each space |
| A wrap of the members' share in the log | One for each member | None. A member's share is never in the log whole |

#### A new key beside a refresh

Recorded on 2026-12-01 for candidates 3 and 4. Not decided.

A refresh or a deletion changes the shares and keeps `s`. A matched pair, the
share of a member and the share the primary held with it at one time, still
sums to `s`. It opens every wrap made to that key, a wrap written after the
pair was taken included. Proactive secret sharing states this limit: it holds
while both shares of one period are not taken.

A new key is an epoch, as in the layered design: a new `s` and a new public
key, to which new versions are wrapped. The two mechanisms are used together.

| Attacker holds | Shares changed, same key | A new key since the pair was taken |
|---|---|---|
| An old member share and the primary's disk of today | Nothing | Nothing |
| A matched old pair and the log of today | Every version in the log | The versions wrapped to the old key that are still in the log |
| A matched old pair and what a version held | The remedy is a change of the credential itself | The same |

| When a new key is made | Reason |
|---|---|
| A compromise of the primary is suspected | A share of the primary may be matched with a member's later |
| On a schedule | It bounds what an unnoticed matched pair opens |
| A change of algorithm, such as a post-quantum one | The only case that needs a new wrap of each DEK. It can be made as each secret is next written |

- A new key needs no pass over the secrets. The old key keeps its shares, and
  they are refreshed and deleted as before.
- In candidate 3 a new key is one wrap for each member.
- In candidate 4 the primary can add one value to each of its shares, and no
  member takes part. An attacker that holds the primary's shares from before
  and after the change computes that value. A new key that holds against that
  needs a value from the members, which is a delivery to each member.

#### Other techniques listed

Listed on 2026-12-01 and not assessed. None is chosen.

| Technique | What it would answer | Note |
|---|---|---|
| Proxy re-encryption (Blaze, Bleumer and Strauss, 1998; the Umbral library) | Removal with no pass over the secrets. The primary holds a re-encryption key for each member, and a member never holds the space key | The arithmetic is close to candidate 4. Libraries exist. A holder of the space key is still needed to add a member |
| An oblivious key service with updatable encryption (Jarecki, Krawczyk and Resch, CCS 2019) | The primary's half as a key service that does not see what it unlocks, with a rotation of its key | The closest published design for a storage system. The paper was not read |
| A key tree (TreeKEM in MLS, RFC 9420) | The cost of a removal in the members of a group, when one key stays wrapped to every member | Made for messages. Reported costs lie between `log n` and `n`. Not needed with candidate 4 |
| OPAQUE (RFC 9807, July 2025) | How a password user derives a key without sending the password, an open question of this note | The client derives a key from the password that the server never sees |
| FROST threshold signatures (RFC 9591) | A root key held by several admins, any `k` of `n` of whom sign. The verifier sees an ordinary signature | Also a candidate for an elector that is a group |
| A hybrid post-quantum KEM for wraps (X-Wing: X25519 with ML-KEM-768) | A copy of the log taken today and opened later with a quantum computer | An IETF draft. It does not combine with a split key: threshold ML-KEM decapsulation takes hundreds of rounds in a 2026 preprint |
| A witness that co-signs the head of the log | The freeze and the fork of [Freshness](#freshness) | The technique of transparency logs. From memory |

Not listed: attribute-based encryption, whose known weak point is revocation,
and general multi-party computation or fully-homomorphic encryption, for their
cost.

### ACME certificates

The certificate of a hostname is an internal secret of space 0, under the
primary's key alone (see
[networking.md](../engineering/networking.md#acme-certificates)). With
two-key secrets the initiator would encrypt the certificate before it
reaches the primary. Two candidates were discussed on 2026-11-30 for who can
open it:

- A key for each hostname wrapped to the spaces the domain policies allow,
  with the wraps made when a policy changes.
- A wrap to the spaces that publish the hostname.

Stated by the user on 2026-12-06, which takes the first:

- The certificate is wrapped to every space that the domain policies allow
  to publish the hostname, whether or not the space publishes it.
- The restriction is the primary's. It does not open its side for a node
  that publishes nothing of the hostname, as for other secrets.
- A space gains a hostname when the space is created or when a domain policy
  changes. Both are acts of a cluster admin, and the admin makes the wrap
  for that space.

A wrap by policy gives a space nothing the policy has not given: a space the
policy allows can publish the hostname and receive the certificate. Under
the default policy, which allows every space every hostname, the pair that
opens a certificate is the primary and a member of any space.

Raised by the assistant the same day and not answered:

- The admin has to hold the key to wrap it. A cluster admin does not hold
  every space key, so the initiator would also wrap each certificate to
  space 0.
- No user is present at issuance or at a renewal. The initiator takes the
  allowed spaces and their public keys from the primary, and a node that is
  not a verifier checks nothing, so a primary can add a recipient.
- A primary can obtain a certificate of its own for a hostname the cluster
  serves, until an answering node checks that the initiator signed the
  challenge. This bounds what the encryption of a certificate gains against
  the primary.
- The create of a space becomes a key operation: under the default policy
  the admin's client wraps every certificate of the cluster for the new
  space. Whether the write carries the wraps and is refused without them is
  open.
- A space that a policy stops allowing keeps the wraps it has until the next
  renewal, which makes a new key.

### Boundaries finer than a space

Inside a space the boundary is policy. Making it cryptographic means sealing
per deployment or per placement instead of per space.

| Granularity | Who seals for a node | Number of wraps | Work on change |
|---|---|---|---|
| Space (this design) | A member, at node approval | Spaces × (members + eligible nodes) | Membership changes only |
| Deployment version | The deployer's client, at signing, to every node eligible for the deployment | Live versions × (pinned secrets + eligible nodes) | Every deploy; every node join re-wraps for all live versions |
| Placement | An independent scheduler identity that decides placement and holds every space key | Placements × pinned secrets | Every placement, rollover, reschedule, and scale event |

- The placement form needs the party that decides placement to be the party
  that seals, and to be separate from the primary. Otherwise a compromised
  primary places any signed deployment on a colluding node.
- That identity holds every space key and is on the failover path. In a managed
  service it runs on the customer's side.
- Finer sealing narrows one case only: a compromised primary that colludes with
  a compromised node. It moves the concentration of keys from the nodes to the
  scheduler identity.

The space stays the cryptographic unit because it is already the unit of
authority. Accepted position AP-1 in `auth.md` gives anyone who can deploy in a
space every secret bindable from it. A customer who needs a hard boundary
between two sets of secrets uses two spaces with separate node eligibility.

A deployment may pin secrets from its own space or from the global space. Every
node that may run such a deployment therefore holds the global space key.

### Node enrolment and space eligibility

- The approving user's browser unwraps each space key it holds and wraps it to
  the node's public key.
- An approver can pass on only the keys they hold. Approving a node and letting
  a node run a space become separate acts.
- No user is online at failover. A node can run only what was wrapped to it
  beforehand, so node-to-space eligibility is a signed grant and the scheduler
  places a deployment only on eligible nodes.
- Node access policies, added on 2026-11-25, scope nodes to spaces today
  (`docs/product/deployments.md`). They are primary-trusted records, not
  signed grants.

### Consistency of space key wraps

A secret write holds one encryption. The value is encrypted under the DEK, and
the DEK is wrapped to the space public key. The primary's layer is nested over
that wrap. A writer therefore cannot give two readers different content,
provided that every member holds the same space private key.

The space private key is the item that is encrypted once per recipient. This
happens when a member is added, when a node is approved, and when a new epoch
is made. The primary cannot open a wrap, so it cannot check one.

A member that writes the wraps can attack in two ways.

| Attack | Result |
|---|---|
| A wrong key is wrapped to one recipient | An online node finds it at its next unwrap. The recovery key and an offline node find it at recovery or at failover |
| Different valid keys are wrapped to different recipients | Some readers cannot decrypt. A writer that knows both keys can also build one ciphertext that opens to a different value under each key, because AES-GCM and ChaCha20-Poly1305 do not commit to the key. Users reveal one value and nodes run another, under one signed ciphertext hash |

The attacker already holds the space key. The attacks affect availability and
audit. They do not affect confidentiality.

#### Wrap with an equality proof

The wrap is built so that equality across recipients can be proved.

1. The member picks a random group element `M` and encrypts the space private
   key once under a key derived from `M`. Every recipient shares this one
   ciphertext.
2. The member encrypts `M` to each recipient with ElGamal, using one random
   value for all recipients, and attaches a Chaum-Pedersen proof that every
   recipient ciphertext holds the same `M`.
3. The primary and every node verify the proof before they accept the record.
4. Each recipient checks on unwrap that the private key matches the space
   public key in the signed epoch record. The epoch is used for new secret
   versions after a recipient other than the author has confirmed it. An
   eligible node is online and confirms without a user.

Every recipient provably decrypts the same bytes, so one check by an honest
recipient covers the recovery key and the offline nodes.

| Property | Value |
|---|---|
| Record size | About 32 bytes per recipient and one 64-byte proof |
| Work | A few scalar multiplications per recipient, on a path that runs at human rate |
| Group | Every identity key that receives a wrap is on one prime-order group, for example ristretto255 |
| Published keys | Each carries a proof of possession. Reusing one random value across recipients is secure only when recipient keys are registered this way |
| Binding | The proof is bound to the record it travels in, because plain ElGamal ciphertexts are malleable |
| Standards | This wrap leaves HPKE for a custom protocol, which needs review |
| Post-quantum | The technique has no low-cost equivalent for a lattice KEM |

The sizes and timings are estimates from memory. Nothing was measured.

#### Alternatives

- **A proof over the HPKE ciphertext as it stands.** This needs a
  general-purpose proof system over the key derivation and the cipher. The
  proving cost is too high for this use.
- **A wrap that needs no recipient check.** Verifiable encryption of a
  discrete logarithm (chunked ElGamal with range proofs, or Camenisch-Shoup)
  lets anyone check that a wrap holds the private key of the space public key.
  It costs kilobytes per recipient and more proving time. It is not needed
  while an eligible node confirms each epoch.

A key-committing AEAD for secret values removes the split-value attack
independently of the proof.

### Conflicts with the current design

- **`PostV1SecretsGenerate`** produces the plaintext inside the primary. Under
  this model the primary sees a generated value before it is sealed.
- **Space 0 secrets** (cluster CA, web TLS, ACME account key) stay under the
  primary's key alone, because the primary needs them for unattended boot.
- **The cluster CA stays with the primary.** A node certificate alone must
  never earn a key wrap.
- **Total key loss.** If every user key and the root key are lost, nobody
  can sign a grant or a deployment. The secrets remain readable by eligible
  nodes, which hold the space keys, and the cluster keeps running without a way
  to change it. This is the cost of removing the primary as a trust root.

## Signed mutations

### What is signed

- The client signs the request, not the result. The primary assigns ids, the
  block number, and the clock, so the client cannot sign the event that the
  primary logs. The logged unit was a `CoreWriteUpdate` when this was
  written, and is a `WriteEvent` of a block since 2026-12-02.
- Since 2026-12-03 the client signs the write event: one signature over the
  author, the session, the client's time and the hash of the header and of
  the body of each mutation, with the ids its creates are assigned replaced
  by their positions. A consumer of blocks checks it, and a leaf of a state
  tree holds none (see
  [What the author signs](event-log-storage.md#what-the-author-signs)).
- The form of 2026-11-30 was a signature for each mutation of the entity
  types that nodes act on, over the version, the client's time and the
  canonical encoding of the entity.
- One canonical encoding was specified for the client, the primary and a node,
  with prune rules naming what the server sets. Proposed on 2026-12-03 in its
  place: the stored bytes are the bytes the author sent, so no encoding is
  repeated (see
  [Stored bytes as signed bytes](one-write-endpoint.md#stored-bytes-as-signed-bytes)).
- The position of 2026-11-23 was that protobuf encoding is not canonical, so
  the stored bytes are the signed bytes and are never re-encoded. It is
  replaced. A checker builds the signed input from the entity it holds.
- The block number, the write number, the time and the author of an event
  sit in its header and on its block, apart from the body of each mutation,
  so what the server fills stays outside the signature. Until 2026-12-02
  they were `seq`, `time` and `actor` on `write_events`.
- Where a signature on a request that is not an entity write goes is open.

### The author of a write

Proposed on 2026-12-01. Written in the data model files on the same day:
`AuthorKind` and the fields of an event in `block_log_proposed/block.dm`, and
`Authorship` in `state_trees/write_metadata.dm`.

When this was proposed the author of a write was one signed integer: 0 was
the primary, a positive number a user, and a negative number the agent of a
user. A write signed by a [root key](#root-key) had no place in it.

Built on 2026-12-02 without signatures and without a root key entity. The
header of an event holds `author_kind`, `author` and `session`, and the
signed integer is gone from the code, the tables and the wire. Every write
names its author, which the user agreed that day. A write made with the
root secret (the master password until 2026-12-03, the root key since) is
authored by the root key, with id 0 and no session. Since 2026-12-03 an
invite and a recovery are author kinds too. The
author rule of each write site was chosen while building (see
[The author of a write](../engineering/api.md#the-author-of-a-write)).

```text
authorship {
    author_kind: User | Node | RootKey
    author: u64      // the id of the user, the node or the root key
    session: ?(UserSession.id | AgentSession.id)
}
```

| Part | Statement | Standing |
|---|---|---|
| `RootKey` | The author is a root key, and `author` is its id. The name is `RootKey` and not `MasterKey` | Agreed |
| `Node` | One kind for a node and for the primary. The primary is a node that the control entries give the right to write. A write of the scheduler names the node that led | Direction from the user |
| `session` | The session whose key signed the write. Activity can be traced for each session, and the field names the key a verifier needs. It is absent for a node and for a root key | Raised by the user. Supported here |

Open:

- An agent. A negative author marked the agent of a user. It becomes a
  kind of its own, or a fact of the session the write names. The data model
  files take the second: `session` is a user session or an agent session, and
  an agent is a user whose session is an agent session. The code follows the
  data model files since 2026-12-02. The choice between the two is not
  confirmed.
- A write made outside a session, such as a sign-in. The data model files
  let `session` be absent for a user and forbid it for a node and a root key.
  Built on 2026-12-02: a sign-in is authored by the user with no session,
  which was chosen while building.
- A check of a core write needs the public key of the session. Decided by
  the user later on 2026-12-02: sessions are part of core. A holder of core,
  a distributor included, holds the sessions themselves, so a write carries
  the author's signature and no certificate. The session entities do not
  hold a public key yet.
- Set aside the same day: sessions as a stream of their own with the fold
  of core reading core alone, where a write carried the certificate the
  user key gave the session key (`SessionCertificate`, removed from
  `datamodel/block_log_proposed/block.dm`). It kept a signature checkable
  after its session was pruned, at about 100 bytes for a write with Ed25519
  and 3.7 KB or more with a post-quantum scheme. The other candidate was a
  verifier that also consumes the sessions stream.
- Agreed on 2026-12-03: the session an event names is a write session. It is
  the one session in core, and it holds the public key. A read session is
  outside core and signs nothing. See
  [Read sessions and write sessions](#read-sessions-and-write-sessions).

### Read sessions and write sessions

Agreed by the user on 2026-12-03 as the final form. It is not built, and the
user said it is not to be built now. The code and the data model files hold
the sessions of 2026-12-02: every session is an entity of core, with a token
hash and no key.

A session as built is two things. One is a sign-in: a token that the primary
checks on each request. The other is the authority to write, which a
verifier checks. The agreed form gives each an entity of its own.

| | Read session | Write session |
|---|---|---|
| Created by | A sign-in | A step-up, at the first write |
| Where | Outside core. No verifier is sent it | An entity of core |
| Holds | The token hash, the address, the user agent, the expiry | A public key, its validity window, and the certificate the user key signed |
| Checked by | The primary alone | The primary and every verifier |
| Needs the user key | No more than a sign-in does | Yes, once, at the step-up |

- A sign-in creates a read session and no write session. It writes nothing
  to core.
- The first write steps up. The page makes a key, the user key signs a
  certificate for it, and the create of the write session is written to
  core. The key signs the writes after that.
- The certificate is used at the moment it is signed. No certificate waits
  in a page for a first write.
- A write session is authorised by the user key and not by a read session.
  No law of core names a read session.
- A page that only reads holds no key that can sign. A stolen token of a
  read session cannot write, with an honest primary or without one.
- The three levels match what a user holds: a token reads, the key of a
  write session signs, and the user key, unlocked by a touch, decrypts (see
  [User key](#user-key)).

Raised by the user and not decided: the write level lasts a shorter time
than the sign-in, and the page drops back to reading after it.

#### The write session

Proposed here. The names and the fields are not confirmed.

```text
write session {
    id
    user
    kind: Browser | Agent
    algorithm               // of the key. Ed25519 at first
    public_key              // of no other write session, a revoked one included
    not_before, not_after
    scope: ?                // a part of the user's grants. Absent means all of them
    opened_by: ?write session   // for an agent: the write session that approved it
    revoked_at: ?
    certificate             // hashed apart, as a signature is
}
```

- The certificate is the signature of the user key over the cluster, the
  user, the kind, the algorithm, the public key, the window and the scope.
  It names no read session.
- The rule of a verifier for a create: the certificate verifies under a key
  the user holds in core, the user is active, and the window is no longer
  than the cluster allows.
- The rule of a verifier for a write of a user: the event names a write
  session of that user, the event's time is inside its window, the session
  is not revoked, and the signature verifies under its key. A write the
  scope leaves out is refused.
- A write session leaves the state at `not_after` by rule, with no write.
- A scope belongs on a write session, where a verifier can enforce it. Read
  and write are not scopes of one session: a session that only reads has
  nothing a verifier needs, and raising a scope would need the same step-up.
- An agent session exists to write, so it is a write session from its
  start. The write that approves it is made in the write session of the
  approving user and holds the agent's public key.
- "A sign-in also opens the write level" is the same format with the
  step-up made at the sign-in. It can be a setting.

#### Revocation

Agreed by the user on 2026-12-03: a revocation needs no touch. It removes
authority. A primary that forged one would gain nothing it cannot do by
refusing writes.

Proposed here:

- A revocation sets `revoked_at` on the write session. It is an ordinary
  write, made in that session, in another write session of the user, or by
  a user with the permission.
- A revoked write session stays in the state until `not_after`. A delete
  would let the same certificate create it again.
- A sign-out revokes the read session, and the primary revokes a write
  session that was opened from the same page. These are one operation that
  leaves an event in core and a change outside it.
- When a user is removed or disabled, every write session of the user is
  invalid from that block, by rule.

#### Algorithms

Agreed by the user on 2026-12-03: the key of a session need not be
post-quantum.

- A signature has to be unforgeable when it is checked. After that the hash
  chain carries it.
- A key broken after its window helps only a primary that rewrites history
  for a verifier that never held the chain. That verifier already needs a
  head it trusts, because a primary can show it a shorter chain.
- The certificate states the window, so a forged write is confined to it.
- The argument holds for a window of days as well as hours.

Proposed here:

- Every key states its algorithm. A write session uses Ed25519 at first: a
  public key of 32 bytes and a signature of 64.
- A key that lives long is post-quantum or hybrid from the start: the user
  key, the root key, and the keys of the leader and the elector. Changing
  such a key later is a migration, where a session key changes with the next
  session.
- A passkey signs with P-256. A post-quantum user key is a key in software,
  unwrapped by the passkey PRF.
- Encryption is where post-quantum matters now. The wraps of a space key are
  in a log that the operator of a managed service holds.

A signature cannot be replaced by a channel. A session inside a channel
between the page and the primary authenticates the user to the primary. The
primary holds the keys of the channel, so it could state any write as the
user's, and a verifier is a third party. Raised by the user and answered on
2026-12-03.

#### What it costs and saves

Core is written at a step-up and not at a sign-in.

| Assumption | Sign-ins a year | With an Ed25519 certificate | With an ML-DSA-44 certificate |
|---|---|---|---|
| 50,000 users, 2 sign-ins a day each | 37 million, about 1 a second | About 10 GB | About 90 GB |

The sizes are estimates, before any signature is dropped. With the agreed
form the rows are the step-ups, which are fewer.

The share of sessions that write decides how many fewer. It was measured on
a copy of the flippingcopilot primary on 2026-12-03, a cluster of two users
who operate it.

| Sessions | Count | Wrote at least once |
|---|---|---|
| User sessions of the last 58 days | 29 | 20 |
| Agent sessions that were approved | 46 | 37 to 40 |

- The log of that cluster names the user of a write and not the session. A
  session was counted as writing when a write of its user fell inside its
  lifetime. The range for the agents is the two ways to count a write that
  falls inside two sessions.
- 24 of the 202 user writes of the period fell inside no session.
- The user said the cluster is not representative. An estimate given here,
  from how such platforms are used and not from data: 10% to 30% of the
  sessions of a person in a browser write, and 90% or more of the sessions
  of automation.
- A shorter session lowers the share that write and raises the count of
  sessions.

The costs:

- A prompt before the first write, and again when the write level has
  lapsed. It is a touch with a passkey, and the password typed again
  without one.
- Read sessions need a store outside the log.

#### Options set aside

| Option | Why |
|---|---|
| Every session in core, a sign-in included. It is what is built | Every sign-in is a core write that every verifier consumes. It stays until signatures are built |
| Sessions as a stream of their own, with a certificate on each write | The form set aside on 2026-12-02. With a post-quantum user key the certificate is 2.4 KB or more on every event. A revocation does not reach a verifier that is not sent the sessions, which the expiry bounds |
| A signing key written to core at the first write of a session, with the certificate made at the sign-in and held by the page | Raised by the user. A certificate that was made and not yet used needs a tombstone in core when its session is revoked. The user judged the two entities and their rules more complex than the sessions in core |
| One session in core in two parts, `details` and `signing`, hashed apart so a verifier holds the first as a hash | Raised by the user. It hides the token hash, the address and the user agent from a verifier and removes no write. It needs parts of a body hashed apart, which nothing else needs yet |
| Read and write as scopes of one session | Raised by the user. See [The write session](#the-write-session) |
| A signing key for each device, valid for about a month | Raised here and not taken up. About 1.2 million creates a year for 50,000 users. The key rests in the browser for weeks |
| No signature, with a quantum-secure channel to the primary | See [Algorithms](#algorithms) |

#### Other systems

Asked by the user on 2026-12-03. From memory, not researched.

| System | The tiers |
|---|---|
| GitHub sudo mode | A signed-in session confirms its credential again before a sensitive action, and the confirmation lasts a few hours |
| `sudo` | A shell acts unprivileged, and a password opens a privileged window of minutes |
| AWS | A sign-in or a long-lived key, and temporary credentials with their own expiry for a role that requires a second factor |
| Azure Privileged Identity Management | A user holds a role as eligible and activates it for a bounded time |
| OAuth step-up (RFC 9470) | A resource answers that a request needs a stronger or a fresher authentication |
| Bank payments under PSD2 | A sign-in reads the account for months, and each payment needs strong authentication bound to its amount and payee |
| A watch-only wallet | Reading needs no key. Signing needs the wallet unlocked |

- Most of them mark the same session as raised for a time. AWS and a wallet
  are the nearest to the agreed form: the raised level is a credential of
  its own, with its own expiry.
- None of them writes the raised level to a log that a third party checks.
  That part is particular to this design.

#### From what is built

- Nothing is changed now. A write session has no content until signatures
  are built.
- When they are, the session types of today stop being written to core, and
  the sessions that exist end at their expiry. Proposed here.

Open:

- The lifetime of a write session, and whether it is shorter than the
  sign-in. The user sessions of the measured cluster last 46 hours on
  average and the agent sessions 6.
- Where read sessions are stored, and whether the standby holds them. If it
  does not, a user signs in again after a failover.
- How a page is sent the read sessions of its user. They are leaves of the
  core tree today.
- Whether the create of a write session is an event of its own or the first
  mutation of the first write. In both the event is signed by the key it
  creates.
- A user with a password and no passkey types the password at the step-up.
  Whether the page may hold the user key from the sign-in to the first
  write in its place is open.
- What a sign-in still writes to core. Today it writes the session.
- A link session, for an enrolment or a recovery, was redeemed by a user who
  held no user key yet. Agreed on 2026-12-03: a session is no longer a link.
  An invite and a recovery are entities of their own, and following one
  creates or locks a user that an admin then approves (see
  [auth.md](../engineering/auth.md#invites) and
  [Invites, recoveries and approvals with keys](#invites-recoveries-and-approvals-with-keys)).
- One signature for an event, over the hash of the event, was raised here
  on 2026-12-03 as smaller than a signature for each mutation. It does not
  fit what the author signs as recorded in [What is signed](#what-is-signed):
  the primary assigns the ids, the block and the clock, so a client cannot
  sign the hash of the event the primary logs. It is not reconciled.
- When a signature may be dropped. The view given here on 2026-12-03, not
  confirmed: with the log and not by whether the entity is live. A
  signature is evidence of a transition. The current state cannot show that
  a write was authorised, since that depends on the grants and the keys of
  the time, so the signature of a live entity is of use only with the chain
  that leads to it. A new verifier takes a checkpoint from one that
  checked. The user raised dropping the signatures of state that is no
  longer live, such as a deployment version that no longer runs. See
  [Signatures apart from what they sign](event-log-storage.md#signatures-apart-from-what-they-sign).

### Patch requests and result signatures

For an entity that nodes verify, the signature covers the resulting document,
not the change. The request can still carry a patch.

- **A node verifies one document and one signature.** A signed patch would
  make the node replay every patch from a trusted base.
- **The client and the primary produce identical bytes.** Agreed on
  2026-11-30: the Go and JavaScript encoders are specified as one canonical
  encoding. Sending the signed document in full was the other form.
- **The signature includes the version.** A write of version n is accepted
  only when the entity is at version n - 1, which rejects a stale base and a
  repeat. The hash of the previous version, which gave a hash chain for each
  deployment, was the form of 2026-11-25.
- **What the server assigns stays outside the signed input.** A prune rule
  names it. `version` is stated by the author since 2026-11-30 and is signed.
  `spec_version` is removed.
- **The last signer vouches for the whole document**, including the fields
  that signer did not change. A user who stops a deployment signs another
  user's spec again. Signing sections separately avoids this: the spec and
  the run intent.

### Who verifies

| Verifier | Result |
|---|---|
| The primary only | A tamper-evident log and sessions that a stolen bearer token cannot write with |
| Nodes as well | A compromised primary cannot make a node run an unsigned deployment or decrypt for an unsigned one |

Since 2026-12-02 the base case for "nodes as well" is a verifier node that
holds the full state, and not a check by every node of the part it receives.
See [Node verification](#node-verification).

This choice decides whether the design is an audit feature or a change of
trust model. It also decides what the log must carry.

### Write log

The log keeps its mutations and gains signatures. It does not become a log of
transactions. A transaction log would make every verifier re-execute handler
code, and old entries would have to replay identically under new code.

- **Size.** A signature and a session reference add about 100 bytes per user
  write. User writes occur at human rate.
- **One block mixes authors.** When this was written the scheduler appended
  its own mutations to the user's update, and the update carried one
  `actor`. Since 2026-12-02 the scheduler's mutations are an event of their
  own in the same block, authored by the primary's node. Since 2026-12-03 a
  signature is for each write event, and the scheduler's events are the
  primary's.
- **The log can never be rewritten.** The v0.0.616 conversion rewrote every
  payload once. A rewrite invalidates every signature. The payload evolution
  rule in `api.md` becomes a hard guarantee. A change to how events are
  interpreted is a change of
  [protocol version](write-log-state-hash-and-protocol-version.md#protocol-version),
  not a rewrite.
- **Replay.** A signed create carries no entity id, so the primary could apply
  it twice. Each signature commits to a recent log head (a sequence and a
  hash), which requires a hash-chained log. The head is a recent ancestor, not
  the immediate parent, because system writes advance the head continuously.
- **System writes.** Writes authored by the primary (scheduler, reconciler,
  observed state) are signed by the primary or left unsigned. The rules
  restrict them: the primary never authors a grant, a key wrap, or a deployment
  version.

### Acceptance signature

The primary signs each commit. A node requires the author's signature and the
primary's signature.

| Signature | Statement | Prevents |
|---|---|---|
| The author, on the write event | A user decided this | A primary that forges a decision |
| The primary, on the commit | The commit was accepted at this sequence, with these ids and versions, after this log head, and it passed validation | An author that presents a rejected payload or one that was never submitted |

- **The signature covers the server-assigned facts.** The entity id, the
  sequence, the version, and the previous head hash are under the primary's
  signature. This closes the gap in [Secret versions](#secret-versions) where
  the primary presents one secret's first version as another's.
- **It is the only statement about global constraints.** A node cannot check
  name uniqueness, the node access policies, or the author's access at the
  time of acceptance. The node still checks the author's key against its own
  authority chain.
- **It covers a commit with several authors.** The scheduler's trigger
  mutations are in the same commit and are attributed to the primary.
- **It makes a fork provable.** Two signed heads at one sequence are evidence
  that the primary showed different histories. The head exchange between nodes
  in [Freshness](#freshness) depends on this.

A node hears only from the primary, over mutual TLS, so the channel already
implies acceptance. The stored signature matters when state reaches a node
another way: a head exchange, a restore, or a second primary.

The cost is one signature and 64 bytes per commit. The signature gives no
protection against a compromised primary on its own, because that primary
signs whatever it accepts.

With more than one primary the signature is that of the leader of an epoch,
and a control stream in the log, signed by an elector or the cluster admin,
names the leader of each epoch. Two signed heads at one sequence are then
evidence of a fork only within one epoch: a change of leader voids the blocks
of the old leader after its fork point. See
[Acceptance rule](primary-replication-and-acceptance-rule.md#acceptance-rule).

## Node verification

A compromised primary could tell a node to run a malicious deployment version.
This section records how a node comes to trust what it is told.

Two ways were discussed.

| Way | Who verifies | Standing |
|---|---|---|
| With the full state | A verifier node receives every write, checks each one, and builds the state itself. A worker behind a verifier receives a partial view and trusts the verifier | The base case, stated by the user on 2026-12-02. Not built |
| With a partial projection | Each node checks the part it receives: a hash path to a root the leader signed, or the signature of the author of each entity | A possible direction. The view on 2026-12-02 is that its complexity is not worth what it gives. See [Partial projection tree verification](#partial-projection-tree-verification) |

- Until a verifier is built, a node trusts the primary it is connected to, as
  it does today.
- The signature of an author is needed in both ways.
  [What is signed](#what-is-signed), [Hash pinning](#hash-pinning) and
  [Secret versions](#secret-versions) do not depend on the choice.
- The user asked on 2026-12-02 that this area stay clean and simple.

### A tree, hashes and signatures

Stated by the user on 2026-12-02. A state tree, the hashes over it and a
signature over its root are three layers. Each is useful without the next.

| Layer | What it gives | What it costs |
|---|---|---|
| A state tree with no hashes | A structure that records which change matters to which consumer. A consumer receives its pruned projection, and learns nothing of the rest of the tree or of the changes to it. The tree is the state a pruned log starts from, a formal structure of the data and its changes, and a form of index. It has value with a server that is trusted in full | The fold that maintains it |
| Hashes over the tree | A holder of a part can check the integrity of its part | The holder is sent the hashes beside its paths. It learns the shape of the tree near its paths and that a part it cannot read changed. A leaf with few possible values can be confirmed by a guess |
| A signature over the root | A holder can check who states the root | A signature for each block |

- Hashes can exist with no signature.
- Two signatures are distinct. The signature of the leader over a root needs
  the hashes. The signature of an author over an entity needs no tree.
- Hashes and the signature can exist for a holder of the full tree alone. Such
  a holder computes the hashes itself, keeps them as a cache, and is sent
  none. A holder of a part receives the changes to its part and nothing else.
  This is the base case.
- Hashes have uses that concern no attacker: a comparison between a leader
  and a standby, a resynchronisation that compares subtrees, and the
  detection of a write that changed nothing. Each works with hashes that stay
  inside a holder of the full state.

Which goal needs which commitment is in
[When a state hash is needed](write-log-state-hash-and-protocol-version.md#when-a-state-hash-is-needed).

### Verifier nodes

Stated by the user on 2026-12-02 as the base case. Nothing is built. Verifier
and distributor nodes are not planned for the medium term. The design keeps
the route to them open.

A verifier is a node that receives every write of its cluster and builds the
state itself. Verification is performed by holding the full information.

| Statement | Standing |
|---|---|
| A verifier consumes the raw writes and builds the state tree itself | Stated by the user, and agreed on 2026-12-02 after [What a verifier consumes](#what-a-verifier-consumes) |
| A verifier consumes the core stream alone | Agreed 2026-12-02 |
| A distributor node holds the full tree and is a verifier. Workers that receive updates through distributors alone are verified for by them | Stated by the user |
| In the base case a distributor is a machine of the tenant | Stated by the user |
| A node runs as a verifier by a setting. A node that runs as a verifier receives everything. A node that does not receives its partial view | Stated by the user, as a possible option |
| In a small cluster every node can run as a verifier | Stated by the user |
| In a managed service the setting can be off by default for a small cluster on a free or introductory plan. The option stays, so that the claim can be justified | Stated by the user |
| A node that is not a verifier checks nothing in its partial view | Confirmed by the user 2026-12-02 |

What a verifier checks, proposed here:

- The signature of the leader on each block, and the control entry that names
  that leader (see
  [Proof](primary-replication-and-acceptance-rule.md#proof)).
- The signature of the author of each write, against the users and keys it
  built from the log. It pins the genesis block at enrolment (see
  [Authority chain](#authority-chain)).
- That each write passes the rules: the laws of the data model, the grant
  behind the write, and every policy with its denies. It holds the full rule
  set, so a deny that is withheld is a withheld tail of the log.
- The root of the tree it built, against the root the leader signed.

A verifier is sent no hashes. It sends its workers their changes with no
hashes.

A verifier is a standby that never takes over, with two additions: it checks
signatures, and it distributes. It runs the same apply step (see
[State store](event-log-storage.md#state-store)).

#### What a verifier consumes

Agreed on 2026-12-02.

The full node projection is not enough to verify from, because it does not
preserve the information. The core state tree is not enough either. A tree
shows what the state is and not how it came about.

| Missing from a state tree | Why it matters |
|---|---|
| Deletes | A removed leaf is gone. Nothing shows who signed the delete, so a primary can drop a deny policy or a user and the tree looks valid |
| Order | Whether the signer held the right when the write was accepted. The times in a leaf are claimed and not witnessed, so a removed user who colludes with the primary can backdate |
| Writes that were replaced | Two writes to one entity between two frames show as one |
| Transition rules | A law on an update or a delete needs the state before and after |

- A verifier that followed the tree delta by delta with no gap would see
  most of it. Closing what is left (signed tombstones, the order) would
  rebuild the log inside the tree. The write event is what the author signed.
- The state tree is what a verifier builds. The state root the leader signs
  is what it compares its own with, to confirm that its fold agrees.

A verifier consumes the core stream alone. The rules of
[Streams and writes](event-log-storage.md#streams-and-writes) make this
possible: core's fold and laws read only core, each stream has its own hash
chain, and the seal has a head for each stream. A verifier checks the
signature of the leader with the heads of the other streams given as hashes.
It is not sent a block that writes no core, and while core is quiet the
leader sends it a seal with no events at an interval (see
[Streams](event-log-storage.md#streams)). What it is sent is
`CoreStreamFrame` in `datamodel/wire/core_stream.dm`.

| A verifier on core alone | Finding |
|---|---|
| The statuses | Not consumed. In a cluster of 100,000 nodes this is most of the writes |
| A write of the scheduler | Checked against the rules of core, such as a placement against the node access policies. Whether it followed from the statuses is not checked. The choice among eligible nodes is the word of the primary already |
| A status shown to a user | Not checked. It affects what is displayed and not what a node runs |
| The session behind a signature | The write carries the certificate of its session key (see [The author of a write](#the-author-of-a-write)) |
| The node projection | Built from core state (see [The projection tree as a local concern](node-projection-tree.md#the-projection-tree-as-a-local-concern)) |

#### A verifier that holds some bodies as hashes

Raised by the user on 2026-12-02: a verifying worker is sent the hash of an
entity in place of the entity, for a write that does not concern it. Agreed
the same day: the format of the log keeps this open, and the verifier itself
is a future option that is not designed.

What is agreed now is the format. A mutation is a header and a body, and the
chain of a stream hashes them apart (see
[Headers and bodies](event-log-storage.md#headers-and-bodies)). A node that
is sent a header and the hash of a body checks the chain as a node that holds
every body does. Since later on 2026-12-02 the author's signature is a part
of its own beside the body. A node that is sent the hash of a body is sent
the hash of its signature, and the hash of a body is no longer salted by a
signature.

The condition that keeps the withheld write from returning: the node decides
which bodies it must hold, and the primary does not.

- The node applies a rule to the header of each write. A write whose body
  the rule requires and that arrives as a hash is refused.
- The rule reads the header alone, so it cannot depend on content the node
  does not see.
- Confirmed by the user: every policy and every grant reaches the node
  whole. Whether a policy concerns a node is inside its selector, such as
  all nodes excluding some or all spaces excluding some, and the node reads
  the value to know.
- Proposed here: the records those depend on come whole as well, which are
  users, keys, root keys and nodes.
- What can arrive as a hash is the content of other spaces: deployments,
  instances, plain values, secrets and assets.

What such a node gives up, against a verifier that holds every body:

| Point | Finding |
|---|---|
| What it checks | Its own spaces and the rules of the cluster. Of another write it knows that it exists, its type, its entity and its time |
| A law that reads a hidden entity | Not checked. A deployment of another space that claims a hostname of a space of the node is one case |
| What it learns | Every user, grant and policy of the cluster, and the type and time of every write. Not the content of other spaces |
| Volume | A record for every core write. At 100,000 nodes this is the broadcast that the projection tree avoids, so distributors verify there and workers do not |

- The use is a cluster of small or medium size where every node verifies and
  a node is not to read the configuration of another space. It answers the
  second reservation under [The claim](#the-claim).
- This is a form of the partial direction with a different base:
  completeness comes from the hash chain of the log and not from a proof in
  a tree.

Not designed:

- The form in which a hash is sent in place of a body.
- The rule of a node: which types come whole, and how a node knows its
  spaces.
- Whether the header holds the space of the entity (see
  [Headers and bodies](event-log-storage.md#headers-and-bodies)).

#### Streams of a worker

Stated by the user on 2026-12-02 as the base case with distributors.

- A worker reads its projection from a distributor.
- A worker writes to the primary on a connection of its own: its statuses,
  its applied reports and its ACME reports. Its fetches of secrets use the
  primary as well.
- At the start of the write connection the primary sends the status
  watermark: for each instance it holds for that node, the newest status it
  has. The node replays its status history after that point.

The watermark is in a snapshot frame of the projection today, and a worker
uses it once, to replay its status history. It is a resume position of the
write stream.

- Only the leader writes, so a distributor could only relay a status.
- A status that passed through a distributor would be seen by it. The
  direct connection keeps a distributor on core alone.
- A new leader that lost the last blocks sends the watermark of what it
  holds, and the node replays the difference.
- A scope change sends a snapshot today, and the worker then replays its
  status history for no reason. With the watermark on the write connection
  this goes.
- Once a status carries a version in its authorship, an entry of the
  watermark can be that version in place of a time.
- Until distributors exist both streams go to the primary. The watermark can
  move to the write side before then.

Proposed in the discussion and not contradicted: a node acts on state from
its read stream alone. The write connection carries the watermark,
acknowledgements and the answers to fetches, and nothing on it tells a node
what to run. The claim depends on this rule while a node still connects to
the primary.

#### The claim

The aim for a managed service is a claim of the form "we cannot execute on
your machine". The service operator holds the primary, so the case to exclude
is a compromised primary.

| Attacker | A worker behind a verifier |
|---|---|
| Holds the primary and its signing key | Runs nothing that no user signed, and nothing that the rules refuse. The primary can withhold the tail of the log, and every worker behind the verifier is then stale together |
| Holds the primary and the key of one user | The verifier checks the grant behind each write, so the key does what its grants allow and no more |
| Holds a verifier | The verifier is to its workers what the primary is today |

- A cluster with no verifier trusts its primary. The claim does not hold
  there.
- A verifier sees every configuration of its cluster. It opens no secret it
  is not eligible for.
- The claim rests on the agent binary as well. Proposed here: it holds only if
  an upgrade of the agent is a deployment version that a user signed and that
  pins the release by hash.
- The limits in [Limits](#limits) stand. The primary serves the frontend.

Four reservations were noted in the discussion.

- The claim holds only where a verifier runs. With the setting off by default
  on a small plan, the claim is that a cluster can be configured so, and not
  a statement about every cluster.
- Every node as a verifier gives up the isolation of visibility between the
  nodes of a small cluster. A verifier that holds some bodies as hashes would
  keep most of it (see
  [A verifier that holds some bodies as hashes](#a-verifier-that-holds-some-bodies-as-hashes)).
- A distributor holds the whole tree, about 10 GB at the top of the scale
  (see [Memory at 100,000 nodes](node-projection-tree.md#memory-at-100000-nodes)).
  The earlier distributor held the union of the scopes of its workers.
- Until a verifier exists the signature of an author is an audit feature. The
  formats built before then have to carry what a verifier needs.

#### What a verifier checks of a write

Stated by the user on 2026-12-07, in a discussion of the writes that do not
run through `Engine.Submit`
([Replay and verification](one-write-endpoint.md#replay-and-verification)
holds how the built code stands against it). Nothing is built. The details
are left to the work on the verifier.

| Statement | Standing |
|---|---|
| Replay and verification is a mode and a pathway of its own, apart from live writing. The live engine refuses a write. A verifier expects every write to be valid, applies it, and then checks for a violation, which is a critical error it stops at | Stated by the user |
| Which code the live path and a verifier share is an implementation detail. The best form for a replay need not be the best form for checking a write as it is made | Stated by the user |
| A verifier works at the granularity of a write | Stated by the user, in place of a check at the end of each block, which the user stated earlier the same day. The reason is access: a write whose author gained the access in an earlier write of the same block, and a write that follows the removal of its author's access |
| A verifier checks that the state a write leaves breaks no law of the state. It may mark what a write touched and check the laws for that alone | Stated by the user. The marking is an optimisation |
| In the end state a verifier checks the state root of each block, which is the result of the hash scheme over the minimum materialised state. The root also covers the prune rules and the materialised data such as the counts | Stated by the user. No hash scheme is chosen ([entity-state-trees.md](entity-state-trees.md)) |
| A verifier does not check that the logic of the scheduler was applied exactly. It checks that what was scheduled is a valid decision: the write is by an identity that may schedule, and the placement is valid by the scheduling section of the deployment and by the node access policies | Stated by the user as the base case |
| A write the primary makes as a reaction to another write is a standard write, authored by the identity of the primary. It may be given an operation group of its own | Stated by the user |
| A verifier leaves out the parts of the live path that complete a write: sealing a secret, the other changes the server makes to a stated write, and assigning ids. It need not stage a write | Stated by the user, as examples |

Not decided. The user named each as later work:

- **The permission to schedule.** The permission to create or update a
  scheduled instance is to be stated as implicit rules.
- **Which node is the primary** is to be part of the state.
- **Node roles.** The scheduler would be a role. The node of the primary
  holds it by default, and another node or a service account could be given
  it. A role may be a template.
- **The state that access is read from.** Access could be read from the
  state of the block before, for every write of a block. A write that
  follows the removal of its author's access in the same block would then be
  accepted. The user does not rule this out. The assistant notes the other
  side: a write whose author gained the access in the same block would be
  refused.
- **The form of a pathway.** A pathway as three steps (complete the stated
  write, check it, apply it), so that a verifier could enter at the check,
  was discussed and is not adopted.

#### Open

- What does a verifier do when a check fails: stop distributing, or
  distribute nothing past the failed block and raise an alarm?
- Does a worker read from verifiers alone? A worker that falls back to
  reading from the primary gives the primary the same position as before. Its
  writes go to the primary (see [Streams of a worker](#streams-of-a-worker)).
- Do two verifiers compare the heads they hold, so that a primary that shows
  them different logs is found?
- Does a verifier start from the genesis block or from a snapshot (see
  [Who vouches](write-log-state-hash-and-protocol-version.md#who-vouches))?
- Is the setting a field of the node, and who may change it?

### Hash pinning

For one signature to cover a deployment, the signed version pins everything it
references by content hash.

- **Assets** carry `sha256` already.
- **Secrets and plain values** need a hash beside `{id, version}`.
- **Images and builds** need a digest. A mutable reference, such as an image
  tag or a branch, is a hole if the primary resolves it. Who resolves these
  today was not checked.

### Secret versions

Anyone can encrypt to a space public key. A compromised primary could forge a
secret version, for example a `DATABASE_URL` that points at its own server.
Each secret version therefore carries its writer's signature over the secret
id, the version, and the ciphertext hash. The client signs "latest + 1" and
`expected_seq` rejects a stale signature. The token is named
`expected_block_seq` since 2026-12-02, and a secret write takes none today.

The writer's signature and the hash in the deployment version are both needed.

| Mechanism alone | Gap |
|---|---|
| Writer's signature | The secret id is server-assigned, so the first version cannot include it unless the client picks or reserves the id. The primary can present one secret's first version as another's |
| Writer's signature | Two writers racing, or a writer who edits after a failed save, both sign the same version number. The primary can serve either |
| Writer's signature | The node must evaluate the writer's grants as of signing time, including the secret's space-move history |
| Hash in the deployment version | The primary can forge a version and list it. The deployer's client pins the forged hash |

With both, the deployer's signature pins the exact bytes, and the deployer's
client checks the writer's authority when it pins. The node checks the hash and
that the signing key belongs to a known user.

### What stays trusted

Placement among eligible nodes, ACME state, and issued workload TLS remain the
primary's word. Without the checks in [Network map](#network-map), the routes,
peers, policy rules, and names in the net map are the primary's word too, and
the primary can misroute traffic between signed deployments on signed nodes.
In both cases it cannot introduce a workload or a node of its own.

This paragraph describes a node that checks the part it receives. A
[verifier](#verifier-nodes) checks the placement the primary wrote against
the rules, and derives routes, peers, rules and names from the log itself.
What stays the word of the primary for a verifier is the choice among
eligible nodes and how far the log has got.

With a leader and a standby, the elector that names the leader is trusted for
rollback. Its key can void the last writes by naming a node that is behind. It
cannot author content. See
[Elector](primary-replication-and-acceptance-rule.md#elector).

### Enrolment

A compromised primary cannot enrol a node of its own, because the key wrap
needs a user. The remaining attack is substitution: during a real enrolment the
primary shows the operator its own key.

The enrolment identifier is the SHA-256 of the node's public key. If the
browser checks that the key it wraps to hashes to the identifier, the
operator's comparison of the identifier becomes the security check. The enrol
guide currently tells the operator to check the address.

## Partial projection tree verification

A holder of a part of a tree verifies that part without the rest. A worker
checks its pruned projection against a root the leader signed, or checks each
entity it is given against the signature of its author.

Standing, stated by the user on 2026-12-02: this is a possible direction that
can still be explored. Since 2026-12-03 the author signs a write event and a
leaf holds no signature, so the check of each entity below would need a form
of signature that is no longer kept. The current view is that its complexity and its
difficulties are not worth what it gives. The base case is
[Verifier nodes](#verifier-nodes).

The sections from [Content classes](#content-classes) to
[Deny rules and omission](#deny-rules-and-omission) were written between
2026-11-23 and 2026-11-26 as the design for node verification, before the
base case changed. They are kept here as the record of this direction.

What is built toward it: the hashes of the node projection tree and the
frames that carry them
([networking.md](../engineering/networking.md#runtime-wiring)). The signature over
the root is not built.

### Reasons for the current view

- **The signature of the leader on a root does not serve the claim.** A
  compromised primary builds and signs a false tree. See
  [What a signed root gives](#what-a-signed-root-gives).
- **Hashes sent to a holder of a part have a cost.** See
  [What a holder of a part learns](#what-a-holder-of-a-part-learns).
- **A check of each entity closes a part of the surface, and each gap that is
  left needs a mechanism of its own.** See
  [What entity signatures leave open](#what-entity-signatures-leave-open).
- **A verifier closes the same gaps with one mechanism,** because it holds
  the full state.

### What a signed root gives

| Attacker | Does a signed root that is sent to a node help |
|---|---|
| Holds the primary and its key | No. It signs a false structure |
| Answers as the primary without its key | The node's mutual TLS connection to the primary stops this already |
| Holds an intermediary that forwards frames, such as a distributor that does not verify | Yes. This is the one case it covers |

A root that a second party signs after it replayed the log is a different
thing. That party is a verifier.

### What a holder of a part learns

A holder that is sent the hashes beside its paths learns:

- that a part it cannot read changed, and about when;
- the shape of the tree near its paths;
- the content of a small leaf beside its own, by a guess that it confirms
  against the hash.

A random value in each leaf closes the guess. Nothing closes the other two.
The same points are recorded for a user in
[What a user learns outside its scope](entity-state-trees.md#what-a-user-learns-outside-its-scope),
where they were accepted on 2026-12-01. The user raised them again on
2026-12-02 as a cost of this direction.

Every frame also carries the whole spine of the node (see the limits of the
tree in [networking.md](../engineering/networking.md#runtime-wiring)).

### What entity signatures leave open

A node that checks the signature of the author of each entity, and nothing
else, leaves five gaps to a compromised primary. Discussed on 2026-12-02.

| Gap | Answer | Standing |
|---|---|---|
| It serves an old signed version | The version is an input to what is signed, and a node refuses to go backwards | Stated by the user. Planned. See [Freshness](#freshness) |
| It withholds a delete, a revocation or a deny | None for a holder of a part | Accepted by the user for this direction |
| It combines entities that never existed together | None for a holder of a part | Accepted by the user for this direction |
| It places an approved deployment on a node that may not run it | [Node access policies in the projection](#node-access-policies-in-the-projection), or [A proof of the space key](#a-proof-of-the-space-key) | Neither is adopted |
| It forges derived state: routes, names, peers, rules | [Signed sources in the network leaves](#signed-sources-in-the-network-leaves) | Not adopted |

A further gap was found in the discussion. A node knows that a user of the
cluster signed a deployment. It does not know that the user had the right to
write in that space. A compromised primary with the key of one user can place
a deployment of that user in any space. The deployment gets execution on a
node and the network position of the space. It gets no secret of the space,
because the key of that user cannot open one. A node closes the gap only if
it holds the grants (see [Authority chain](#authority-chain)).

### Content classes

| Content | Location | Decided by | Node check |
|---|---|---|---|
| What to run | The deployment version in each `assigned` leaf of the node's projection | A user | The user's signature on that version |
| Who may decide | Not in the projection | Users, chained from a genesis key | The authority chain, held in full |
| Where and how it is wired | Placement, the network branches (`peers`, `routes`, `dns`, `rules`), `acme` | The primary | Not verifiable as a whole; each field is checked or bounded (see [Network map](#network-map)) |

A user signs a deployment version once, when they make it. The primary can
place that version in any projection but cannot make a new one.

### Authority chain

The authority chain is a hash-chained sequence of signed records: user keys,
grants, node membership, space eligibility, and space key wraps.

- It starts at a genesis key that every node pins at enrolment.
- It changes at human rate, so every node holds and verifies it in full.
- It is the only log a node must consume. Everything else reaches the node
  through the projection and is checked by signature or hash.
- A new node does not need the chain from genesis if it starts from a
  snapshot whose state hash is vouched for, for example by the approving user
  (see [State hash](write-log-state-hash-and-protocol-version.md#state-hash)).

The detail below is from 2026-12-02.

How a node maintains the chain:

1. **It pins the genesis block at enrolment.** The enrol command that the
   operator runs on the node carries the hash of the genesis block, which
   creates the first [root key](#root-key). The hash comes from the client of
   the admin and not from the primary.
2. **It follows the records in full.** Each record names the hash of the
   record before it and is signed by its author.
3. **It checks each record in order.** The key of the signer is in the set
   the node holds so far, and the signer had the right to make the record
   under that set. A root key may add a user. A user may add another when a
   grant it holds allows it.
4. **It keeps the result on disk:** the current set and the hash of the head.
5. **It refuses a record that does not extend its head.** A record cannot be
   left out of the middle, because the hash in the next record would not
   match.

- Without the chain a compromised primary can make up a user and its key.
- The check of a deployment is then: the key of the signer is in the set, is
  not revoked, and a grant allows the write. With the grants in the chain a
  node closes the gap of a write by a user with no right in the space.
- The node access policies can be records of the same chain. A node then
  holds every deny.
- The set changes at human rate. A few thousand users and grants are under a
  megabyte, so a new node can replay the chain from genesis.
- The primary can withhold the tail of the chain. A revocation then arrives
  late.
- Suggested in the discussion: a signed deployment names the position of the
  chain its author saw, and a node refuses a deployment that names a position
  it has not reached. The primary then shows a node nothing new without the
  revocations before it.
- The cost: every node sees every user and grant of the cluster.

A verifier holds these records as a part of the full state and needs no
separate chain. A node that is not a verifier checks nothing in the base
case, so it holds no chain (see [Verifier nodes](#verifier-nodes)).

Open:

- Where the chain is held: a stream of its own, or a part of the core stream
  that every node takes whole. A grant refers to spaces, so a separate stream
  is not free.
- When the right of a signer is evaluated. See
  [Open questions](#open-questions).

### Freshness

A signature proves that a user made a decision. It does not prove that the
decision is the user's latest. A compromised primary can still:

- **Freeze.** Withhold updates, including a revocation.
- **Roll back.** Replay an older signed version, such as one with a known
  vulnerability, or restart a deployment the user stopped.

Neither gives the attacker code execution or plaintext.

| Defence | Covers | Does not cover |
|---|---|---|
| The node durably records the highest version it accepted per deployment and refuses lower | Rollback on a node that ran a newer version | A freshly placed node, which has no record |
| A per-space chain of current deployment heads, one hash per user action, held by the nodes eligible for that space | Rollback on a fresh node | Freeze |
| Nodes exchange chain heads with each other | Freeze, unless the primary partitions every node consistently | |

Map acceptance has a version check today, but it is session-scoped: the first
map after a connect is accepted unconditionally (`networking.md`).

Stated by the user on 2026-12-02: the version is planned as an input to what
is signed, and a node refuses to go backwards. The freeze and the combination
of entities that never existed together are accepted for a holder of a part.
A verifier is held to an older state as a whole and cannot be shown a
combination.

### Network map

The network state of a node is not a subset of signed entities. The primary
derives it from placements, the node registry, the network policies, and the
deployment names. A signature on an entity does not cover it. This section was
written when the network state was the assembled `ClusterNetMap`. Since
2026-12-01 a node reads it from the branches of its projection tree, and the
assembled map is removed. The analysis by branch is in
[Signed sources in the network leaves](#signed-sources-in-the-network-leaves).

#### Options for derived state

| Option | Description | Limit |
|---|---|---|
| Sign facts at their source | Each fact is signed by the party with authority over it. The node checks the facts and derives the result | A node cannot detect an omitted fact |
| Bound instead of verify | Local rules limit what any map can make the node do | The primary still chooses within the bounds |
| An independent witness | A process on the customer's side replays the log, renders each map, and co-signs its hash. Nodes require the witness signature | A second party that must be online. It is the only option that verifies the transformation. Since 2026-12-02 the base case is this party in the form of a [verifier node](#verifier-nodes), which distributes what it built and co-signs nothing |
| A proof of the render | A zero-knowledge proof that the map is the render of committed state | The cost is too high for this use |

#### Checks per field

The first two options cover most of the map.

| Field | Authority | Node check |
|---|---|---|
| `nodes` (WireGuard key, underlay address, listen port) | The node itself, and the user who approved it | The node signs its own entry. Membership comes from the authority chain |
| `routes` (prefix to hosting node) | The primary's scheduler | The hosting node is eligible for the space of the prefix by a signed grant |
| `policy_rules` | Users | Each allow rule is backed by a signed network policy |
| `dns_services` | Users, for the name and the space | A signed binding of the name to the deployment. The address is a function of the cluster prefix and the ids |
| Ingress hostnames | Users | The hostname is in a signed deployment spec, and a signed space domain policy allows it for that space |
| `ula_prefix` | Genesis | Pinned at enrolment |

With these checks a compromised primary cannot add a peer, add a cross-space
allow rule, or bind a name to another deployment. It still chooses the hosting
node among the eligible nodes. An eligible node that does not host a prefix
drops the traffic. The remaining attacks are omission and staleness. They
affect availability, with one exception described in
[Deny rules and omission](#deny-rules-and-omission).

How a worker is given a proof of these facts is in
[node-projection-tree.md](node-projection-tree.md): a tree in which each scope
is a path, a signed root, and a pruned copy for each node. A node receives
every rule under the spaces in its scope and checks the list of those paths
against a hash in its own branch, so a rule withheld from a path it takes is
detected.

The checks have two requirements that are not met today.

- The node access policies and the space domain policies become signed
  records. They are primary-trusted records today.
- A node receives the signed name, space, and id of every deployment in its
  DNS scope, not only of the deployments placed on it.

### Deny rules and omission

A rule that is withheld from a verifier has a different effect for an allow
and for a deny.

- A withheld allow rule removes access. The result is a loss of availability.
- A withheld deny rule grants access that a user refused. The result is an
  escalation.

The effect of a withheld deny depends on whether the verifier holds the whole
rule set.

| Policy | Deny rule | The verifier holds the full set | A withheld deny is |
|---|---|---|---|
| User access rules | Implemented; denies are checked first | Yes. Grants are authority chain records | A freeze |
| Node access policies | Implemented | Yes, once they are records in the chain | A freeze |
| Space domain policies | Implemented | Yes, if they are added to the chain | A freeze |
| Network policies | Not implemented; the action enum defines `ALLOW` only | No. A node receives the rules in its reachability scope | The removal of a deny that was in force |

- **In the authority chain a deny costs nothing beyond a revocation.** The
  chain must be complete and current for revocations already. A node holds its
  history, so the primary can only hold the node at an older state
  ([Freshness](#freshness)).
- **In a scoped network map the node has no history of the rule set.** The
  first map after a connect is accepted without a version check. The primary
  can therefore drop a deny that has been in force, not only delay a new one.

The position agreed on 2026-11-26:

- Deny rules stay in the three policy types that have them.
- A deny action for network policies is acceptable to add.
- The omission case is a documented limit that applies under a compromised
  primary. A cluster administrator who needs to exclude it uses allow rules
  only. A deny is signed, so the primary cannot invent one, and a cluster with
  no deny rules has nothing to omit.

Restated by the user on 2026-12-02: a withheld deny is a trade-off that an
admin can understand when using denies. A [verifier](#verifier-nodes) holds
every rule set in full, so for the workers behind it a withheld deny is a
freeze in all four rows of the table.

Two measures were discussed and are not adopted.

- **Network deny rules sent to every node, unscoped.** Deny rules are few and
  change at human rate. Every node then holds the full set, and a withheld
  deny becomes a freeze.
- **The same result without a deny action.** An exception to a space-wide
  allow is written as allow rules for single deployments. Separation inside a
  space is a switch in the destination deployment's signed spec that turns off
  the same-space default.

### Ideas from 2026-12-02

Each was raised in the discussion of 2026-12-02. None is adopted.

#### Node access policies in the projection

A node would check that it may run the space of a deployment it is assigned.

- The tree gains one branch, `node_access_policies`, with a leaf for each
  policy and the signature of its author. The scope of a node takes the
  policies whose node selector matches it. A policy that matches every node
  is one shared leaf.
- Before it runs an assignment, a node checks that it holds an enabled allow
  policy for `RunDeployments` whose space selector covers the space of the
  deployment, and no deny policy that covers it.
- The instance stays a decision of the primary. Which allowed node runs a
  deployment is scheduling.

The view in the discussion was not to add it.

- An attacker with the key of one user signs the deployment into a space the
  target node allows, so the check is passed.
- With no user key the primary can only move an approved deployment to a node
  that is not approved for its space. In a cluster of 3 to 20 nodes with a few
  spaces the default policy allows every space on every node.
- A verifier holds every policy, its denies and the grants, and makes the
  same check in full.

#### Signed sources in the network leaves

The sources of the branches of the projection tree are of three kinds.

| Branch | Source | A check by a node |
|---|---|---|
| `rules` | A network policy that a user signed | The leaf carries the signed policy and the node derives the rule. Policies are allow-only, so one that is withheld opens nothing |
| `peers` | The key registration of the peer node | The leaf carries the record that node signed, and it chains to its enrolment |
| `cluster` | The genesis block | Pinned at enrolment |
| `routes`, with placements and serving | The scheduling of the primary | None. No party but the primary authored it |
| `dns` | A name in a deployment the node may not hold | Not simple |
| `acme` | The primary and the initiator | Not simple. The entity file lists it as open |
| `live` | Derived | None |

- The simple set is `rules` and `peers`. Two leaves change what they hold,
  and the tree keeps its shape.
- With those two checked, a forged route or name misdirects traffic between
  real nodes of the tenant, where the receiving node applies its own rules.
  The result is a loss of availability.
- The view in the discussion: with a verifier in every cluster both leaves
  stay as they are.

The table of [Checks per field](#checks-per-field) is the earlier form of the
same analysis, by the fields of the assembled map.

#### The live leaf and volume removal

The `live` leaf decides which volumes a node removes. A primary that leaves a
deployment out of it makes the node delete that volume. This is a destruction
of data and not an execution, so it is outside the claim. It is the one place
where withholding does more than leave a node stale. A candidate: a node
removes a volume only on the signed delete of its deployment. Raised in the
discussion and not answered.

#### A proof of the space key

Raised by the user: the signed payload of a deployment includes a proof that
its signer holds the key of the space, and a worker that holds the same key
checks by that path that it may run the deployment. The shared keys connect
who may deploy what. The user said the idea needs more work.

A sketch from the discussion, not examined further:

- A space has a signing key beside its encryption key. Both travel in the
  wrap a member receives. A user with access receives the private half. An
  eligible node receives the public half.
- A deployment version carries two signatures over the same bytes: that of
  its author and that of the space.
- A node checks the space signature against the key in its own wrap. A pass
  shows that the author is a member of the space, and that the node is
  eligible for it. A node with no wrap for the space cannot check and
  refuses.

| Point | Finding |
|---|---|
| What it proves | Membership of the space, and not the grant. Any holder of the space key can deploy in that space when the primary is compromised |
| Removal | By rotation of the key. A node that has not seen the new epoch accepts the old key |
| The hard part | A node must know that its wrap is genuine. Anyone can encrypt to the public key of a node, so a compromised primary can hand a node a made-up key and call it the key of a space. The node must check who signed the wrap and that this signer may make a node eligible. That is the node access decision in another form |
| The projection | One branch for each node: the wraps addressed to it, each with its signer |
| Scale | Every node eligible for every space at 100,000 nodes is a wrap for each node and space. A key for a group of nodes, to which a space key is wrapped once, removes that. The graph of keys then has the shape of the graph of policies |

With the grants on a node (see [Authority chain](#authority-chain)) the proof
is not needed for the check of the author.

#### Reports of what a node applied

Each node signs a report of the entity versions it applied. A holder of the
full state compares the reports with the log, and a missing report is an
alarm. An old version, a withheld removal and a wrong placement are then
found after the fact and not prevented. Suggested in the discussion and not
taken up. A verifier in front of the workers makes it unnecessary.

### Other systems

A survey on 2026-12-02 read how other systems commit to state. The report is
`reports/Blockchain state tree internals.md` at the root of the repository,
outside `docs/`.

- Systems whose verifiers all hold the full state keep no tree: Hyperliquid,
  Solana, Sui and Stellar use a flat hash or a set hash. Systems that serve a
  holder of a part keep one: Aptos, NEAR, the XRP Ledger, TON, the Cosmos
  chains, Ethereum, the Internet Computer and the key transparency systems.
- The Internet Computer and TON are the nearest to this direction. Both send
  a pruned tree as the wire form.
- No surveyed system computes a delta for each client from a scope of that
  client over one shared tree.
- No tree stops a server that shows different roots to different clients, or
  one that withholds. Each deployed system adds a second party that signs, or
  a second channel.

## Prior art

### Tailscale tailnet lock

- Tailscale's coordination server distributes peers' public keys, so it could
  insert a node into a network.
- Each node has a separate lock key. Trusted nodes sign every new node's key.
  Peers verify the signature themselves and ignore unsigned nodes.
- The trusted key set is a chain of signed update messages, each referencing
  its parent's hash. The server stores and relays the chain but cannot forge a
  link.
- A trusted node can pre-sign an auth key, so unattended joins still work.
- `tailscale lock init` prints ten disablement secrets. Any one turns the lock
  off. Tailscale support holds one only on opt-in.
- It covers node membership only and encrypts nothing. Signing happens in the
  client binary, not the web console.
- Not confirmed from the documentation: access policy still comes from the
  server.

This is the node-membership part of layer 2. The split between an unverified
netmap and a fully synced key authority chain is the split used in
[Node verification](#node-verification).

### Keybase teams

- A per-user key is a key pair shared across a user's devices, with the public
  half in the user's signed chain. It rotates when a device is revoked, and
  each old seed is encrypted under the next generation.
- A per-team key is a seed with generations. Adding a member encrypts the seed
  to their per-user key. Removing a member rotates it for the remaining
  members.
- Membership and role changes are signed links in a team chain that clients
  verify, so the server cannot add a member.
- Rotation needs an online administrator, so the server signals administrators
  to rotate. The server could withhold the signal, so clients run a box
  auditor.
- An invite is a random token chosen by the administrator, with a derived value
  recorded in the team chain.
- Not confirmed: old data is never re-encrypted, and the global Merkle root was
  anchored to a public blockchain to detect diverging histories.

This is layer 3 without the primary half. The Keybase server only gates access
to ciphertext.

### Buildkite signed pipelines

The customer's signing agents hold a private key and sign pipeline steps. The
agents that run jobs hold the public key and verify each step before running
it. The keys are held by the customer's agents, not issued by the control
plane.

This is the static-key form of signed deployments in
[Managed service assessment](#managed-service-assessment).

### Mediated cryptography

The closest prior art for the primary half is mediated cryptography: Boneh,
Ding, Tsudik and Wong, "A Method for Fast Revocation of Public Key Certificates
and Security Capabilities" (USENIX Security 2001). An online mediator holds a
share of a user's RSA key and revokes by refusing. The reference was checked on
2026-12-01. It is a split key, so it is closer to
[candidate 3](#candidate-3-a-split-key-with-share-refresh) than to the two
layers.

## Managed service assessment

This section assumes a managed service in which the vendor hosts the primary
and customers run the nodes. The market statements are general knowledge, not a
survey.

### Market position

- Most hosted control planes are fully trusted by their customers.
- Security reviews ask for single sign-on, role-based access, an exportable
  audit log, a compliance report, customer-managed encryption keys, tenant
  isolation, and data residency.
- A few vendors offer "the control plane cannot act on your machines" as an
  opt-in feature.

The full design is not needed to compete.

### Risks that grow with a hosted primary

- **Code execution on customer nodes.** A hosted primary that tells agents what
  to run is remote root on every customer's machines.
- **Customer secrets in the vendor's database.** A breach means every customer
  rotates every secret.

### Lower-cost forms

| Form | Replaces |
|---|---|
| The customer's CLI or CI signs each deployment version. The trusted public keys are written to the node at install and never come from the primary. The node refuses unsigned versions when enforcement is on | User keys, passkey derivation, and the authority chain |
| Two-key secrets with the customer's keys held outside the browser. The customer's CLI wraps the space private key to a node's key at approval. The primary keeps its outer half and its per-reference fetch check | Browser-held user keys and the authority chain |
| One primary per customer | Nothing; it limits a compromise to one customer |
| Session signatures (layer 1) | Nothing; it supplies the audit trail |

The two-key form without browser-held keys has three consequences:

- Reveal in the browser is unavailable, because the browser holds no key. It
  becomes a CLI operation.
- `PostV1SecretsGenerate` cannot run on the primary. The value is generated by
  the CLI or by an eligible node and encrypted to the space public key.
- The space keys need a recovery wrap, because the vendor cannot recover them.

### Central login

A managed service may give one person a single login across several clusters,
with a central identity provider that each cluster trusts. This section records
how that interacts with the keys in this design.

- **A session key belongs to one cluster.** Each cluster is its own browser
  origin and its own session row. The signed bytes include the cluster's
  identity, so a signature made for one cluster is not valid on another.
- **The login carries the session public key.** The cluster page generates the
  session key pair before it redirects to the identity provider, and the hash
  of the public key travels through the login as the nonce. The cluster binds
  the session row to that key when it verifies the signed login.
- **The identity provider authenticates and never admits a key.** A user key
  enters a cluster's authority chain only through a signature by a key already
  authorised in that cluster, or at genesis. Otherwise the identity provider is
  a trust root for every cluster.
- **User keys are per cluster.** One root secret per person derives a separate
  key pair for each cluster. A cluster's authority chain holds only its own
  public key for that person.
- **Recovering a login does not recover a key.** A password reset through the
  identity provider restores sign-in. Signing and reading secrets return only
  when another member admits the person's new key.

- **A session key lives and dies with its session row.** It has the row's
  expiry and is revoked by revoking the row. A new session needs a redirect
  through the identity provider, which is silent while the provider's own
  session is alive.
- **Signing out at the identity provider does not end cluster sessions.** The
  provider notifies each cluster the account belongs to, and the cluster
  revokes that account's session rows.
- **Nodes cannot see a revoked session.** Where nodes verify signatures, the
  session key carries a certificate from the user key with a short expiry, and
  that expiry bounds the exposure. Grants and node approvals are signed by the
  user key directly, not by a session key.

The static-key form above is unaffected, because the keys that nodes verify are
held by the CLI and never pass through the login.

### Browser-held keys under central login

Signing in and unlocking a key are separate steps. Single sign-on performs the
first. The second is a passkey operation that the cluster page performs
directly with the authenticator.

- **A passkey belongs to a domain, not to a server.** With the parent domain as
  its relying party, the identity provider stores the credential and verifies
  it at sign-in. A cluster page on a subdomain can also invoke the same passkey
  and evaluate its PRF. The PRF output reaches that page only.
- **One root secret per person.** The root is wrapped once per passkey and the
  wrapped copies are stored by the account service, which cannot open them. A
  cluster page fetches the wrapped root, unwraps it with the PRF output,
  derives the key pair for its own cluster, and discards the root. Adding a
  passkey is then one new wrap that covers every cluster.
- **Unlock is lazy.** The page asks for the passkey gesture at the first action
  in a session that needs the user key, not at sign-in.
- **A password alone cannot unlock a key.** The password is typed at the
  identity provider, so the cluster page never sees it. A person without a
  PRF-capable passkey uses the CLI or acts through session signatures only.
- **A third-party identity provider supplies no key material.** A person who
  signs in through a customer's own provider registers a passkey with the
  parent domain as a key holder, or uses the CLI.
- **Admission is separate from access to secrets.** An invite link can carry a
  secret whose public half the inviter signs into the authority chain, so the
  invited person's key is admitted when they redeem it. The space keys are
  wrapped to that key when a member's client is next online.

This needs the parent domain to stay off the Public Suffix List. It does not
extend to a customer's own domain without further browser support that was not
checked.

### External secret stores

An earlier position in the discussion replaced two-key secrets with secret
references that resolve on the node against the customer's own store. That
position is withdrawn as the default.

- The node needs a credential for the store. A compromised node reads
  everything that credential allows, which is wider than the references its
  deployments pin unless the customer scopes a credential per node.
- Scoping per node becomes the customer's work: roles, paths, and service
  account keys.
- The product aim is that one system owns secrets and their scoping. The
  primary's per-reference fetch check is that scoping, and the two-key design
  keeps it.

An external store remains an optional integration for a customer who is
required to use one.

### Claims, clients and key custody

Discussed on 2026-12-03. The statements about other products are general
knowledge and were not checked.

#### The term

The design is not described as zero-knowledge. Two-key secrets are a
split-knowledge, dual-control scheme: the primary never holds a key that opens
a secret, and every read needs a member's key and the primary's unseal at that
moment.

| System | Who can decrypt | Online gate |
|---|---|---|
| AWS Secrets Manager and KMS, Azure Key Vault, HashiCorp Vault | The provider's side, under its policy | Yes |
| Zero-knowledge vaults (1Password, Bitwarden) | The client alone | No. Revocation of what a client already holds is impossible |
| Azure Double Key Encryption | A customer key and a Microsoft key together | Partly. The closest product to this design |
| Two-key secrets | A member's key and the primary's outer layer together | Yes. A refusal revokes and every unseal can be logged |

The term would also collide with the zero-knowledge proofs of
[Consistency of space key wraps](#consistency-of-space-key-wraps).

#### The web UI is a gap because of the claim

A SaaS such as GitHub or a CI platform holds the keys to its customers'
systems, so a bad page served after a breach of it adds nothing. This design
claims that a breach of the primary does not reach the secrets, and the
primary serves the frontend (see [Limits](#limits)).

- The browser fetches the bundle on each load and does not check it. A static
  build does not change this: a primary taken over can serve one user, once, a
  page that takes the key it unlocks.
- Subresource Integrity does not close it. The page that carries the hashes
  comes from the same server.
- Serving the bundle from hosting apart from the primary protects against a
  compromise of the primary's host. It does not protect against the operator.

#### Three claims

| Claim | Holds with the web UI served by the primary |
|---|---|
| A copy of the database or a backup opens no secret | Yes |
| A live takeover of the primary takes no secret in bulk. It waits for users to unlock, one at a time | Yes |
| A hostile operator reads no secret | No. It needs the signed client below, keys the primary's origin cannot unlock, and the claim of [Verifier nodes](#verifier-nodes), because a primary that places workloads can schedule one that reads a secret on an eligible node |

The first two claims are made at launch, with the web UI named as the
remaining point of trust. The third is made only for a cluster configured for
it, as with verifier nodes.

#### Clients

| Client | Delivered by | Holds keys |
|---|---|---|
| Web app served by the primary | The primary, at each load | No, for a cluster configured for the third claim |
| Signed local client | A signed release pinned by hash. First the embedded bundle served by the CLI on localhost, later a desktop package such as Tauri | Yes |
| CLI | A signed release | Yes |

- Key operations run in a signed client: reveal, a new secret value, the
  approval of a user or node (which wraps space keys), and adding a root key.
- The update channel of a signed client is signed by a key the primary does
  not hold.
- A cluster can turn the web app off. The setting alone does not bind a
  hostile primary, which serves the page anyway. A link to it uses the
  genuine domain, so a user who checks domains is not warned.

#### Key custody

A user key held by the signed client is bound to the device: it is created in
the OS keychain or a secure enclave and unlocked by a biometric touch. No
unlock the client accepts works in a browser. A page served by the primary
then has nothing to ask for, so the third claim needs no further mechanism.

- A key derived from a password, or from a passkey whose relying party the
  primary's origin can invoke, loses this. The PRF of a passkey is bound to
  the relying party domain, so a page from that domain can evaluate it. The
  browser-held form of
  [Browser-held keys under central login](#browser-held-keys-under-central-login)
  stays for a cluster that does not make the third claim.
- A new device or a lost one is approved by another device, an admin or the
  root key, as in
  [Invites, recoveries and approvals with keys](#invites-recoveries-and-approvals-with-keys).

## Recommended order

1. Build session signatures (layer 1). They need no model change, work with
   passwords, and put signatures into the write log, which is the costly part
   to retrofit.
2. Shape the formats so the rest is additive: a signature beside each write
   event mutation, the previous head hash and the primary's signature on each
   write event, and `user_key` and `node_key` variants in the keyslot
   `wrapping` union.
3. Build the TPM-sealed machine key (`secrets.md`, Phase 3). It is independent
   of this design.
4. For a managed service, build signed deployment versions with static keys on
   the node, hash pinning, durable version counters, and two-key secrets with
   the customer's keys held by the CLI and the nodes.
5. Defer browser-held user keys, the authority chain, and the per-space head
   chain until there is a concrete driver: a customer who separates the primary
   from workloads, a compliance requirement, or a need to sign or reveal from
   the browser under enforcement.

The order above predates the base case of 2026-12-02 and was not reviewed
against it. Items 4 and 5 describe checks by a node that holds a part of the
state. [Verifier nodes](#verifier-nodes) are not planned for the medium term.

## Open questions

- Do nodes verify signatures? This decides between an audit feature and a
  change of trust model. Direction of 2026-12-02: a verifier node does, with
  the full state. A node with a partial view checks nothing (see
  [Verifier nodes](#verifier-nodes)).
- Is a hosted primary planned? It is the strongest reason to build beyond
  layer 1.
- Do the node access policies and the space domain policies become signed
  records in the authority chain? The route and ingress checks in
  [Network map](#network-map) need this.
- Is a deployment document signed as a whole or in sections (spec, run
  intent)?
- What confirms a new space key epoch when no recipient other than its author
  is online?
- Are network deny rules sent to every node unscoped, if a deny action is
  added?
- Does a witness on the customer's side co-sign network maps? Direction of
  2026-12-02: a verifier node on the tenant's side takes this place and
  co-signs nothing.
- Who resolves mutable references in a deployment spec (image tags, release
  names, branches)?
- Are entity ids chosen by the client or reserved before signing, so that a
  create signature can include its id?
- Is a signer's authority evaluated as of signing time, which needs authority
  history on the node and allows backdating by a removed user who colludes with
  the primary, or at the node's first acceptance of the version?
- How does a password user derive a key without sending the password?
- Does the primary run user workloads when the primary and workers are
  separated?
- Where does `PostV1SecretsGenerate` produce its value?
- Is a root key an entity or a list under the cluster settings, who replaces
  one that is lost, and which stream holds it?
- Does the installer generate the first root key, or take a public key?
- Is an agent a kind of author, or a fact of the session a write names?
- Which mechanism gives
  [hard deletion after a removal](#hard-deletion-after-a-removal)? The split
  key needs a review of the construction and a search for a system that uses
  it for this.
- Does the unit of the shared key stay the space?
- The open points of [Verifier nodes](#verifier-nodes).
- Does a node remove a volume on the `live` leaf alone, or on the signed
  delete of its deployment (see
  [The live leaf and volume removal](#the-live-leaf-and-volume-removal))?

## Sources

- [Tailnet Lock](https://tailscale.com/docs/features/tailnet-lock)
- [Tailnet Lock white paper](https://tailscale.com/docs/concepts/tailnet-lock-whitepaper)
- [`tailscale lock` command](https://tailscale.com/docs/reference/tailscale-cli/lock)
- [Keybase teams crypto](https://book.keybase.io/docs/teams/crypto)
- [Keybase per-user keys](https://book.keybase.io/docs/teams/puk)
- [Keybase team sigchain details](https://book.keybase.io/docs/teams/details)
- [Keybase team box auditor](https://book.keybase.io/docs/teams/box-auditor)
- [Keybase Seitan invites](https://keybase.io/docs/seitan)
- [Buildkite signed pipelines](https://buildkite.com/docs/agent/v3/signed-pipelines)
- [Desmedt and Frankel, Threshold cryptosystems](https://link.springer.com/doi/10.1007/0-387-34805-0_28) (CRYPTO 1989)
- [Herzberg, Jarecki, Krawczyk and Yung, Proactive Secret Sharing](https://www.doi.org/10.1007/3-540-44750-4_27) (CRYPTO 1995)
- [Shoup and Gennaro, Securing Threshold Cryptosystems against Chosen Ciphertext Attack](https://www.shoup.net/papers/thresh1.pdf) (EuroCrypt 1998, Journal of Cryptology 2002)
- [Boneh, Ding, Tsudik and Wong, A Method for Fast Revocation of Public Key Certificates and Security Capabilities](https://www.usenix.org/conference/10th-usenix-security-symposium/method-fast-revocation-public-key-certificates-and) (USENIX Security 2001)
- [NIST IR 8214C, First Call for Multi-Party Threshold Schemes](https://www.nist.gov/publications/nist-first-call-multi-party-threshold-schemes) (final, January 2026)
- [Jarecki, Krawczyk and Resch, Updatable Oblivious Key Management for Storage Systems](https://eprint.iacr.org/2019/1275) (CCS 2019)
- [RFC 9420, The Messaging Layer Security Protocol](https://rfc-editor.org/rfc/rfc9420)
- [RFC 9807, The OPAQUE Augmented PAKE Protocol](https://www.rfc-editor.org/info/rfc9807)
- [X-Wing hybrid KEM, IETF draft](https://datatracker.ietf.org/doc/draft-connolly-cfrg-xwing-kem/)
- [Threshold ML-KEM decapsulation, ePrint 2026/2220](https://eprint.iacr.org/2026/2220)

The papers, the RFCs and the drafts from Desmedt and Frankel down were found
by search on 2026-12-01. The abstracts or summaries were read and the
documents were not, with one exception: the scope, the requirements and the
timeline of the NIST report were read.
