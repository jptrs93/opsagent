# Node core and reconciler split

A planning note from a discussion on 2026-12-03. A node is split into a
state core, which holds the state, the keys and the connection to the
primary, and a reconciler, which programs the machine towards the state the
core gives it. The first steps keep every part in Go. A core in Rust is a
later possibility. The first step, two packages in one process, was built on
2026-12-07 ([The first step](#the-first-step)), and the same day its values
became messages of the data model with a protobuf encoding (step 1 of
[Steps](#steps)). The processes, the wrapper and the rest are not built.

## Status

The table states what was agreed in the discussion. A row marked Proposed
was put forward here and not confirmed.

| Topic | Section | Standing |
|---|---|---|
| The first step formalises the split and its contract with every part in Go | [Steps](#steps) | Stated by the user |
| The core and the reconciler run as separate processes in the base case | [Processes](#processes) | Stated by the user |
| A wrapper process is the systemd unit. It starts the children, connects them with a pipe and restarts them | [Processes](#processes) | Stated by the user |
| A failure of the interface between the processes is a panic, and the wrapper restarts the process | [Two kinds of failure](#two-kinds-of-failure) | Stated by the user |
| The core pushes desired state. The reconciler owns the reconcile loops and pushes statuses back. The reconciler is not a driver the core calls | [The contract](#the-contract) | Proposed. Agreed in the main by the user |
| The core owns the connection to the primary, the machine key and the decryption of secrets | [Ownership](#ownership) | Proposed. Agreed in the main by the user |
| A domain outcome travels as a status, never as an error of the interface | [Two kinds of failure](#two-kinds-of-failure) | Proposed. Agreed in the main by the user |
| Log and metrics storage, queries and the archive are an independent component inside the core process, which can be moved to its own process later | [Logs and metrics](#logs-and-metrics) | The user's current position. Undecided |
| The reconciler collects logs and metrics into the WAL. The data component owns everything after the WAL | [Logs and metrics](#logs-and-metrics) | Proposed |
| A primary that is also a worker works as a worker does | [A primary that is also a worker](#a-primary-that-is-also-a-worker) | Stated by the user as the eventual aim |
| The core, and later the data component, may move to Rust. The reconciler stays in Go | [Rust later](#rust-later) | Stated by the user as a possible direction |
| The first step: two packages in one process, desired state as a value the core hands over, statuses as values it gets back | [The first step](#the-first-step) | Planned on 2026-12-06. Built on 2026-12-07 |
| The core sends what the `Follower` derives, not the projection frames | [The first step](#the-first-step) | Proposed by the assistant, agreed by the user on 2026-12-06 |
| The reconciler pushes the latest status of each instance. The core numbers the statuses and holds the versioned table | [The first step](#the-first-step) | Proposed by the assistant, agreed by the user on 2026-12-06 |
| The reconciler does nothing until its first snapshot, and leaves what runs on the machine as it is | [The first step](#the-first-step) | Stated by the user on 2026-12-06 |
| The data component is part of the core for now | [State on each side](#state-on-each-side) | Stated by the user on 2026-12-06 |
| The contract is derived values, not the projection tree. `DesiredState` and the statuses are defined in the data model as a module with a protobuf encoding, reuse the leaf types of the tree where they match, and carry the network as a message, so the reconciler no longer imports `lib/projection` | [The contract as built](#the-contract-as-built) | Recommended by the assistant, built on the user's go-ahead on 2026-12-07 |
| The reconciler reads the architecture and the capacity of the machine, and the core states them | [The contract as built](#the-contract-as-built) | Recommended by the assistant, agreed by the user on 2026-12-07 |
| What the first step chose while it was built | [Chosen while building](#chosen-while-building) | Chosen by the assistant. Not confirmed |

## Purpose

- **A formal boundary between state and the world.** The core is a
  deterministic consumer of the stream: it folds what it receives into state
  and derives what the node must run. The reconciler acts on the machine. The
  boundary exists in the code today as the projection `Follower`
  (`backend/lib/projection/assemble.go`) and the `DeploymentOperator`
  (`backend/lib/engine`), and is not enforced.
- **One implementation of what must match.** A core in Rust can be shared by
  the primary, verifier nodes and the desktop clients (see
  [Claims, clients and key custody](user-signed-mutations-and-two-key-secrets.md#claims-clients-and-key-custody)).
  The canonical encoding, signature checks and the fold then exist once.
- **The key away from the attack surface.** The reconciler parses images,
  runs network-facing code and drives the container runtime. The machine key
  stays in the other process.
- **One code path for a node.** A primary's own node is fed as any worker is.
  Built on 2026-12-06 ahead of the split: the primary runs the worker runtime
  for its node over a connection inside the process
  ([api.md](../engineering/api.md#the-node-of-the-primary)).

## Processes

| Process | Language | Role |
|---|---|---|
| Wrapper | Go | The systemd unit. Creates the socketpair, starts the children and restarts a child that exits. Holds no logic |
| Core | Go, later possibly Rust | State, keys, the connection to the primary, and the data component |
| Reconciler | Go | The machine: containers, networking, volumes, collection |

The wrapper exists because two systemd units cannot share a socketpair.

At first the three are subcommands of the one release binary. The wrapper,
the core and the reconciler of a node are always from the same release, so a
version mismatch on the pipe is a bug.

## Ownership

| Core | Reconciler |
|---|---|
| The connection to the primary or a distributor, and the node's TLS identity | containerd, runc, images, Nix builds |
| The machine key, and the space keys wrapped to it once two-key secrets exist | netns, veth, nftables, WireGuard, routes |
| Verification of the stream, once a node verifies | Volumes, issued TLS files, mounted assets |
| The state and the pruned projection, persisted for running without the primary (the worker database: `projection_tree`, `local_kv`) | ACME challenge answers and certificate orders |
| Decryption of the secrets that assigned instances pin | Observing actual state and producing statuses |
| Signing the node's reports and sending them | Collecting container logs and metrics into the WAL |
| The data component (see [Logs and metrics](#logs-and-metrics)) | Running `opendeploy-net`, which stays a deployment |

Since the first step the node code is in two packages,
`backend/app/secondary/core` and `backend/app/secondary/reconciler`, wired by
`backend/app/secondary`. The core holds the cluster session, the fetches of
secrets, plain values, issued TLS, assets and GitHub credentials, the chunk
archive and the log and metrics query handlers.

## The contract

The core pushes state. The reconciler converges and reports. Neither side
calls the other for a result.

| Direction | Message | Content |
|---|---|---|
| Core → reconciler | `DesiredState` | The block, the projection as a snapshot or a delta, and the plaintext inputs of the assigned instances (secrets, plain values, issued TLS, credentials) |
| Reconciler → core | `Status` | Instance statuses, the applied network block, ACME reports, volume usage |

- After either process starts, the core sends a snapshot. Deltas follow.
- The core signs a status as a node report and sends it on the write
  connection. The applied network block feeds the route barrier.
- The reconciler keeps no desired state of its own across a restart. It
  holds what the core last sent and what it observes on the machine.

The reconciler as a driver that the core calls ("create container X") was
set aside. Each call then returns a domain outcome, so every call site
handles errors, retries and timeouts. The reconcile loops (rollover, the
runner state machine, preparers, the volume sweep) would move into the core,
and the reconciler would still hold long-lived state: containerd clients,
event watches, log pipes, netlink subscriptions.

### Two kinds of failure

| Kind | Examples | Handling |
|---|---|---|
| A failure of the interface | A broken pipe, a malformed frame, an unknown message | Panic. The wrapper restarts the process |
| A domain outcome | An image pull fails, a port is in use, a container exits, an order fails | A field of a `Status`, or of an answer. Never an error of the interface |

A message is state, not a request, so no function on either side of the pipe
returns an error.

### Requests and answers

Log queries and metrics queries from the primary are requests with an
answer. The core receives them on its connection and hands them to the data
component. The answer carries its own result ("query failed: …"), which is a
domain outcome. An exec into a container, if one is added, is a stream of the
same kind.

## Restarts

- **The reconciler exits.** The wrapper restarts it. The core sends a
  snapshot. The reconciler adopts the running containers, which survive in
  containerd's shims, and converges.
- **The core exits.** The wrapper restarts it. The reconciler keeps running
  the last desired state. The loss of the core is never read as an empty
  desired state: desired state changes only with a snapshot or a delta. This
  is the rule a node follows for certificates today (see "A node without the
  primary" in [ACME certificates](../engineering/networking.md#acme-certificates))
  applied to the core.
- Killing both on any exit is acceptable at first. Restarting the process
  that exited costs nothing more, because both sides start from a snapshot.

## Logs and metrics

The data component owns log and metrics storage, roll-up, sealing,
retention, queries and the archive (`log-storage.md`, `metrics.md`,
`chunk-archive.md`).

### Collection and storage

Collection depends on the container runtime. Container output arrives
through containerd's FIFOs, and the cgroup sampler is keyed by the runner's
registry of runs. The reconciler collects and appends to the WAL. The data
component reads the WAL and owns everything after it.

The boundary is the WAL format on disk. Nothing crosses the pipe for it.

The data component reports sealed files to the core, which signs and sends
the chunk records. For an upload the core obtains the presigned URL and the
data component sends the file to the bucket.

### In the core process or a process of its own

The user's position is a component inside the core process, independent of
the rest of the core, on its own threads, and moved to its own process later
if needed. The core owns the connection to the primary, which every query and
chunk record passes through, so this is the simplest form.

The case for a process of its own, recorded and not adopted:

- Logs are workload output and are controlled by whoever controls a
  workload. The shredder and the query engine parse them. In the core
  process, a flaw in that parsing reaches the machine key.
- Under the panic rule, a fault in a query, or a scan that exhausts memory,
  restarts the core and drops the node's connection.
- The wrapper supervises a third child at no cost.

The component is kept independent so that the move is a change of transport:
it is reached only through the WAL, a query interface and the chunk reports.

## Secrets and the machine key

The reconciler sees the plaintext of the secrets its containers use. It does
not see the machine key or a space key.

Both processes run as root. The separation protects the key against a flaw
in the reconciler. It does not protect it against an attacker with root in
the reconciler, which can read the core's memory. That needs the core under
another uid, capabilities such as `CAP_SYS_PTRACE` dropped from the
reconciler, or the key sealed in the TPM and unsealed by the core alone.

## A primary that is also a worker

A primary is a core that also accepts writes. Its node runs a reconciler fed
through the same pipe with the same `DesiredState` as any worker. The code
paths for a primary that runs workloads go away.

## Steps

1. Define `DesiredState`, `Status` and the query streams as protobuf in
   `api-contract/`. Built on 2026-12-07 for `DesiredState` and the statuses
   (`ReconcilerStatus`); the query streams are not defined.
2. Divide the node code into a core package and a reconciler package that
   communicate only through those messages, over channels in one process.
3. Run them as subcommands of the release binary under the wrapper, over a
   socketpair. Only the transport changes.
4. Feed the primary's own node through the same contract. The node is a
   worker's runtime since 2026-12-06, so this step is what the split does
   to every node.
5. Later, replace the core subcommand with a Rust binary. The reconciler is
   unchanged.

## The first step

Planned on 2026-12-06 as step 2 of [Steps](#steps), narrowed to the
projection and the statuses, and built on 2026-12-07. Both parts are Go in
one process, and no message crosses a wire.

| Package | Holds |
|---|---|
| `datamodel/reconciliator_contract/`, `api-contract/model_node_contract.proto` | The messages that cross: `DesiredState` and `ReconcilerStatus`, generated into `apigen` |
| `app/secondary/core` | `secondary.db`, the session, the `Follower`, the stored tree, the statuses and their sender, enrolment, certificate renewal, the fetches of the runtime inputs and their sealed copies (`core/localinputs`), eviction of what the core holds, and the data component |
| `app/secondary/reconciler` | The instances of the desired state in memory, the operator, the runners, the network, the netproxy files, the ACME orders, the volume sweeper, the collectors, the facts of the node, and eviction of the machine |
| `app/secondary` | The wiring: `Run` for a worker, `RunLocal` for the node of a primary |

`app/secondary/boundary_test.go` keeps the core free of `lib/engine`,
`lib/network`, `lib/netaudit`, `lib/wgkey`, `lib/nodecapacity` and
`app/netproxy`, and the reconciler free of the core, the worker database,
`lib/projection`, the data component and the clients of the primary's APIs.

### The contract as built

The contract is values the core derives from the tree, not the tree. The
messages are defined in `datamodel/reconciliator_contract/contract.dm` and
`api-contract/model_node_contract.proto`, and generated into `apigen` like
every other message. The two parts hand each other the Go values; the
encoding is used by no transport yet, and a test checks that the desired
state of a snapshot encodes and decodes to itself.

`reconciler.Apply(apigen.DesiredState)` is the one way in. It returns no
error. A desired state carries:

| Field | Content |
|---|---|
| `block_seq`, `snapshot` | The block of the frame, and whether it is a snapshot |
| `stored` | A snapshot the core read from its stored tree, not from the primary |
| `node_id`, `prefix` | Set on a snapshot, the prefix as the bytes the tree holds. The reconciler takes them from its first |
| `instances` | The instances the frame changed (`InstanceState`), each with the latest status the core holds of it |
| `live` | The live deployments and volumes (`NodeDeployments`, the leaf type of the tree), when the frame changed them |
| `net` | The network (`NodeNet`), when the frame changed it and it reads |
| `acme` | The attempts the node holds (`DesiredAcme`, the leaf type `NodeAcmeAttempt` for each), when the frame changed them, and whether a session delivered them |
| `session_ended` | The session ended |
| `nix_store_resets` | The Nix store resets the primary sent |
| `evicted` | The node was evicted |

`NodeNet` is the network the core read from the tree (`projection.ReadNet`),
checked there: the WireGuard port of the node, its peers (`NodeNetPeer`,
with an underlay address as an `IpAddress`), the routes to the prefixes
other nodes host (`NodeNetRoute`), the policy rules (`NetPolicyRule`, the
leaf type), the ingress publish set (`NodeNetPublish`) and the DNS catalogue
(`ProjectionDnsService`, the leaf type). It replaced `projection.Net`, which
held the kernel intent of `lib/network`. The reconciler turns it into that
intent (`network.RemoteOf`) with the id of the node from its first snapshot;
`netmapstate` holds it for `netproxy`.

`Report(apigen.ReconcilerStatus)`, a function the wiring hands the
reconciler, is the one way back. A status is a union of:

| Case | Content |
|---|---|
| `instance` | The latest status of an instance (`InstanceStatus`). The core numbers it, stores it and states it |
| `net` | The block whose network the reconciler applied, or the error of applying it (`NetApplied`) |
| `node` | What the node states of itself (`NodeFacts`): the underlay address once the route to the primary resolves, the WireGuard key, the host addresses or that they could not be listed, the runtime versions, and the architecture and the capacity of the machine once read |

The core composes the `NetMapStatus` it sends from the block it stored and
the block the reconciler applied. A network that does not read is the core's
to report, and the reconciler is handed no network for that frame.

The architecture and the capacity are read by the reconciler
(`reconciler.Observer` over `lib/nodecapacity`) every 10 minutes, and on
each observe until a read succeeds. A read that fails is logged and the
reconciler keeps what it last read. The core states them in the request for
enrolment and in the report, and states what the state holds when the
reconciler has read none ([The capacity of a node](../engineering/api.md#the-capacity-of-a-node)).

### What a start does

- The reconciler reports the facts of the node at once and whenever a poll
  sees a change. It does nothing else until its first snapshot: no
  container is adopted or stopped, no route is programmed, no netproxy file
  is written.
- The core waits for the first facts, then connects. A hello states the
  facts, and the core states the hello again when they change.
- The first snapshot is the primary's, or, if none arrived after 15 seconds,
  the one the core reads from its stored tree. A stored snapshot gives no live
  deployments, so the volume sweep waits for the primary, and its attempts
  run no ACME order.
- With the first snapshot the reconciler sets the prefix and starts its loops
  in this order: the ACME node, the certificate fetch, the netproxy writer,
  the network audit, Nix maintenance, the metric samplers, retention, the
  volume sweep, the sweep of foreign containers, and the operator.
- A worker that enrols stores its node id with its certificate and takes its
  first projection from its first session. `GET /v1/cluster/projection` is
  removed.

### State on each side

The core owns `secondary.db` whole: the stored tree (`projection_tree`,
`local_kv` with the node id), the statuses with their versions, and the
runtime inputs sealed under the machine key. The worker database is format 5:
the instance cache table is gone, and an open of format 4 takes the node id
from it once (a later release removes that conversion). The runtime inputs
stay behind an interface the core provides while they are still fetched.

The data component is part of the core for now: the log manager, the metric
store, compaction, the queries and the chunk archiver. It keeps its own files
(`logdb`, the metric manifests). Collection is the reconciler's: container
output, the cgroup sampler, the volume walk and the node sampler append to
the WAL. The log manager takes the instances from the core's view of the
desired state (`logmanager.Manager.Align`).

The reconciler holds no database. Its state is:

- in memory: the instances of the desired state with their statuses, and
  live handles (containerd clients, runners, netlink, log pipes);
- on the machine: what it observes or rebuilds there (containers, netns,
  nftables, WireGuard, volumes, the asset, Nix and release caches, the
  netproxy files);
- keys of its own: the WireGuard key (`wgkey`) and the ACME account key. Its
  public WireGuard key goes to the core as a status;
- one thing it cannot observe: the last status of each instance. A runner
  re-attaches to the container its restart count names
  (`containerRunner.currentRunNumber`). The core sends the latest status of
  each instance in each desired state, and the reconciler takes it for an
  instance that holds none. Finding the latest container of a family in
  containerd would remove this, and is left for later.

The reconciler writes the files of `opendeploy-net`: `netstate.pb` (DNS,
ingress routes, ACME challenge answers) and `certbundle.pb` (certificates
with their keys), with `netproxy.NetStateWriter` reading the reconciler's
instances and network. The routes and WireGuard peers are programmed
directly and are no file.

Behind an interface the core provides until a later step: the runtime inputs
(fetched, not pushed), the ACME reports (written over the session), the
GitHub credentials, and the metric stores the samplers write to.

### Chosen while building

Chosen by the assistant on 2026-12-07 and not confirmed by the user:

- `Apply` is a synchronous call, and `Report` a synchronous function. The
  reconciler calls `Report` for an instance under the lock of its instances,
  so the statuses of an instance reach the core in the order written. The
  core stores a status and wakes the sender of the session, which states it.
- The netproxy deployment id is read by the reconciler from the instances of
  a snapshot (`internaldeploy.IsNetproxyConfig`). It is no field of the
  desired state.
- The prefix of a snapshot is read from the stored tree by the core
  (`projection.ClusterPrefix`). A network under another prefix is refused by
  the reconciler, which reports the error as the status of that block.
- The facts are observed by the reconciler every 30 seconds, every 2 while
  the route to the primary does not resolve. A machine that enrols reads them
  through `reconciler.Observer` before a reconciler runs. An unresolved
  underlay is a connection error, tried again with backoff.
- The Nix store resets that arrive before the first snapshot are applied with
  it.
- An eviction: the reconciler finalizes every instance, waits up to 60
  seconds for the containers to stop, removes every container, and deletes
  the WireGuard key, the ACME account key, the netproxy files and the issued
  TLS root. The core writes the evicted marker and deletes the database, the
  machine key and the cluster certificate.
- The seed of the primary's node holds statuses alone: the reconciler takes
  the instances from the first snapshot.
- The cluster protocol stays 21. Nothing on the wire changed but the removed
  projection read.
- The contract messages reuse the leaf types of the tree where they match
  (`NodeDeployments`, `NodeAcmeAttempt`, `NetPolicyRule`,
  `ProjectionDnsService`, `InstanceStatus`, `NixStoreResetItem`) and define
  their own for the network, whose peers and routes the tree holds in
  another shape. The prefix crosses as bytes, as the tree holds it.
- `NodeFacts.underlay_address` is absent until the route resolves, in place
  of an empty string. The core refuses to connect without it.
- The capacity is read every 10 minutes, with the facts that are polled
  every 30 seconds. The user preferred one simple cadence between 5 and 30
  minutes.

## Rust later

- The core is a candidate for Rust: the fold, the canonical encoding,
  signatures, verification and the projection. A verifier node is the core in
  small and can be the first Rust part (see
  [Verifier nodes](user-signed-mutations-and-two-key-secrets.md#verifier-nodes)).
- The data component is a candidate for Rust. arrow-rs, parquet and
  DataFusion cover what the Go code builds by hand.
- The reconciler stays in Go, where containerd, netlink and nftables have
  their maintained libraries.
- No call crosses a language boundary inside a process. The boundaries are
  the pipe and the WAL.
- The primary's engine in Rust is the last step, if taken. A primary is then
  a verifier that also accepts writes.

## Open questions

- Answered on 2026-12-06: the core sends what the `Follower` derives, not
  the frames ([The first step](#the-first-step)).
- The runtime inputs, the ACME reports and the GitHub credentials are still
  reached by the reconciler through interfaces the core provides. Which goes
  through the contract first?
- How are the wrapper and its children upgraded? The `opendeploy`
  self-deployment replaces the release binary today. A new wrapper needs a
  restart of the systemd unit.
- How does an asset reach the reconciler? Proposed: the core fetches it into
  the asset root and sends its path in `DesiredState`.
- Does the reconciler hold the ACME account key, or does the core sign for
  it? The account key is node-local and is not the machine key.
- Is a `Status` the latest state only, with nothing buffered while the core
  is down? Statuses are state, so the latest is enough.
- The data component in the core process or its own process (see
  [In the core process or a process of its own](#in-the-core-process-or-a-process-of-its-own)).
