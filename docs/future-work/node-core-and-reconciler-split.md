# Node core and reconciler split

A planning note from a discussion on 2026-12-03. Nothing in it is built. A
node is split into a state core, which holds the state, the keys and the
connection to the primary, and a reconciler, which programs the machine
towards the state the core gives it. The first steps keep every part in Go.
A core in Rust is a later possibility.

## Status

Not built and not scheduled. The table states what was agreed in the
discussion. A row marked Proposed was put forward here and not confirmed.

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

The node-side code that moves to the core is in `backend/app/secondary`
today: the cluster session, the fetches of secrets, plain values, issued TLS,
assets and GitHub credentials, the chunk archive and the log and metrics
query handlers.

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
   `api-contract/`.
2. Divide the node code into a core package and a reconciler package that
   communicate only through those messages, over channels in one process.
3. Run them as subcommands of the release binary under the wrapper, over a
   socketpair. Only the transport changes.
4. Feed the primary's own node through the same contract.
5. Later, replace the core subcommand with a Rust binary. The reconciler is
   unchanged.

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

- Is the projection sent to the reconciler as the projection frames of
  today, with the reconciler running the `Follower`, or does the core send
  what the `Follower` derives (instances, live deployments, the network map)?
  The frames reuse a contract that exists.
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
