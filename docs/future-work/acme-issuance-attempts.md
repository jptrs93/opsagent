# ACME issuance by nodes

The plan for ingress certificates, from a discussion on 2026-11-30. It was
built on 2026-12-01 and is kept for the reasoning. The VM harness orders a
certificate by each method from a test CA. No certificate has been ordered
from a real CA, and no live cluster has been read or upgraded. A node
obtains the certificate of a hostname from the ACME CA. The
primary decides which node does it and when, and records each try as an
`AcmeIssuanceAttempt` entity that nodes read from their projection. The
primary opens no order and holds no ACME account.

## Status

Phases 1 to 9 are built. [Implementation](#implementation) records where the
code is, what was chosen while building without a discussion, what is not
built and the limits found. The current behaviour is described in
[networking.md](../engineering/networking.md#acme-certificates) and
[secrets.md](../engineering/secrets.md#space-0).

The entity is in `datamodel/core/acme_issuance_attempt.dm` and the branch of
the projection tree is in
`datamodel/state_trees/node_projection_tree.dm`.

The table states what was agreed in the discussion. A row marked Proposed was
built as proposed and was not confirmed.

A review on 2026-11-30 added
[A node without the primary](#a-node-without-the-primary) and the node's part
of [Conversion](#conversion).

| Topic | Section | Standing |
|---|---|---|
| A node runs the ACME flow. The primary does not | [Roles](#roles) | Agreed |
| The ACME account key is local to a node and no field refers to it | [The account key](#the-account-key) | Agreed |
| One entity for each try, named `AcmeIssuanceAttempt`, with a state machine | [The attempt](#the-attempt) | Agreed |
| The primary names the initiator. A node does not claim a lease | [Roles](#roles) | Agreed |
| Each answering node reports on the attempt that it serves the answer. The applied report of a network map is not used | [Readiness](#readiness) | Agreed |
| `ChallengeReady` is decided inside the mutation that applies a ready report | [Readiness](#readiness) | Agreed |
| The same evaluation runs in the write of a node's disconnect | [Readiness](#readiness) | Agreed 2026-12-01, open to change later |
| A node acts on its projection and starts nothing of its own | [What a node does](#what-a-node-does) | Agreed |
| A node serves its hostnames from what it holds on disk, with the primary away and after an agent restart | [A node without the primary](#a-node-without-the-primary) | Agreed |
| The order on a node: store the projection, fetch its certificate secrets, replace the entries of the bundle, sweep | [A node without the primary](#a-node-without-the-primary) | Agreed |
| A supplied certificate takes the same steps | [A node without the primary](#a-node-without-the-primary) | Proposed |
| The method is stated by the routes of the hostname. No attempt tries another method | [The method](#the-method) | Agreed |
| Every route of a hostname states the same method, in every deployment | [The method](#the-method) | Agreed |
| HTTP-01 stays the default method | [The method](#the-method) | Proposed; not answered |
| A failed attempt is retried with a growing delay | [Retry](#retry) | Agreed. The delays are proposed |
| A renewal takes the same states. The primary prefers the last initiator | [Renewal](#renewal) | Agreed |
| The attempts are in the projection tree, grouped by hostname | [The projection tree](#the-projection-tree) | Agreed. The path element of a hostname is proposed |
| One certificate for a hostname, stored as an internal secret in space 0 | [The certificate](#the-certificate) | Agreed |
| Space 0 is the cluster admin's space. A name under `internal.` is the system's, and no user writes or reveals it | [Space 0](#space-0) | Agreed 2026-12-01 |
| A node's access to a secret is one function over the node's projection, for a worker and for the primary's own node | [Space 0](#space-0) | Agreed 2026-12-01 |
| A cluster setting names a secret of any space and no internal secret | [Space 0](#space-0) | Agreed 2026-12-01 |
| The secrets under `opendeploy.` are renamed to `internal.` | [Conversion](#conversion) | Proposed |
| No check inside the secrets manager beside the check of each path | [Space 0](#space-0) | Agreed |
| Double encryption is not part of this plan | [Deferred](#deferred) | Agreed |
| Instances, the network map and deployment secrets keep their caches on a node | [Deferred](#deferred) | Agreed |
| One entity, with the primary as its only writer | [Who writes each state](#who-writes-each-state) | Proposed. The alternative is open |
| Which users see an attempt | [Visibility](#visibility) | Proposed |
| The existing certificates are carried over without a new issuance | [Conversion](#conversion) | Proposed |
| A node takes no step of its own at the upgrade | [Conversion](#conversion) | Proposed |
| The order of the work | [Implementation plan](#implementation-plan) | Proposed |

## The code before the change

Two ACME paths exist. The plan changes the second and leaves the first.

- **The Web UI certificate.** The primary uses `autocert`
  (`backend/app/primary/webui/server.go`) for the hostnames of
  `https_web.acme_hosts`, with a cache directory on disk.
- **Ingress certificates.** `backend/app/primary/domain/acmeissue` runs on the
  primary alone.

The ingress path today:

1. A reconcile runs at start, on every deployment change and every 12 hours.
2. It collects the hostname of every HTTPS route that names no secret as its
   certificate source, across every deployment and space.
3. A hostname whose secret `acme.cert.<hostname>` holds a certificate with
   more than 30 days left is reused.
4. For the others the primary opens an order with its own account key (the
   internal secret `acme_account_key`) and receives an HTTP-01 token.
5. The token and its answer go into `AcmeState`, which the primary holds in
   memory. `nodepublisher` sends each node the subset for its hostnames in
   `NodeProjection.acme`, beside the projection tree.
6. The node's opendeploy-net answers on port 80. The primary sleeps 2
   seconds and asks the CA to validate.
7. The primary generates the certificate key, finalises the order and stores
   the chain and key as a version of `acme.cert.<hostname>` in the default
   space.
8. The binding of hostname to secret reference reaches the nodes in
   `AcmeState`. A node fetches the secret through `GetV1ClusterSecrets` and
   writes it into `certbundle.pb` for opendeploy-net.
9. A worker stores `AcmeState` under the `acme_state` key of its local store,
   in the transaction that applies a projection, and reads it at agent
   start. A restarted worker serves its certificates with the primary away.

What is wrong with it:

- **RR-11.** The certificate is an ordinary secret of the default space, so a
  deployment in any space can bind it and read the key. The lookup is by
  name, so a secret planted under that name is served.
- **The primary holds every key.** It holds the account key and the key of
  every certificate. A hosted primary is the wrong holder.
- **The state is in memory.** Pending challenges and bindings are in no log.
  A user cannot see why a certificate was not issued.
- **No backoff.** A failed issuance is retried on every deployment change.
  Let's Encrypt allows 5 failed validations an hour for a hostname and
  account, and pauses a hostname after many consecutive failures.
- **A blind wait.** Nothing confirms that a node holds the answer before the
  CA is asked to validate.
- **A fixed renewal time.** Renewal starts 30 days before expiry. Let's
  Encrypt moves the default lifetime to 64 days on 2027-02-10 and to 45 days
  on 2028-02-16.
- **A failed fetch removes a certificate.** A node fetches a certificate
  secret while it renders the bundle, and leaves out an entry whose secret it
  does not hold (`RenderCertBundle`). opendeploy-net replaces every
  certificate it holds with each bundle. A renewal whose secret cannot be
  fetched removes a certificate that is valid and on the node's disk.

## ACME facts the design uses

- **The account key.** An ACME account is a key pair registered with the CA.
  Every request is signed with it. It is not the key of a certificate. The
  answer to a challenge is the token joined to the thumbprint of the account
  key, called the key authorisation, so a passed challenge belongs to one
  account.
- **What a certificate states.** Names, not addresses. Validation proves
  control of the name at the time of the challenge.
- **HTTP-01.** The CA fetches
  `http://<hostname>/.well-known/acme-challenge/<token>` on port 80 and
  follows redirects. It works behind a front that terminates TLS and forwards
  port 80.
- **TLS-ALPN-01.** The CA opens a TLS connection on port 443 with the
  protocol `acme-tls/1` and expects a self-signed certificate that carries
  the SHA-256 of the key authorisation. It needs no port 80. It fails behind
  anything that terminates TLS in front of the node.
- **Several addresses.** Every address behind the name has to answer. Let's
  Encrypt does not try the addresses of a name in turn:
  - One request uses one address: the first IPv6 address of the lookup, or
    the first IPv4 address when there is none (`newValidationRecord` in
    Boulder).
  - The one retry is from IPv6 to IPv4, on a failed connection. A wrong
    status or a wrong body is final.
  - The validation runs from the primary site and from at least 4 remote
    sites, and each makes its own lookup. The primary site has to pass. Of 2
    to 5 remote sites 1 may fail, and of 6 or more 2 may fail.
  - With three addresses of which one has no answer, and sites that each land
    on an address at random, a validation with 4 remote sites passes about
    4 times in 10.
- **Authorisation reuse.** A CA sets no challenge while it holds a valid
  authorisation for the account and name. Let's Encrypt keeps one for 30
  days, for 10 days from 2027-02-10 and for 7 hours from 2028-02-16. A
  renewal comes later than that, so a renewal meets a fresh challenge.
- **Rate limits of Let's Encrypt**, from its page as updated in August 2026:

| Limit | Value | Counted for | Override |
|---|---|---|---|
| New orders | 300 in 3 hours | An account | By request |
| New certificates | 50 in 7 days | A registered domain, across accounts | By request |
| Certificates for the same exact names | 5 in 7 days | The set of names, across accounts | None |
| Failed validations | 5 in an hour | A hostname and account | None |
| New accounts | 10 in 3 hours | An IP address | None |

- **Renewals.** An order that renews through ARI is exempt from every limit.
  An order for the same exact names without ARI is exempt from the first two.
  `golang.org/x/crypto/acme` at v0.59.0, the client in use, has no ARI.

## Design

### Roles

- **The primary** decides that a hostname needs a certificate, creates the
  attempt, names its initiator and its answering nodes, and records each
  step. It holds no account and opens no order.
- **The initiator** is one node that publishes the hostname. It opens the
  order with its own account, reports the challenge, asks the CA to
  validate, generates the certificate key, finalises the order and registers
  the certificate.
- **The answering nodes** are the nodes that publish the hostname when the
  attempt is created. They serve the answer. The initiator is one of them.

A node publishes a hostname when it runs an instance of a deployment with a
route for it, or publishes the ingress of such a deployment
(`Fold.Hostnames`).

### The account key

Each node generates an account key at its first attempt, keeps it in a file
of its own and never sends it. The primary's internal secret
`acme_account_key` is removed. No field of the attempt refers to an account:
the key authorisation ends with the account's thumbprint, and `initiator`
says whose account it is.

### The attempt

`AcmeIssuanceAttempt` is one try to obtain a certificate for one hostname.
The definition is `datamodel/core/acme_issuance_attempt.dm`.

| Field | Meaning |
|---|---|
| `hostname` | The name on the certificate |
| `attempt` | 1 for a hostname with no failure since its last certificate, and one more after each failure |
| `method` | `Http01` or `TlsAlpn01`, as the routes state |
| `initiator` | The node that runs the order |
| `answering_nodes` | The nodes that publish the hostname at creation |
| `state` | See below |
| `challenge` | The token and the key authorisation, from `ChallengePosted` on |
| `ready_reports` | One entry for each answering node that has reported that it serves the answer: the node and the time |
| `certificate` | The secret reference, `not_before` and `not_after`, in `Issued` |
| `failure` | The reason and `retry_after`, in `Failed` |

Every field but `state`, `challenge`, `ready_reports`, `certificate` and
`failure` is fixed at creation. A retry or another initiator is a new
attempt, so a late report from an old initiator names an attempt that is
closed.

```text
start            -> Requested
Requested        -> ChallengePosted | Issued | Failed
ChallengePosted  -> ChallengeReady | Failed
ChallengeReady   -> Issued | Failed
```

`Requested` goes to `Issued` when the CA still holds a valid authorisation
for the account and sets no challenge. Every other attempt takes each state
in turn, with one answering node or many.

At most one attempt of a hostname is open, where open means `Requested`,
`ChallengePosted` or `ChallengeReady`.

### Who writes each state

The primary writes every transition. A node reports through a cluster
endpoint and the primary commits.

| State | Written when |
|---|---|
| `Requested` | The primary decides a certificate is needed |
| `ChallengePosted` | The initiator reports the token and key authorisation |
| `ChallengeReady` | Every connected answering node has reported that it serves the answer ([Readiness](#readiness)) |
| `Issued` | The initiator registers the chain and key |
| `Failed` | The initiator reports a failure, the initiator's session ends, the attempt passes its deadline, or the routes no longer state this method |

- **Readiness.** See [Readiness](#readiness).
- **Deadline.** An attempt that has not changed state for 5 minutes is
  failed. The issue timeout today is 4 minutes.
- **Registration.** The primary accepts a certificate from the initiator of
  the attempt alone. It checks that the leaf is for the hostname and matches
  the key, and reads `not_before` and `not_after` from the leaf.

An alternative is open: the fields a node reports as a record of their own,
in the way of `Instance` and `InstanceStatus`. It matters once a write is
signed by its author, because an answering node could then check that a
challenge came from the initiator.

### Readiness

An answering node reports on the attempt that it serves the answer. The
primary decides `ChallengeReady` from the reports.

- **The report.** An answering node that reads `ChallengePosted` writes the
  answer into `netstate.pb` and calls the primary. The primary commits an
  entry in `ready_reports` with the node and the time. A node has one entry,
  and a repeated report changes nothing.
- **The decision.** The mutation that applies a report evaluates the attempt
  before it returns. When every connected answering node has an entry, it
  writes `ChallengeReady` in the same commit. A node that is not connected
  is not waited for.
- **Connected.** `NodeStatus.is_connected`, which the primary writes in a
  commit when a session starts and when it ends
  (`SetNodeStatusByIdentifier`). The mutation reads it from the store.
- **A disconnect.** The write of a node's disconnect runs the same
  evaluation for the open attempts that name the node. An attempt whose
  initiator it is goes to `Failed`. An attempt in `ChallengePosted` goes to
  `ChallengeReady` when every answering node still connected has an entry.
  Without this an attempt waits on a node that has left, until its deadline.
  Since 2026-12-02 the mutation that writes the disconnect calls the
  evaluation itself (`acmeattempts.NodeDisconnected`), and so does the
  eviction of a node, with the ordinary retry delay.
- **Not used.** The applied report of a network map
  (`NetMapStatus.applied_seq`, `RecordApplied`). It says that a node has
  programmed its kernel routes from a map. Its one user is the barrier of
  the scheduler (`decisionInForce`, in the engine since 2026-12-02).
- **Cost.** One commit for each answering node of an attempt. Each changes
  the attempt, which every node of the hostname receives. The cost grows
  with the square of the number of answering nodes.

### The method

The challenge method is part of the deployment configuration. The
developer knows which one reaches the node.

- A route's `cert_source` states `Http01` or `TlsAlpn01`. A route that states
  none takes the default, `Http01`. The default stays HTTP-01 because every
  existing route uses it, and some may sit behind a front that terminates
  TLS.
- Every route of a hostname states the same method, in every deployment and
  space. A deployment write that would break this is refused. The check
  today (`resolveClaim` in `backend/lib/ingressplan/ingressplan.go`) compares
  the certificate source of routes on one node. The new check is for the
  cluster.
- An attempt copies the method at creation. A retry uses the same method. A
  method that cannot work fails on every attempt until the deployment is
  changed.
- A change of method closes the open attempt as failed and a new one starts
  with no delay.

### What a node does

What a node does for a hostname is a function of the attempts in its
projection and of the certificate secrets it holds. It starts nothing of its
own.

| Projection | The node |
|---|---|
| No attempt | Nothing |
| `Requested`, the node is the initiator | Opens the order, reports the challenge |
| `ChallengePosted` or `ChallengeReady` | Serves the answer |
| `ChallengePosted`, the node is an answering node with no entry in `ready_reports` | Reports that it serves the answer |
| `ChallengeReady`, the node is the initiator | Asks the CA to validate, finalises, registers the certificate |
| `Issued` | Stops serving the answer, fetches the secret, serves the certificate once it holds the secret |
| `Failed` | Stops serving the answer |

- A node serves the certificate of the last issued attempt of a hostname,
  whatever the state of a later attempt. The old certificate is served until
  the new attempt is `Issued` and the node holds its secret
  ([A node without the primary](#a-node-without-the-primary)).
- A node that finds itself the initiator of an open attempt it holds no
  order for, as after a restart, reports the attempt failed.
- A hostname with no issued attempt has no certificate. The TLS handshake
  fails, as it does today (`certificateForHello` in
  `backend/app/netproxy/https.go`). There is no self-signed fallback. Port 80
  redirects to HTTPS and answers challenges.

### A node without the primary

A node keeps on disk what it needs to serve its hostnames. It serves them
with the primary away, and after an agent restart with the primary away.

| On disk | What it is | Written |
|---|---|---|
| The stored projection | The node's pruned tree with the `acme` branch, in `projection_tree` and the `projection_tree_spine` key | In the local transaction that applies a projection, with the node's instance rows |
| The certificate secrets | The chain and key of each issued attempt in the stored projection, in the node's store of fetched values (`localinputs`) | When the node fetches one |
| The bundle | `certbundle.pb`, the certificates opendeploy-net serves | When an entry changes |

The node takes four steps, in this order:

1. **Store.** The node stores each projection it applies. This exists today
   (`MustApplyAssignments`), and nothing reads the stored tree. At agent
   start the node reads the attempts from it (`StoredProjectionTree`).
2. **Fetch.** The certificate secret of each issued attempt in the stored
   projection is a dependent of the projection. The node fetches the ones it
   does not hold after it stores a projection and after it connects to the
   primary. A fetch that fails is tried again. The fetch is not part of
   rendering the bundle.
3. **Replace.** The node replaces the entry of a hostname in the bundle when
   it holds the secret of the hostname's last issued attempt. Until then the
   entry stays as it is. The node reads the bundle at agent start, so the
   bundle is the record of what is served. An entry is removed when the node
   no longer publishes the hostname.
4. **Sweep.** The node removes a certificate secret from its disk when the
   stored projection does not name it and the node holds every certificate
   secret the projection names.

| Event | What the node serves |
|---|---|
| The agent restarts, with the primary present or away | The bundle as it was |
| An attempt is `Issued` and the fetch of its secret fails | The old certificate, until the fetch succeeds |
| The primary is away | Every certificate in the bundle, until it expires |

- **What needs a session.** A node opens an order, reports and registers
  with a session alone. It acts as an initiator on the projection that
  session delivered and not on the stored one. From the stored projection it
  serves certificates and challenge answers.
- **No issuance without the primary.** No certificate is issued or renewed
  while the primary is away. A renewal is due with a third of the lifetime
  left ([Renewal](#renewal)). A certificate can expire when the primary is
  away for longer than that.
- **A secret that cannot be fetched.** It holds the sweep of the other
  certificate secrets. This delays the removal of old values and changes
  nothing that is served.
- **A supplied certificate.** Proposed: the secret of a certificate a user
  supplies (`cert_source: secret`) takes steps 2 and 3. Its sweep is the
  sweep of a deployment's secrets, as today.
- **The primary's own node.** It writes its bundle through the same writer
  (`RunNetStateWriter`) and takes step 3 in the same way. It reads the
  attempts and the certificate secrets from the primary's own state, so
  steps 2 and 4 do not apply. An entry stays while the secrets store is
  locked.

Certificates are the first part of a node's state to follow these steps.
See [Deferred](#deferred) for the rest.

### The projection tree

The attempts are a branch of the node projection tree, `acme`, with one
group for each hostname.

```text
acme@8: []type AcmeHostname {
    hostname@1: leaf string
    attempts@2: []leaf core.AcmeIssuanceAttempt
}
```

- **Who takes a group.** A node takes the group of every hostname it
  publishes. The scope of a node changes when its hostnames change, and not
  when an attempt is created or deleted.
- **Why a group and not a flat list.** The last issued attempt is the binding
  of the hostname to its certificate. A node that starts to publish the
  hostname later has to receive it, so the readers of an attempt are the
  publishers of its hostname and not the nodes it names.
- **The path element.** A path is a list of integers (`projection.Path` is
  `[]uint64`) and a hostname is not one. Proposed: the first 8 bytes of the
  SHA-256 of the hostname. Two hostnames with the same value would share a
  group, and a node selects by the hostname in the leaf. A `Domain` entity
  with an id would replace the hash.
- **What is removed.** `AcmeState`, `NodeProjection.acme`, the per-node
  subset in `nodepublisher/acme.go`, `lib/acmestate` and the `acme_state` key
  of a worker's local store. ACME state becomes a function of the log, which
  answers an open question of
  [node-projection-tree.md](node-projection-tree.md). A worker reads its
  stored tree at agent start in place of the key
  ([A node without the primary](#a-node-without-the-primary)).

### The certificate

- One certificate serves a hostname, for every space that publishes it.
  Domain policies let several spaces share a hostname by path, and a client
  states no path at the handshake.
- The chain and key are one internal secret in space 0
  ([Space 0](#space-0)), with a version for each certificate. Its name is
  `internal.acme.cert.<hostname>`.
- An issued attempt holds the reference. The secret is found by that
  reference and never by a name.
- No deployment can bind it: `validateRefSpaces` already refuses a reference
  to a space 0 secret. No user can reveal it, because it is internal.
- The value has one consumer, opendeploy-net.
- The secret is deleted once no route claims the hostname.

A certificate a user supplies through `cert_source: secret` is the user's
own secret and is not changed by this plan.

### Space 0

Space 0 is the cluster's own space. A cluster admin holds permissions at
space 0, which is the cluster level of access rules. It holds two kinds of
secret, told apart by name:

| Secret | Written by | Revealed to |
|---|---|---|
| A name with the prefix `internal.` | The primary alone | No user |
| Any other name | A cluster admin | A cluster admin |

- **Internal secrets.** The keys of the cluster and the certificates of this
  plan. The prefix is reserved in space 0. The reserved prefix today is
  `opendeploy.`, refused on a user create, rename and move
  (`isReservedInternalName`).
- **An admin's secrets.** Credentials that cluster settings use, such as a
  bucket key or the GitHub token. A cluster admin sees space 0 in the vault
  and writes them there.
- **No deployment binds a space 0 secret**, as today (`refOutsideSpace`). A
  deployment of every space can bind a secret of the default space, so a
  credential that only a setting uses belongs in space 0.
- **A cluster setting** names a secret of any space. It names no internal
  secret.

Today the secrets manager refuses every space 0 row asked for by reference
(`recordByRefLocked` in `backend/app/primary/domain/secrets/secrets.go`).
That refusal is removed. Each path makes its own check, and there is one
check for each path:

| Path | Check |
|---|---|
| A node asks for a secret (`GetV1ClusterSecrets`) | The reference is a dependent of the node's projection: a secret of a deployment assigned to the node, or the certificate of an issued attempt of a hostname the node publishes. The space of the secret plays no part |
| The primary's own node resolves a secret (`Manager.Resolve`, `Manager.FetchSecrets`) | The same function. Today it calls the manager with no check |
| A user reveals, writes, renames or deletes a secret | An internal secret is refused. Another space 0 secret needs the permission at the cluster level |
| A deployment binds a secret | A space 0 secret is refused, as today |
| A cluster setting names a secret (`validateSecretRef`) | An internal secret is refused. Today the check is `MetaByRef`, which finds no space 0 row |
| The GitHub token reaches a node (`GetV1ClusterGithubCredentials`) | The node runs a deployment that uses GitHub. The endpoint reads the setting. Not changed |

- **One function for a node.** The check of the node path takes the node and
  the reference. A worker's fetch and the primary's own node both call it.
  It is the definition a node uses when it fetches the dependents of its
  projection ([A node without the primary](#a-node-without-the-primary)).
- **The reserved name is the kind of a space 0 secret.** It is the one check
  of the user paths and of the settings path. A secret has no kind field.

### Renewal

- A renewal is due when less than a third of the certificate's lifetime
  remains: 30 days of 90, 15 of 45.
- The primary names the initiator of the last issued attempt while that node
  still publishes the hostname and is connected, so the renewal is under the
  account that holds the certificate.
- A renewal takes the same states as a first certificate. There is no
  shorter path, because the authorisation of the last issuance has expired.

### Retry

- The primary creates no attempt for a hostname before the `retry_after` of
  its last failed attempt.
- Proposed delays by `attempt`: 1 minute, 5 minutes, 30 minutes, 2 hours, 6
  hours, then 24 hours. This stays under 5 failed validations an hour.
- The next initiator is the next connected publishing node in order of id
  after the one that failed. With one publishing node it is the same node.
- A certificate resets `attempt` to 1.

The common failure is a hostname whose DNS does not point at a node yet. It
ends without a deployment change.

### Retention

Kept for a hostname: its last issued attempt and its last attempt. Older
ones are deleted in the commit that makes them old. Every attempt of a
hostname is deleted once no route claims it.

### Visibility

Proposed: a user sees an attempt when the user sees a deployment with a
route for its hostname. An attempt is under no space. The challenge is not
secret: the CA reads it over plain HTTP.

## Options set aside

- **The primary initiates and a node holds the certificate key.** The account
  that passed the challenge can order a second certificate with a key of its
  own, so the primary could still obtain one.
- **A lease a node claims.** Each node would decide that a certificate is
  needed and the nodes would race. The primary already knows the need and
  holds the retry state.
- **A fallback from one method to the other.** A failed challenge costs one
  of 5 failures an hour, and the developer knows which method works.
- **A certificate for each space and hostname.** It keeps the space as the
  unit of every secret. It issues once for each space, and a node that
  publishes a hostname for two spaces holds two certificates for one name.
- **One space for each hostname.** Domain policies allow two spaces to share
  a hostname by path.
- **A refusal inside the secrets manager.** A second guard beside the check
  of each path.
- **A kind field on a secret.** The reserved prefix of a name states the
  kind.
- **A general secret shared by several spaces, or mirrored into another.** It
  adds a second authority over reveal and binding. A certificate has no user
  authority.

## Implementation

Built on 2026-12-01, on top of the change that makes a node read its network
from the projection tree it holds.

### Where the code is

| Part | Code |
|---|---|
| The entity, its table and its queries | `api-contract/model/acme.proto`, `pq/acme_issuance_attempts.go` |
| The transitions and the disconnect evaluation | `domain/acmeissue/attempts.go` |
| The manager, the registration of a certificate, the conversion | `domain/acmeissue/manager.go` |
| The method of a hostname and its check | `lib/ingressplan/acme.go`, `domain/deployments/ingress_acme.go` |
| The `acme` branch, the scope of a node, the claims | `lib/projection/acme.go`, `lib/projection/fold.go` |
| A node's access to a secret | `domain/secrets/node_access.go` |
| The user paths of space 0 | `webuihandler/secrets.go`, `webuihandler/config.go` |
| The four cluster endpoints | `clusterhandler/acme.go` |
| What a node does | `lib/acmenode` |
| The bundle, the net state writer, the TLS-ALPN-01 answer | `app/netproxy/netstate.go`, `alpn.go`, `https.go`, `ingress.go` |
| The worker's fetch and retention | `app/secondary/acme.go`, `retention.go` |
| Visibility, the exposure report | `webuihandler/visibility.go`, `domain/nodes/evict.go` |
| The frontend | `frontend/src/lib/acmeAttempts.js`, `components/deploymentForm.js`, `pages/secrets.js` |

### Chosen while building

None of these was discussed. Each can be changed.

| Choice | Reason |
|---|---|
| The deadline of an open attempt is 5 minutes from its last write, not from its creation | Each report of a node moves the attempt, so a slow CA does not fail an attempt that is making progress |
| A failure by deadline or by a lost initiator takes the ordinary retry delay. A change of method takes none and starts the attempt number at 1 | The method is the developer's change, not a failure of the hostname |
| The disconnect evaluation is an update trigger of the store | It runs in the commit of the disconnect, as agreed, with no call in each writer of a node status. Replaced on 2026-12-02 at the user's request: update triggers are removed, and the two writers of a disconnect (`nodes.SetNodeStatusByIdentifier`, `nodes.MarkEnrollmentDisconnected`) and `nodes.EvictNode` call `acmeattempts.NodeDisconnected` after their write. The rules they need moved to `domain/acmeattempts`, below `nodes`. The trigger also ran on the status written when a node's spaces change and on a metadata write of a node that was already disconnected; those no longer evaluate |
| The primary writes `is_connected = false` for every worker when it starts | A session does not survive a restart of the primary. This answers an open question of the plan |
| The manager creates no attempt while the secrets store is locked, and looks again each minute | A certificate could not be registered |
| The conversion runs in the manager's pass, once the store is unlocked. The initiator and the answering node of the converted attempt are the primary's node | The attempt needs a node and the primary obtained the certificate |
| The old secret is kept when a cluster setting binds it, as when a deployment does | A setting would lose its secret |
| The conversion runs only while the primary's old account key exists, and the manager deletes the key when the pass is done | A user could otherwise plant `acme.cert.<hostname>` for a hostname with no attempt. See [Conversion](#conversion) |
| The method of a hostname is the one of the current version of a deployment, and of a version an instance pins when no current version claims the hostname | A hostname is claimed while an instance still serves it |
| The hostname key in the tree is the first 8 bytes of the SHA-256 of the hostname | A path is a list of integers. See [Open questions](#open-questions) |
| `opendeploy.` stays reserved in space 0 after the rename | A store that failed to rename one secret still has it treated as internal |
| A secret of space 0 does not move to another space, and nothing moves into space 0 | A move is a clone under a new id and every reference would break. A destination of 0 already means the default space |
| `SecretCreateRequest.system_space` and the same field on generate | A space id of 0 already means the default space in a request |
| A supplied certificate takes the fetch and replace steps | Proposed in the plan, built |
| A bundle entry whose hostname has no known attempt is kept while a route serves it | An agent that starts with a stored tree from before the upgrade knows no attempt |
| The retention sweep drops no secret and no plain value while a certificate secret is missing | One rule for the sweep. Assets and issued TLS files are still swept |
| An initiator cancels its orders when its session ends | The primary fails the attempt at the disconnect |
| A ready report is sent again after 10 seconds while the attempt stays posted | A report lost with a connection |
| Port 443 listens on a node that has a TLS-ALPN-01 answer and no route yet | The CA must be able to connect |
| The proxy reads the ALPN list from the raw ClientHello | The route is chosen before any TLS library sees the hello |
| A user sees an attempt through the current version of a deployment it can view. The hostnames are read once for a connection and again after a deployment write | The rule of the plan, as a cache on the stream |
| The exposure report lists a hostname the node publishes only when it has an issued certificate | Without one the node held no certificate |
| The vault shows `_system` to a viewer who was sent a secret in it | The server sends those to a cluster admin alone |
| Text form `acme("tls-alpn-01")` in the editor | `acme()` stays the default |

### Not built

- Phase 0. No live cluster was read. The questions of that phase are open for
  both clusters.
- An end-to-end case with a hostname published on two nodes. The harness
  orders one certificate by each method on one node, from `acmetestd` on the
  repo mirror VM. Readiness across two answering nodes is tested against the
  in-process CA of `lib/acmenode/acmetest`, which checks no request
  signature.
- An order against a real CA, or against Pebble.
- An end-to-end case of the upgrade: a cluster that holds
  `acme.cert.<hostname>` and the primary's account key, upgraded to this
  release.
- The conversion on a copy of a live database.
- A "retry now" for a failed attempt.

### Limits found

- An account key on a node can outlive the node's membership. An evicted
  node that follows the eviction deletes the key and its certificate bundle.
  One that does not keeps the account, and the CA keeps an authorisation of
  that account valid for a time. The exposure report lists the hostnames with
  an issued certificate and not the ones the node holds an authorisation for.
  Before this work an evicted node kept its certificate bundle.
- Two hostnames with the same 8-byte key share a branch of the tree. Each
  node that takes either receives the attempts of both. Nothing detects it.
- A registration from a node that is not the initiator is refused after the
  certificate is parsed, so such a node can tell whether a certificate it
  made up matches the hostname of an attempt.
- A user who gains a route for a hostname sees its attempt at the attempt's
  next write or at the next snapshot of the stream.
- A hostname claimed only by a version that an instance pins is not shown to
  a user by the visibility rule, since the rule reads current versions.
- The certificate of a hostname is deleted once no route claims it. A route
  removed and added again orders a new certificate, which counts against the
  CA's limit for the same names.
- The proxy of a node on an earlier release does not answer TLS-ALPN-01. The
  proxy is a system deployment and may lag the agent.
- The converted attempt names the primary's node as initiator and answering
  node, whether or not that node publishes the hostname. The data model
  states that the initiator is an answering node, and says nothing of a
  publisher, so the law holds.
- A deployment save that names a space 0 secret as the certificate of a
  route may be refused by the certificate check before the space check.

### Tests that ran

`go test ./...` and the frontend tests pass on 2026-12-01. `go build` and
`go vet` pass for darwin and linux.

- `acmeissue`: each transition and refusal, readiness and the disconnect
  evaluation, and the manager with a clock (creation, the deadline, the
  delays, the choice of initiator, renewal, a change of method, a hostname no
  longer claimed, the conversion with a bound and an unbound old secret, and
  a node's access to the certificate through `ResolveForNode` and
  `NodeProvider`).
- `acmenode`: the issuer for both methods with one node and with two, a CA
  that holds a valid authorisation, a failed validation, an initiator with no
  order, and a stored projection that opens no order.
- `netproxy`: the `acme-tls/1` handshake and a hello for the same hostname
  without it, the ALPN list of a hello, the method of an answer, the bundle
  that keeps an entry until its secret is held, and the writer at agent
  start.
- `secondary`: the fetch of each certificate secret, and the two retention
  rules.
- `webuihandler`: the space 0 user paths, a setting, a bind, the method
  check, and the visibility of an attempt.
- `clusterhandler`: the four endpoints and their codes.
- `nodepublisher`: the scope of a node as its hostnames change, and the
  random scenario with attempts.
- `secrets`, `authz`, `nodes`: the internal prefix, the rename at `Open`, the
  cluster-level secret permissions, the exposure report.
- The security report: `reproduce_rr11.py` runs two closure checks, a check
  that a domain policy keeps a hostname to one space, a check of the route
  under the built-in policy (accepted position AP-3), and a closure check that
  a policy cannot take away a hostname an instance still serves. RR-11 was
  closed on 2026-12-01.

## Implementation plan

Each phase leaves the tree building and the tests passing. The cluster
protocol changes once, in phase 4.

### Phase 0. Read the live clusters

- List the `acme.cert.*` secrets and the deployments that bind one as an
  ordinary secret. A bound one blocks its deletion in the conversion.
- List the hostnames shared by more than one space.
- Confirm each worker reaches the ACME directory. Today the primary alone
  needs to.
- Read how a node that only publishes a route obtains the route and the
  certificate today, and whether the allowed set of `GetV1ClusterSecrets`
  covers it.

The flippingcopilot copies are the routine check. An allevia database needs a
confirmation for the occasion.

### Phase 1. The entity

- `api-contract/model/acme.proto` with `AcmeIssuanceAttempt`, as core entity
  27, and its entry in `CoreEntity` and `CoreEntityType`.
- `TLS_ALPN_01` in the challenge enum of `AcmeCertSource`.
- `pq`: the table, `materialise.go`, `snapshot.go`, `event_views.go`,
  `mutations.go`, and the laws of the data model as checks before the first
  `q.Apply`.
- A domain package for the writes: create, the four transitions, delete.
- The root tag in `acme_issuance_attempt.dm`, and `TlsAlpn01` in
  `deployment.dm`.

### Phase 2. The method

- The check that every route of a hostname states one method, under the
  write lock on create, update and clone.
- `cert = acme(...)` in the HCL and DSL forms of the frontend, with the
  method as an argument.
- A stored state that already breaks the rule cannot exist: one method
  exists today.

### Phase 3. Space 0 and the certificate secret

- The reserved prefix `internal.` in space 0, in place of `opendeploy.`:
  refused on a user create, rename, move, update, delete and reveal.
- Remove the space 0 refusal of `recordByRefLocked`.
- A cluster admin lists, creates, updates, reveals and deletes the other
  secrets of space 0, with the permission at the cluster level.
- `validateSecretRef` refuses an internal secret.
- The node path as one function over the node's projection, called by
  `GetV1ClusterSecrets` and by the primary's own node in place of
  `allowedRefs` and the direct calls of `Manager.Resolve` and
  `Manager.FetchSecrets`. The certificate of the last issued attempt of each
  hostname the node publishes takes the place of the `AcmeState` bindings.
- The write that registers a certificate: a new internal secret in space 0
  for the first certificate of a hostname, and a new version after that.

### Phase 4. The projection tree

- The `acme` branch in `lib/projection`: the group of a hostname, the leaf of
  an attempt, the dirty set of an attempt write, and the scope of a node from
  its hostnames.
- The worker's `Follower` derives the attempts of the node's hostnames.
- At agent start the worker reads the attempts from its stored tree
  (`StoredProjectionTree`, which has no caller today).
- A change under `acme` does not make a node assemble its network map.
  Today every change outside `assigned` and `live` does (`Follower.apply`).
- Remove `NodeProjection.acme`, `AcmeState`, `nodepublisher/acme.go`,
  `lib/acmestate` and `LocalKVAcmeState`. A worker deletes the `acme_state`
  key at agent start.
- Cluster protocol 18. v0.0.636 is 17.
- Proposed on 2026-12-01: the `NodeProjection` message goes with its `acme`
  field, and a session carries `ProjectionFrame` messages. Without the ACME
  state the wrapper holds a number the frame repeats (the block number,
  `block_seq`, since 2026-12-02) and a tree that is always present. The data model states this in
  `datamodel/wire/node_projection.dm`.

### Phase 5. The primary's manager

`app/primary/domain/acmeissue` is rewritten. It no longer speaks ACME.

- It creates an attempt for a hostname that an ACME route claims when no
  attempt is open, a certificate is missing or due for renewal, the
  `retry_after` of the last failure has passed, and a publishing node is
  connected.
- It chooses the initiator and the answering nodes.
- The mutation that applies a ready report writes `ChallengeReady` when
  every connected answering node has reported ([Readiness](#readiness)). The
  write of a node's disconnect runs the same evaluation.
- It fails an attempt on a lost initiator, a passed deadline or a changed
  method.
- It deletes old attempts and the attempts and secret of an unclaimed
  hostname.
- It wakes on a commit that touches a deployment, an instance, an attempt or
  a node status, and on the next due time.
- Three cluster endpoints for the initiator: report the challenge, register
  the certificate, report a failure.
- One cluster endpoint for an answering node: report that it serves the
  answer.

### Phase 6. The node's issuer

A package under `lib`, used by the worker and by the primary's own node.

- The account key: generated at first use, in a file of mode `0600` under
  the node's data directory.
- The order, the choice of the challenge of the attempt's method, the
  report, the wait for `ChallengeReady`, validation, the certificate key, the
  finalise and the registration.
- The directory of the CA from `OPENDEPLOY_ACME_DIRECTORY`, now read on every
  node.
- `netstate.pb` carries the answers of the open attempts of the node's
  hostnames.
- The ready report of an answering node, sent once the file with the answer
  is written.
- The steps of [A node without the primary](#a-node-without-the-primary):
  - The fetch of certificate secrets after a projection is stored and after
    the node connects. `RenderCertBundle` no longer fetches.
  - The bundle read at agent start, and an entry replaced when the node
    holds the secret of the hostname's last issued attempt.
  - The retention sweep of local secrets reads the issued attempts of the
    stored projection in place of the `AcmeState` bindings, and removes no
    certificate secret while the node lacks one the projection names.

### Phase 7. TLS-ALPN-01 in opendeploy-net

- The 443 listener already reads the ClientHello once to choose a route by
  SNI. A hello that offers `acme-tls/1` for a hostname with an open
  `TlsAlpn01` attempt is answered with the challenge certificate, before any
  route is chosen.
- The challenge certificate is built from the key authorisation.
  `acme.Client.TLSALPN01ChallengeCert` needs the account key, which an
  answering node does not hold, so the node builds the certificate itself: a
  self-signed certificate for the hostname with the `acmeIdentifier`
  extension holding the SHA-256 of the key authorisation.

### Phase 8. Conversion

See [Conversion](#conversion).

### Phase 9. Frontend

- The attempts of a deployment's hostnames beside its routes: the state, the
  expiry, the last failure and the time of the next attempt.
- The visibility rule in `visibility.go`.
- The node exposure report (`nodes/evict.go`) reads the issued attempts.
- The vault shows space 0 to a cluster admin, with the internal secrets
  listed and not revealed.

### Phase 10. Documents and the end-to-end run

- `docs/engineering/networking.md`, `secrets.md`, `api.md` and
  `node-projection-tree.md`; the user documentation of the deployment
  reference; `upgrade_log.md`.
- The security report: what of RR-11 this closes and what stays open, in the
  same pass as the change.
- An ACME test server in the VM harness. The harness has none today:
  `https-ingress.js` uses supplied certificates and checks only that an
  unknown token returns 404.

## Conversion

An upgrade must not leave a hostname without a certificate.

- The existing certificates are sealed under an associated value that names
  their secret id, so a copy into a new secret is a re-seal and needs the
  store unlocked. The step runs at primary start after the unlock, not in the
  format conversion of `pq`.
- For each hostname an ACME route claims, with a valid `acme.cert.<hostname>`
  in the default space and no issued attempt: one commit writes the space 0
  secret with the same value and an `Issued` attempt that refers to it. The
  initiator of that attempt is the primary's node.
- The old secret is deleted in the same commit when no deployment binds it.
  One that is bound stays, and the upgrade log says so.
- Proposed: each secret under `opendeploy.` is renamed to the same name under
  `internal.`. A rename keeps the secret id, so no value is sealed again.
  The names of today that are not reserved, `opendeploy.config.` and the Web
  UI bundle, are read again when this is built.
- `acme_account_key` is deleted. The account is not moved to a node. The
  first renewal of each hostname is under a new account, as an order for the
  same exact names.
- A hostname with no valid certificate gets an attempt in the ordinary way.
- The step does nothing once every claimed hostname has an issued attempt.

Changed while building, on 2026-12-01, and not discussed. As written above,
the step would run for any hostname with no attempt, at any time after the
upgrade. `acme.cert.<hostname>` is an ordinary secret of the default space,
so a user with `secret:create` there could write one for a hostname that has
no attempt yet, and the primary would take it as the certificate of the
hostname. The step, the rename and the reservation below were removed on
2026-12-02, with v0.0.638 as a required release
([api.md](../engineering/api.md#required-release-v00638)). As built in
v0.0.637:

- `secrets.Open` renames `acme_account_key` to `internal.acme_account_key`
  and does not delete it.
- The step runs only while that key exists and the store is unlocked.
- The manager deletes the key at the end of the first pass in which no
  carry-over failed. A hostname claimed after that pass gets an attempt in
  the ordinary way, whatever secret has its old name.
- The name `acme_account_key` is reserved in space 0, so no user creates the
  key again.

The cluster protocol changes, so a node has no session until it and the
primary both run the release.

Proposed: a node takes no step of its own at the upgrade. The steps of
[A node without the primary](#a-node-without-the-primary) carry it over.

- The agent of the release starts with a stored tree that has no `acme`
  branch. It knows no issued attempt, so it leaves each entry of the bundle
  as it is.
- It deletes the `acme_state` key and does not read it. The delete was
  removed on 2026-12-02 with the conversion.
- The upgraded primary sends the issued attempts of the conversion in the
  node's projection. The certificates are under new secret ids. The node
  fetches them and replaces the entries.
- The secrets under the old ids are orphans and are swept. The entries of
  the bundle do not depend on them.

The order in which the primary and the nodes are upgraded does not change
what is served. A node serves the bundle it holds until it holds the
converted certificates.

## Tests

- The domain package: each transition, each refused transition, one open
  attempt for a hostname, a report from a node that is not the initiator, a
  report for a closed attempt.
- Readiness: a ready report from each answering node in turn, with
  `ChallengeReady` written by the last; a repeated report; a report from a
  node that is not an answering node; an answering node that is not
  connected; an answering node that disconnects after the others have
  reported; the initiator disconnecting.
- The manager, with a clock: creation, the deadline, the delays, the choice
  of initiator, renewal, retention, a hostname no longer claimed.
- The method check: two deployments, two spaces, a clone.
- The space 0 paths: a node fetch for a hostname the node publishes, for one
  it does not, for an internal secret; the same for the primary's own node;
  a user reveal, write, rename and delete of an internal secret and of an
  admin's secret, with and without the cluster permission; a bind; a setting
  that names an admin's secret, a secret of another space and an internal
  secret.
- The projection: the scope of a node as its hostnames change, the dirty set
  of an attempt write, `Engine.CheckProjection`.
- The node's issuer against an ACME test server, for both methods, with one
  node and with two.
- opendeploy-net: the `acme-tls/1` handshake, and a hello for the same
  hostname without it.
- A node with no session: an agent start leaves the bundle as it is; an
  issued attempt whose secret is not held keeps the entry of its hostname,
  and the entry is replaced when the secret arrives; the sweep removes no
  certificate secret before that; a stored tree with no `acme` branch, as at
  the upgrade.
- The conversion on a copy of a live database.

## Costs and limits

- **Every node that may be an initiator reaches the CA.** Today the primary
  alone does.
- **Nothing is issued or renewed while the primary is away.** See
  [A node without the primary](#a-node-without-the-primary).
- **The primary still sees every certificate key.** The initiator sends the
  chain and key to the primary, which seals them under its own key. See
  [Deferred](#deferred).
- **RR-11 was closed with a second change.** A second space no longer reads the key as
  a bound secret, and a planted secret is not served. Under the built-in
  domain policy a second space can still claim a hostname, and its nodes then
  receive the certificate. Since 2026-12-01 that is documented authority and
  not a finding: the space domain policies decide which space may publish a
  hostname, and the default of a policy is a product decision (AP-3 in
  `docs/engineering/auth.md`, methodology version 2 in
  `docs/engineering/security-severity.md`). Agreed with the user on
  2026-12-01. One gap was found while the control was checked: a policy write
  read the current version of each deployment, so a policy that took a
  hostname away was accepted while an instance still ran an older version that
  routed it, and the node of that instance kept the certificate. Fixed on
  2026-12-01, at the user's direction: a policy write is refused while a
  version that an instance still runs holds the hostname
  (`spacedomainpolicies.requireRoutesAllowed`).
- **No ARI.** A renewal counts as an order for the same exact names. It is
  exempt from the limits on orders and on a registered domain, and not from
  the limit of 5 certificates in 7 days for the same names.
- **A managed service under one registered domain** shares 50 new
  certificates in 7 days across every cluster. It needs an override from
  Let's Encrypt or an entry in the Public Suffix List.
- **opendeploy-net loads `netstate.pb` after the agent writes it.** A node
  reports that it serves the answer when the file is written, and does not
  wait for the load. Agreed on 2026-12-01, for simplicity. A validation that
  arrives before the load fails the attempt and costs one of 5 failures an
  hour.
- **The Web UI certificate is not changed.** It keeps `autocert` and an
  account of its own on the primary.

## Deferred

- **Double encryption.** With the two-key design of
  [user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md)
  the initiator would encrypt the certificate before it reaches the primary.
  Two candidates were discussed for who can open it: a key for each hostname
  wrapped to the spaces the domain policies allow, with the wraps made when a
  policy changes, and a wrap to the spaces that publish the hostname. Two
  points were raised and not settled. The default policy allows every space
  every hostname, so access by policy gives every space every certificate.
  Whoever wraps a key for a space has to hold the key already, so a user of
  the new space cannot do it. That note says space 0 secrets stay under the
  primary's key alone; a certificate would be a second class of space 0
  secret.
- **A `Domain` entity.** It would give a hostname an id, hold `attempt` and
  `retry_after`, name the spaces of the hostname, and be the path element in
  the projection tree.
- **The Web UI behind opendeploy-net.** The primary would serve HTTP alone
  and the Web UI would be a route of the proxy, with a certificate issued as
  any other. It removes `autocert`, its cache directory on disk, the setting
  that names a Web UI bundle and the reserved claim of the Web UI listener.
  To settle then: a way in when the proxy is broken, the first start of an
  install with no proxy and no certificate, and the Web UI waiting for a
  container at start.
- **ARI**, which needs another ACME client.
- **DNS-01 and wildcard certificates.**
- **The steps of a node for the rest of its state.** A worker started from
  three caches: its instance rows, the `worker_cluster_net_map` key and the
  `acme_state` key. This plan moved certificates to the stored projection,
  and the change before it moved the network there. Instances keep their
  cache. The secrets
  of a deployment are fetched when the deployment is prepared
  (`EnsureReady`) and swept on a timer, so an instance that is assigned and
  not yet prepared cannot start while the primary is away.

## Open questions

- Does the default stay HTTP-01?
- Is the hash of the hostname acceptable as the path element until a
  `Domain` entity exists?
- Is `NodeStatus.is_connected` written false for every node when the primary
  starts? No such write was found. Built on 2026-12-01 without a discussion:
  the primary writes it for every worker at start.
- Are the fields a node reports a record of their own?
- Which users see an attempt of a hostname that two spaces share? As built, a
  user of either space does.
- Is an attempt of a hostname shown to a user as part of the deployment, or
  as a list of its own? As built, as a line for each hostname in the
  networking pane of the deployment.
- Does the certificate of a hostname stay for a time after its last route is
  removed?
- Does a failed attempt get a "retry now"?
- Is the account key of an evicted node a concern, and for how long does the
  CA keep its authorisations?
- What happens to a hostname whose only publishing nodes cannot reach the CA?
  Today the primary issues for them.

## Sources

- Let's Encrypt, Rate Limits, updated 2026-08-05:
  `https://letsencrypt.org/docs/rate-limits/`
- Let's Encrypt, Challenge Types, updated 2026-02-12:
  `https://letsencrypt.org/docs/challenge-types/`
- Let's Encrypt, IPv6 Support, read 2026-12-01:
  `https://letsencrypt.org/docs/ipv6-support/`
- Boulder, `va/http.go` and `va/va.go` on `main`, read 2026-12-01:
  `https://github.com/letsencrypt/boulder/tree/main/va`
- Let's Encrypt, the move from 90 to 45 days, 2025-12-02:
  `https://letsencrypt.org/2025/12/02/from-90-to-45`
- The security re-review of 2026-11-29, finding RR-11:
  `docs/security-reviews/2026-11-29-opendeploy-security-re-review.html`
