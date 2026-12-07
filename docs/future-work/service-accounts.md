# Service accounts

What is left of the planning note from 2026-12-07. Service accounts are
built, for a deployment that runs as one. The built form is in
[auth.md](../engineering/auth.md#service-accounts) (the entity, the access
of an account, the session of an instance and what it reaches),
[api.md](../engineering/api.md#the-session-of-an-instance) (the entities and
the operation group), [engine.md](../engineering/engine.md#the-session-socket-of-an-instance)
(the socket and its protocol), [frontend.md](../engineering/frontend.md) and
[deployments.md](../product/deployments.md#running-as-a-service-account).
This note holds the decisions with their standing, what is not built, the
forms that were set aside, and the open points.

## Goal

A workload acts on the cluster state. Two cases set the direction:

- An operator deployment that reads cluster state and the state of a custom
  resource, and writes in response.
- A deployment that retrains a model at an interval, uploads it as an asset
  and deploys another deployment with it.

A machine outside the cluster, such as a CI runner, is the third case. It is
not built.

## Decisions

### Stated by the user or agreed in the discussion

| Decision | Standing |
|---|---|
| A service account is a new entity type and a new kind of author | Stated by the user |
| Access is evaluated for a service account as for a user. It holds what grants give it | Stated by the user |
| A service account can hold credentials, such as a signing key, with which a machine outside the cluster creates a session | Stated by the user. Not built |
| A deployment runs as a service account and holds no key of the account. The node that runs the instance vouches for it | Stated by the user |
| A compromised worker can act as every service account of the instances assigned to it. This is an accepted risk | Stated by the user |
| The node agent only facilitates a session for the instance. The container talks to the primary over its own HTTP connection to the Web UI listener. A tunnel of API traffic through the agent is set aside | Stated by the user |
| No privilege is attached to a workload itself. A deployment that acts on the cluster always names a service account | Stated by the user |
| A cluster admin creates and edits service accounts at first. A space admin that needs one gets it from a cluster admin, who creates the account, grants it rules in that space and grants the space admin the right to run deployments as it | Stated by the user |
| The right to run as an account is granted for single accounts | Stated by the user |
| A service account is a cluster-level entity, checked in space 0 like a user. It belongs to no space | Agreed. The assistant first proposed an account in a space and withdrew it |
| `run_as` is a new verb that applies to the kind `service_account` alone | Agreed |
| The space position of a `run_as` rule has no meaning of its own. It is checked in space 0, as for the other verbs of the kind | Recommended by the assistant and agreed |
| A rule names a single service account. `AuthzEntityRefTarget` gains `service_account` beside `deployment` | Agreed |
| A grant applies to service accounts through an arm of its own in the selector (`exact_service_accounts`). `all_users_excluding` never selects a service account | Recommended by the assistant, in the summary the user agreed with |
| A deployment write needs `run_as` on an account when the saved or the proposed spec names it, beside the permission to write the deployment | Recommended by the assistant, in the summary the user agreed with |
| A service account can run a deployment as itself | Stated by the user. The form, a derived rule that a deny still beats, is chosen by the assistant and not confirmed |
| The node creates the session by a write that it authors, sent over its cluster session. With signatures, the node signs it | Stated by the user |
| The node returns the session record to the container. The container holds its token and asks for another session when it expires | Stated by the user |
| With signatures, the container makes its key pair and hands the public key to the node with its request. The node never holds the private key | Stated by the user. Not built: there are no signatures |
| A session bound to the address of the worker or to its tunnel is a later step and not part of the first version | Stated by the user |
| The core process of the node answers the container, not the proxy | Stated by the user |
| The container makes the secret of its token from the first version and states its hash with the request. The core never holds the token | Recommended by the assistant and agreed |
| The container reaches the core over a Unix socket in a directory mounted into the container, with one listener for each instance. The listener that takes a connection is the identity of the caller | Recommended by the assistant and agreed |
| The protocol is a request and a reply. The container writes a request and reads a reply | Stated by the user |
| The request and the reply are protobuf messages, as the bodies of the API are, also while they hold little | Stated by the user |
| The reply is one message with a union of a session and an error. The error is broken down into kinds as required | Stated by the user |
| The request travels as HTTP over the socket | Recommended by the assistant and agreed |
| A container asks again after an error of the connection and does not exit. It exits on a reply it cannot decode | Agreed. The user first favoured an exit on every such error |
| A runtime in a virtual machine is out of scope. It was looked at to check that the socket does not close the way to it | Stated by the user |

### Chosen by the assistant while building, not confirmed by the user

| Choice | Why, and what else was possible |
|---|---|
| The session is an entity of the core stream, `InstanceSession` (type 34), that is created and never updated or deleted | A write the node authors needs an entity. A session ends by what the state holds, so no write ends it. The cost is that the sessions grow with no prune rule |
| A session is valid for 12 hours from its create on the clock of the primary, and a container is told to ask again after 6 | No lifetime was discussed. A shorter one costs more writes of the core stream, one for each instance and period |
| A session is valid only while the state still gives it: the instance is on the node of the session, not final, on a deployment version that names the account. This is read on every request | The alternative was a write of the primary that ends a session. Reading the state needs no such write and no reaction, and a stop, a move or a change of the account ends the session at once |
| An account that is renamed keeps its sessions. A deployment version that names another account ends the sessions of the instances of the old version when those instances are final, not before | An instance runs the version it was made for, so its account is the one that version names |
| The token is `s_<session id>.<secret>`, and the session holds the SHA-256 of the secret alone. The other bearer tokens hold the hash of the whole token | The container makes the secret before it knows the id of its session, so it cannot hash the whole token |
| The engine gives a session its id, and the node reads it from `NodeWriteReply.entity_ids`, a field added to the reply of every write of a node | The other writes of a node state the id they write. A session has no id until the engine gives one, and a placeholder id was more machinery |
| A session of another node's instance, of an instance that does not exist and of a deployment with no account are one refusal, in the access class | A node learns nothing of an instance it does not hold |
| A session reaches the routes that state the label `account` in their policy: 21 routes, among them the write, the state stream, the log and metrics queries and the asset content. It does not reach the reveal or the generation of a secret, sessions, passkeys, agent sessions, invites, recoveries or the root key requests | Chosen as what the two cases of the goal need. Each route is one word in `api_service.proto`, so the list is cheap to change |
| An account is never a cluster admin, whatever its grants: it takes no invite, no recovery and no count of the trees, and it approves no user. A grant of accounts does not count for the last-admin guard | An open point of the plan. An account can still hold every rule on `access` and so write grants. Whether that is wanted is open |
| A viewer takes each account it holds `view` on, by element. An account holds `view` and `run_as` on itself | The open point on visibility. A user who may run as one account sees that account alone |
| Naming an account in a spec needs `run_as` and no `view` beside it. Every write of a deployment that runs as an account needs `run_as`: a start, a stop, a rename, a delete, a move, and a write that removes the account | The open point on start and stop. A write that removes the account needs it too, so that a user without `run_as` cannot change a workload that holds the authority of an account in any way |
| A delete of an account that a deployment runs as or that a grant selects is refused by the reference laws. A rule may name an account that does not exist, as it may name a deployment that does not exist | The reference laws exist for every other reference |
| The name of an account is unique and is a label. An account holds an id and a name and nothing else | Credentials wait for the machine outside the cluster |
| The primary states the origin of its API to every node at the head of a session (`MsgToSecondary.api`): the scheme, the first hostname of the Web UI listener or the underlay address when it has none, the port, and the CA when the listener serves the certificate the primary made itself | The plan left the origin and the CA unchecked. The node stores nothing and asks no setting. A cluster whose containers cannot resolve the first hostname has no way to state another origin |
| The socket is `session.sock` in `<data dir>/instance-sessions/<instance id>`, mounted read-only at `/run/opendeploy-session`, with `OPENDEPLOY_SESSION_SOCK_PATH`. The socket has mode `0666` | A workload runs as any uid, and the directory is reached by its container alone |
| The limits of a listener: a burst of 4 requests and one more each minute, 8 open requests, a body of 1 KiB, 5 seconds to read, 20 seconds for the write | Numbers picked to bound a loop. None was discussed |
| The core holds the listeners, made before the reconciler receives the desired state that holds the instance. The runner mounts the directory for a spec that names an account | The directory must exist when the container starts |
| The cluster protocol stays 21 and the storage format stays 7. The two tables are added at an open | Everything since v0.0.643 is one release |
| The browser: a Service accounts tab on Users & access, a third arm of the selector in the grant dialog, and *Runs as* in the deployment editor with `service_account = service_account("name")` in code | No design was discussed for the pages |

## What is not built

- **Credentials of an account for a machine outside the cluster.** A
  signing key was named. Federation with the identity token of a CI
  provider holds no long-lived key and was not discussed further.
- **A transport for a runtime in a virtual machine.** The section below.
- **A prune rule for the sessions.** Each instance that runs as an account
  leaves a session every 6 hours. Nothing removes them.
- **Signed writes.** Once a write is signed by a session key, a workload
  needs a signer in its own language, and the container hands its public
  key to the node in place of the hash of a secret.
- **A session bound to the address of the worker or to its tunnel.**
- **A client library.** A workload encodes the protobuf messages itself.
  `testexamples/sessionclient` is the one client, written for the VM suite.
- **The field in `frontend/src/dsl/deployment.js`**, the model the editor is
  meant to converge on and does not use yet.

## What the VM suite covers and does not

The cases `service-account-*` (`testing-vms/e2e/cases/service-accounts.js`)
use the workload `testexamples/sessionclient`. They cover:

- An account is created and renamed, and cannot be deleted while a
  deployment runs as it.
- A container on a worker obtains a session. Its write of a space is
  refused in the access class with no grant, and made with a
  `cluster_admin` grant.
- A container on the node of the primary does the same.
- A container asks for a second session and writes with it. The workload is
  told to ask every 75 seconds, in place of the 6 hours a session states.
- The admin of a space, with no grant on the account, sees no account and
  is refused a stop of a deployment that runs as it. With one rule, `run_as`
  and `view` on the one account, it sees the account, and stops and deletes
  the deployment.
- After the upgrade of the agents, the containers that kept running obtain
  another session over the socket the upgraded core made again.
- The token of a session, used from outside its container, reads the state
  of the cluster and is answered 403 on a route without the label
  `account`. Once the deployment is stopped, the same token is answered 401.

Not covered:

- **The end of a session by its age.** A session ends 12 hours after its
  create on the clock of the primary. A VM case would need the clock of the
  primary moved, or a lifetime the harness can set. The unit test
  `TestTheTokenOfAnInstanceSessionIsItsServiceAccount` reads a session one
  minute before and one minute after that time.
- The hostname and the CA a session states. A container of the harness does
  not resolve the hostname of its Web UI listener, whose certificate is a
  supplied bundle, so the test workload is given the address to dial and
  the CA in its environment.

## A runtime in a virtual machine

A Unix socket does not cross the boundary of a virtual machine
([kata-networking.md](kata-networking.md) records the same limit for the
readiness socket). Nothing is designed. The user stated that the core need
not treat every runtime the same: the node agent can know the runtime and
carry the difference where that is the better implementation.

What stays the same for every runtime is the request and its reply, and the
write the core states to the primary. The transport can differ. Candidates:

| Form | The workload | The node agent |
|---|---|---|
| A forwarder in the guest | Connects to a Unix socket at the usual path | Unchanged: Cloud Hypervisor presents a vsock connection of a guest as a connection to a Unix socket on the host, at a path it names |
| vsock from the workload | Opens a vsock connection to the host. A client such as `curl` cannot | Listens for each virtual machine and knows the instance by the machine |
| A local address | Makes an HTTP request, as any client can | Listens on an address the attachment reaches and knows the instance by its source address, which the anti-spoofing rules of the node guarantee |

A forwarder puts a process in every guest, in an image the user owns. The
other two put the difference in the node agent. A virtual machine always
has a network attachment of its own, so the objection to an address for a
container in host networking does not hold for it.

The behaviour of Cloud Hypervisor is stated from memory and is to be
checked against Kata, which owns the vsock device of its sandbox.

Two rules keep the first version open to each form:

- The protocol is bytes on a stream. It uses no credential of the peer, no
  passed file descriptor and no permission of the socket file.
- The container reads where to connect from an environment variable.

## Set aside

| Form | Why |
|---|---|
| A tunnel of the API through the node agent | The upload of an asset and the event stream do not belong on the cluster session of a node, and the node would be the author |
| Privileges attached to a deployment, with no account | The check on a later write compares rule sets, what was attached drifts from what its author holds, and a move gives a deployment another id |
| An account that belongs to a space | A rule names single accounts, so a space is not needed for scope. A user belongs to no space |
| A selector on deployments in a `run_as` rule | A rule matches one entity. The authority of a workload does not depend on the deployment that carries it |
| The space position of a `run_as` rule as the space of the deployment | `space_admin` and every custom rule for all verbs in a space would convey `run_as` on every account there |
| A server on a local address that identifies the caller by its source address | A container in host networking has no address of its own, the core would depend on routes and policy that the reconciler and the proxy own, and the endpoint can be called by a workload that is tricked into a request |
| A secret handed to the container at start | It is a long-lived secret that can be copied, and the listener already identifies the caller |

## Open points

- **The origin a container is given.** The first hostname of the Web UI
  listener must resolve from a container, and a network policy must allow
  the connection. A cluster where it does not resolve needs a setting for
  the origin, or a name the proxy of the node answers. Not decided.
- **An account that holds `access`.** An account with a `cluster_admin`
  grant writes grants, and so can give itself and others any access. It is
  not a cluster admin for approvals, invites and recoveries. Whether an
  account should be kept from the kind `access` is open.
- **A `run_as` rule and the spaces a user sees.** The kind is checked in
  space 0, and the rule editor offers no space 0, so a rule made in the
  browser states every space. A rule that states every space makes the
  leaf of every space visible to its user (`Rules.SpaceVisible`), as it does
  for a rule on any other cluster-level kind. A user who is given `run_as`
  on one account in the browser therefore sees the name of every space.
  Found while writing the VM case. Not changed.
- **The routes of a session.** The list of 21 is the assistant's. Whether
  a workload should reveal a secret through the API is the main question:
  today it reads a secret through its environment alone.
- **The lifetime.** 12 hours and a renewal at 6 are not confirmed. So is
  the rate limit of a listener.
- **Pruning.** Which sessions leave the state, and when.
- **Nodes that must hold no account.** A pool of machines at greater risk
  can be kept from holding the authority of an account. The node access
  policies are the candidate place. A deny by space was considered with the
  space position and set aside with it.
- **The credentials of an account for a machine outside the cluster.**
- **Signed writes.** A workload needs a signer in its own language.
- **The transport for a virtual machine.** Which of the three forms, decided
  with the Kata work. The reconciler knows the runtime and the virtual
  machine, so the core learns from it where to listen.
- **A client that cannot decode a reply.** The agreed rule is that a
  container exits. `testexamples/sessionclient` asks again instead, so that
  the suite reads a line of its log and not a crash.
