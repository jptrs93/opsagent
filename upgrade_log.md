# Upgrade log

Notes for operators upgrading a cluster, newest release first. Each entry
covers what changes on disk and on the wire, what to check before upgrading,
and what to expect during and after the rollout.

## v0.0.654 (released 2026-12-14)

The storage formats of the primary and of a node and the cluster protocol
are unchanged.

### What changes

- **A stop that arrives while the agent starts stops the container.** At
  its start the agent looks for the container each instance left running.
  A stop of the instance that arrived before the container was found sent
  no signal, and the agent reported the instance stopped while its
  container kept running without its network. The stop now waits until
  the container is found, and stops it.
- **A container listing that fails at agent start is asked again.** The
  agent asks containerd every 5 seconds until it answers, with a warning
  in its log each time. Up to v0.0.653 a failed listing was read as an
  instance with no container, and the agent started the instance again.
- **A Nix build reports its image ready before the store is measured.**
  The walk of the store and the garbage collection above the size cap run
  afterwards, so a deployment starts without waiting for them. The next
  build of the same repository waits for them, as before.
- **The store size is in the agent's log.** The lines for the size of the
  store, its number of paths and a garbage collection are no longer in the
  build output. They are in the log of the agent of the node, under the
  `NixStore` tag, with the time the walk took.

### Also since v0.0.651

v0.0.652 and v0.0.653 have no entry of their own.

- **A deployment name is unique in its space** (v0.0.652), where it was
  unique among the deployments of one node in a space. Before upgrading
  from v0.0.651 or earlier, check each space for a name that more than one
  deployment holds, stopped deployments included, and rename one of them
  ([Deployment identification](docs/product/deployments.md#deployment-identification)).
- **A node changes its WireGuard device by the difference alone**
  (v0.0.652). A peer that stays keeps its session keys and the endpoint
  the kernel learned.
- **`golang.org/x/net` v0.64.0 and `golang.org/x/crypto` v0.60.0**
  (v0.0.653), for GO-2026-7051.

### What to expect

- While containerd does not answer at agent start, an instance of the
  node keeps the status it had and a stop of it waits. Nothing bounds
  that wait.

### Not checked

- The end to end suite on the VMs was not run on this release.
- The stop during agent start is covered by unit tests with a stand-in
  for containerd, not on a node with containerd.
- The measurement after a build was not run on a node with a Nix build.

## v0.0.651 (released 2026-12-09)

The storage format of the primary stays 7. An open of the primary adds one
column to its database and removes one, and a release up to v0.0.650 does
not start on that database afterwards. The storage format of a node and the
cluster protocol are unchanged.

### What changes

- **A chunk record of a node is checked before it is written.** The
  primary refuses a listing that holds a chunk with a size or a row count
  above 2^40, a deployment id above 31 bits, an inverted time range or a
  hash that is not 32 bytes, with `invalid_chunk_sync`. Up to v0.0.650 a
  record with a size of 2^63 or more, or records whose sizes sum past the
  range of an integer, stopped the process of the primary (RR-38 of the
  security review of 9 December).
- **One request lists at most 10,000 chunks.** A node sends about 2,000 in
  a request and never splits a day, so a node that seals more than 10,000
  files in one day has its listing refused. Nothing bounds the records of
  one node over many requests.
- **The archive status cannot overflow.** A sum of sizes past the range of
  an integer reads as the largest integer.
- **A final instance states how it ended.** `Instance.ending` is
  `CONFIRMED` when the node reported that the runner stopped,
  `NEVER_PLACED` for an instance that was pending and never ran, and
  `NODE_EVICTED` when the node was evicted before it reported a stop. An
  instance that was final before this release states `CONFIRMED`.
- **A final instance is not in the view state.** The state the Web UI
  follows holds the instances that are not final. The row of a stopped
  deployment shows no version, restart count or prepare state. The
  inspector of the deployment shows them under *Last instances*, which it
  reads from the history of the deployment when it opens.
- **The file a node writes for its proxy is named `WorkerLocalNetState`**
  in the API contract, where it was `NetState`. Its bytes are the same.

### What changes on disk

- The primary adds `scheduled_instances.ending` when it opens its
  database, and states `CONFIRMED` on every final instance.
- The primary removes `scheduled_instances.in_view` and its index, and
  takes out of the view state each version that a final instance alone
  held there.
- Nothing changes on a node.

### Before upgrading

- **Take a copy of the primary's database, or check that the backup of the
  write log is current.** v0.0.650 does not start on a database that this
  release opened, so the way back is a copy or a restore from the blocks.

### Not checked

- The end to end suite on the VMs was not run on this release. The unit
  suites of the backend and the frontend pass.
- The open was not run on a copy of a live database.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade*.

## v0.0.650

The Web UI alone changes. The storage formats and the cluster protocol are
unchanged, and nothing on disk changes.

### What changes

- **The editor of a node profile has the type of the deployment editor:**
  the same font size and line height.
- **The summary of the State page stays in view.** The rows, the part that
  is reconciling and the count of tables with rows moved from the top of
  the chart to the toolbar above it, beside the scale, which does not
  scroll.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade*. The Web UI is
  that of the primary, so it changes when the primary is upgraded.

## v0.0.649 (released 2026-12-08)

The Web UI alone changes. The storage formats and the cluster protocol are
unchanged, and nothing on disk changes.

### What changes

- **A node profile is edited in a tab.** *Add profile* and Edit open the code
  of a profile as a closable tab of the Nodes page, as the Deployments page
  does for a deployment. A tab with changed code asks before it closes.
- **The nodes table has a Proxy column** beside the Agent column. Each shows
  its own failure in red.
- **The button of an upgrade reads *Upgrade*,** where it read *Upgrade
  software*, and its overlay is titled *Upgrade the OpenDeploy version of
  the nodes*.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade*. The Web UI is
  that of the primary, so it changes when the primary is upgraded.

## v0.0.648 (released 2026-12-08)

The storage formats and the cluster protocol are unchanged, and nothing on
disk changes.

### What changes

- **The SSH section of a node profile lists groups.** A group is a list of
  accounts and the keys they accept, where an item was one account. An
  account that several groups list accepts the keys of each. A profile of an
  earlier release reads as one group for each account and is not rewritten.
- **A node profile has a sudo section.** `sudo { passwordless_users = [...] }`
  gives the accounts it lists passwordless sudo, through
  `/etc/sudoers.d/zz-opendeploy`. The section adds a rule and removes none.
  A node checks the file with `visudo` before sudo reads it, and states a
  failure of this section apart from one of the SSH section. It does not
  check that another file of the machine sets no rule after it.
- **A node profile is edited as code.** The Profiles tab of the Nodes page
  shows a profile as HCL, with a key as the line of a `.pub` file, and marks
  each problem in the code. The form is gone.
- **The account a profile lists that a machine does not have** is stated for
  both sections in one list.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade software*.
- **Upgrade every node before a profile gets a group of two accounts.** An
  agent of v0.0.647 reads the last account of a group alone and removes the
  keys file of the others, which in `EXACT` mode, or on a machine whose own
  key files were removed, locks those accounts out. Nothing refuses such a
  write while a node runs the earlier release.

## v0.0.647 (released 2026-12-08)

The storage format of the primary stays 7 and that of a node stays 5. An
open adds columns to both. The cluster protocol is unchanged.

### What changes

- **A deployment states the resources of its container.** The runtime of a
  deployment takes a `resources` block with `memory_bytes`, `cpu_millis`,
  `cpu_limit_millis` and `nvidia_gpus`, in the editor and in HCL.
  - `memory_bytes` is a reservation and a limit in one. A container that
    passes it is killed and its run reads `OOM_KILLED`.
  - `cpu_millis` is a share under contention, and `cpu_limit_millis` is a
    hard limit.
  - `nvidia_gpus` is a count of whole GPUs. A deployment that states one
    states the `RECREATE` strategy.
- **A write is refused only against the whole of a node.** A deployment
  that states more memory, CPU or GPUs than its node has in total is
  refused, and so is one that states resources on a node that has reported
  no capacity.
- **An instance that does not fit waits.** When the node has the capacity
  in total and not free, the instance is `PENDING` with the resource it
  waits for, and runs once the node has room. The Deployments page shows
  *Waiting for memory*, *CPU* or *a GPU*. The memory a node can give is
  its total less a reserve of 5%, at least 500 MiB and at most 8 GiB.
- **Every container runs in a new place in the cgroup tree.** A container
  that states `cpu` and the proxy stand under `/sys/fs/cgroup/opendeploy`,
  and every other container and every Nix build under
  `/sys/fs/cgroup/opendeploy/best_effort`. A container that runs when its
  node is upgraded keeps its cgroup until its next start.
- **The order of OOM kills changes for every deployment.** When a node runs
  out of memory the kernel kills a container that states no memory or a Nix
  build first, then a container that states memory, then the proxy, and the
  agent last. A kill takes the whole container (`memory.oom.group`), and
  its run reads `NODE_OUT_OF_MEMORY`. A container takes its place in this
  order at its next start.
- **A GPU is given to a container by CDI.** The node needs the NVIDIA
  driver and the NVIDIA Container Toolkit 1.20.1 or later. OpenDeploy
  installs neither. A run that cannot be given its GPU reads
  `DEVICE_UNAVAILABLE` and is retried. No container has been given a GPU on
  a machine with one before this release: the path is covered by unit
  tests alone.
- **A node states the NVIDIA software it finds.** The inspector of a node
  shows the version of the driver and of the toolkit, for information. It
  reads them at the start of the agent and every ten minutes.
- **The inspector of a node shows what is reserved** of its memory, CPU and
  GPUs.
- **A fresh install refuses a machine without cgroup v2.** An upgrade does
  not check.

### What changes on disk

- The primary adds `scheduled_instances.pending_resource` and
  `runner_devices` to `scheduled_instance_status` and its history when it
  opens its database.
- A node adds `runner_devices` to `scheduled_instance_status` in
  `secondary.db`.

### Before upgrading

- **Check that every node uses cgroup v2.** `stat -fc %T /sys/fs/cgroup`
  prints `cgroup2fs` on such a node. On a node with cgroup v1 no container
  is expected to start on this release. That case was not run.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade software*.
- State no resources on a deployment until its node runs this release. A
  node of an earlier release sets no limit and gives no GPU, while the
  primary counts what the deployment reserves.

## v0.0.646 (released 2026-12-07)

Nothing on disk changes its form and the cluster protocol is unchanged.

### What changes

- **A node invite is sent to a viewer who may make one.** A viewer needs
  `node:view` and `node:create` to be sent the node invites, which hold
  the keys of their links. A viewer with `node:view` alone still sees the
  nodes and the requests that wait under Nodes › Enrollments, and the list
  of node invites is empty for it.
- **A node stores the status the primary holds of it.** A node states the
  status of its reconciliation when it changed, and no longer once for
  each session. The log of the primary no longer holds `refused a write of
  1 mutations of group 16` for each worker after the primary starts. A
  node writes the `local_kv` key `node_status_held` in `secondary.db`,
  which an earlier release does not read.

- **The web UI.** The Policies page is the Network policies page, with
  no Secrets tab and no search, and a policy is added and edited in a
  dialog. The Invites tab of Users & access and the Enrollments tab of
  Nodes have the layout of the Agent sessions tab, with *Copy link*,
  *Copy command* and *Revoke* as text in the row. The primary buttons are
  tinted and no longer solid blue. The tables of users, grants, grant
  templates and service accounts are denser. State is above Settings in
  the sidebar, the State page draws one list of every entity table with
  no split by stream and no hidden tables, the restore command on the
  Settings page is always shown, the space filter of the Deployments page
  does not list `_system`, and the deployment menu of the Logs page is
  wider.

### Rollout

- Workers first, the primary last, from Nodes › *Upgrade software*.
- The first session of each node on this release states its status once,
  which the primary may refuse as unchanged. Later sessions do not.

## v0.0.645 (released 2026-12-07)

This release requires v0.0.644: the primary and every node start v0.0.644,
and every node holds a session with the primary on v0.0.644, before any of
them starts this release.

### What changed

- **The conversions of v0.0.644 are removed.** This release converts no
  database. A primary whose database is below format 7 stops at start and
  names v0.0.644, and so does a node whose database is below format 5.
  Gone with them are the other steps v0.0.644 made once for a cluster of
  an earlier release: the root key moved from its keyslot into a
  `RootKey`, the database of the primary's node made from the primary's
  tables, the size of the log measured when the database held none, the
  proxy container of an earlier release removed from a node, and the
  `resolv.conf` of an adopted container written again
  ([api.md](docs/engineering/api.md#required-release-v00644)).
- **A restored primary starts its node with an empty database.** The
  node of a primary made by `install primary --restore-blocks` holds no
  status, and numbers its statuses on from the versions the log holds, as
  a worker with a replaced database does.
- **Every link holds its key in the clear and can be copied again.** A
  user invite, a recovery link, a node invite and an agent link each hold
  the key of their link as a plain field (`link_key`), where they held the
  SHA-256 of a secret. Whoever is sent a link reads it again from the page
  that lists it: *Copy prompt* and *Copy link* in the row of an agent link
  on Sessions, a copy button in the row of an invite and of a recovery
  link on Users › Invites, and buttons for the install command and the
  link in the row of a node invite on Nodes › Enrollments. The database,
  the write log and its backup now hold every open link. What a link gives
  is unchanged: each use still waits for an approval
  ([auth.md](docs/engineering/auth.md#link-keys), AP-4).
- **Every link made before this release is revoked.** At its first start
  the primary revokes each invite and each recovery that holds no key and
  is not revoked, in one block it authors. Such a link could not be
  followed any more, since a hash is not a key. The users, nodes and
  sessions the links made are not changed. Make the links again after the
  upgrade.
- **An invite always states a limit.** A user invite, a node invite and an
  agent link each allow 1 to 1,000 uses, and each form starts at 1,000. An
  invite with no limit can no longer be made. A new agent link expires in
  90 days unless the form says otherwise; it was 7 days. The sessions
  table has a heading of its own under the links.
- **`POST /v1/user-invites/create` requires `max_uses`**, from 1 to 1,000.
  It was optional.

### Before upgrading

- The primary and every node must be on v0.0.644 and connected. On Nodes,
  each member shows its agent at v0.0.644 and its proxy as running. A node
  states that only after a session with the primary on v0.0.644, which is
  when it removes the proxy container of the earlier release and adopts its
  containers.
- On each node, check that no proxy container of v0.0.643 is left: the log
  of the agent of v0.0.644 holds `removed the proxy container <id> of an
  earlier release`, or the node ran no such container. This release leaves
  a running container it does not know, and the proxy of the node cannot
  take its ports while the old one holds them.
- A machine that waits to be installed with a node invite, a person who
  was sent an invite or a recovery link, and an agent that holds an agent
  link all need a new link after the upgrade. A machine that already asked
  to join and waits under Pending requests is not affected.
- The files `primary.db.pre-format-3` to `primary.db.pre-format-7` beside
  the database are copies no release reads. Delete them once the cluster
  is known to be good.

### Rollout

- Workers first, the primary last. Nothing is converted and the cluster
  protocol is unchanged, so the agents are upgraded from Nodes › *Upgrade
  software*.
- The log of the primary holds `revoked <n> links of a release up to
  v0.0.644, which hold no key` once, at its first start, when the cluster
  held such a link.

## v0.0.644 (released 2026-12-07)

v0.0.644 is a required release. Every cluster starts it once before it
starts a later release: the release after it holds no conversion and none
of the steps below that v0.0.644 makes once for a cluster of an earlier
release. A cluster is done with v0.0.644 when all of these hold:

- The primary has started on v0.0.644 and logged `database converted from
  format 6 to format 7`. The same start moves the root key into a `RootKey`
  and makes the database of the primary's node.
- Every worker has started on v0.0.644, which converts its `secondary.db`.
  A worker that was offline during the rollout starts v0.0.644 before a
  later release: its database is refused otherwise.
- Every node has held a session with the primary on v0.0.644. It then
  removes the proxy container of the earlier release, logs `removed the
  proxy container <id> of an earlier release`, runs its proxy as instance
  1 and shows it as running on Nodes.

v0.0.644 requires v0.0.641, and v0.0.642 for a cluster that ran Litestream
(see the entries below).

### What changed

- **A node is a core and a reconciler.** The agent of every node, the
  primary's own included, runs two parts in one process: a core that holds
  `secondary.db`, the session with the primary and the storage of logs and
  metrics, and a reconciler that runs the containers, the network and the
  files of the proxy.
- **The agent and the proxy are the software of a node, not deployments.**
  The system deployments `opendeploy` and `opendeploy-net` are gone, and no
  deployment is in space 0. A node states the release it is to run of its
  agent and of its proxy, each with the SHA-256 of the release binary for
  its architecture (`Node.software`), and reports the release of the agent
  that runs (`reported.agent`). The node checks the hash of the binary
  before it installs it.
- **A node states how it stands against what it is told.** Once its agent,
  its proxy and its profile each have an outcome, a node states a status
  (`NodeReportedStatus`) that names the version of the node it is of, a
  failure for each part that failed, the status of its proxy, the profile it
  applied and the versions of its runtimes. What the primary observes of a
  node, its connection, is a status of its own (`NodeObservedStatus`). The
  history of the statuses of a node is kept by the conversion as observed
  statuses, without the versions of the runtimes, which a node states again
  in its first status after the upgrade. The Nodes page shows both in an Agent column and in the
  inspector, and *Upgrade software* upgrades the nodes one at a time,
  workers first and the primary last. The Deployments page has no row for
  them. The logs of the agent and of the proxy are read on the Logs page as
  `opendeploy-agent` and `opendeploy-proxy` of a node, and the proxy's
  metrics on the Metrics page; both need `view_logs` on the node.
- **Service accounts.** A deployment can run as a service account
  (`spec.service_account`), and its containers then call the API of the
  primary with the grants of that account. A cluster admin makes accounts
  and their grants on Users & access › Service accounts, and a deployment
  that runs as an account can be written only with `run_as` on it. A
  container obtains a session from its node over a Unix socket at
  `OPENDEPLOY_SESSION_SOCK_PATH` ([deployments.md](docs/product/deployments.md#running-as-a-service-account)).
  Nothing changes for a cluster that makes no account. The tables
  `service_accounts` and `instance_sessions` are added when the database is
  opened, with no format step, and every node gains the directory
  `<data dir>/instance-sessions`.
- **The root key is an entity of its own.** A root key is recorded as a
  `RootKey` (entity type 35, the table `root_keys`): the secrets master key
  wrapped under a key derived from the root key, with the time it was
  revoked. Until now it was a keyslot of the secrets store. At its first
  start the primary moves the root key of the cluster into a `RootKey`
  with the same wrap, in one write of its own node, with no format step.
  The root key the operators hold keeps working and nothing is asked of
  them. A rotation creates a `RootKey` and revokes the one before it. A
  revoked `RootKey` stays as a record and keeps its wrap, and the primary
  refuses its key in the root key requests, in the unlock and in a
  restore. A write made with a root key names the `RootKey` as its author.
- **A rejected user is kept, with the status `REJECTED`.** Rejecting a
  user who followed an invite no longer deletes the user and its sessions.
  The user stays in the state, signs in no more, and its sessions resolve
  to nobody. Its name is free for another user. The Users page lists no
  rejected user. The request `POST /v1/users/reject` is removed: a
  rejection is a write of the group of user approval (14). The log of a
  cluster keeps the deletes that earlier releases wrote.
- **A grant applies to approved users alone.** A user who followed an
  invite and was not approved, rejected or not, holds no grant. A write of
  a grant that names such a user is refused, and a grant for all users
  does not select one. The rule that a cluster keeps a cluster admin now
  asks that an approved user holds the grant. A grant an earlier release
  wrote for a user who was still waiting stays as it is until it is
  edited; the pages offered none.
- **The built-ins are written with the cluster, and not at a start.** The
  genesis block of a new cluster holds the built-in grant templates and
  the built-in grant beside the built-in node access policy. A start of
  the primary no longer compares the stored built-ins with the definitions
  of its release and writes the difference. Nothing changes for an
  existing cluster: no release since v0.0.641 changed a built-in, and the
  conversion to format 7 removes `system_everywhere`. A release that
  changes a built-in from now on brings a migration.
- **An agent asks for a session with an agent link.** A request for an
  agent session names the token of an agent session invite
  (`AgentSessionInvite`, entity type 36, the table `agent_session_invites`),
  which a user makes for itself on Sessions › Agent links: a label, an
  expiry and an optional limit of requests. The user still approves every
  request on the Sessions page. `POST /v1/agent-sessions/request-start`
  takes `{"invite": "<token>"}` and no longer `user_id`, and the
  instructions are at `/v1/agent-sessions/instructions?invite=<token>`. A
  request with a user id is refused with `401
  agent_session_invite_invalid`, and one with a link that is revoked,
  expired or used up with `410 agent_session_invite_closed`. An agent
  session records the link its request followed (`AgentSession.invite`,
  the column `agent_sessions.invite`). The table and the column come with
  the conversion to format 7, with no format step of their own.
  A link stays open for at most 366 days, and a recovery of its user
  revokes it. Nothing writes the expiry of a request or of an approval
  that was not collected: the session stays `PENDING` or `APPROVED`, a
  poll answers `REJECTED` for it and the Sessions page shows it as expired.
- **Every node runs its proxy as deployment 1 and instance 1**, with its
  addresses derived from the id of the node. In a new cluster the ids of
  deployments and of instances start at 2.
- **The node access policy `system_everywhere` is gone.** One built-in is
  left, `all_spaces_everywhere`.
- **The primary's database is storage format 7.** The conversion removes
  the system deployments from the whole write log, as if they never
  existed, and keeps every block and write number ([api.md](docs/engineering/api.md#storage-format-7)).
  Their instances, statuses and log and metrics chunk records go with them,
  and so do the built-in `system_everywhere`, every network policy that
  names a system deployment, and the system deployments named in a grant.
  A request for enrolment that had expired is restated as cancelled. This
  release is a required release: the release after it removes the
  conversion and refuses a database below format 7.
- **A block states its time once.** The primary's clock is a field of the
  block (`Block.time`, the column `blocks.time`) and no longer of the
  header of each event. The time is an input of the hash of each stream,
  so the conversion to format 7 writes the seal of every block again. The
  time an entity shows for a write does not change.
- **A block frame states its block whole.** A `BlockFrame` holds `block`
  (`block_seq`, `epoch`, `time` and the seal) in place of `block_seq` and
  `time`, and the frame of a tree holds `changes` alone: the `write_seq`
  of a stream is in the seal. An agent that reads `block_seq` or `time`
  at the top of a frame, or `write_seq` in `core` or `reported`, reads
  them under `block` (`block.block_seq`, `block.time`,
  `block.seal.core.write_seq`). The instructions an agent session is
  given state the new form.
- **The cluster protocol is 21.** A node and a primary on different
  protocols do not hold a session.
- **The reconciler waits for its first snapshot.** At agent start nothing
  on the machine is touched until the primary's first snapshot arrives:
  running containers, routes, WireGuard peers and the proxy files stay as
  the last agent left them. When the primary does not answer within 15
  seconds, the node starts from the projection it stored. At the first
  start on this release there is none (see below), and the node waits for
  the primary.
- **The worker database is format 5.** The instance cache table is gone, and
  the id of the node is held in `local_kv`. At its first start a node takes
  its id from the cached instances, deletes the statuses of the instances of
  the system deployments (the cached instances in space 0), deletes the
  projection it stored, drops the table and stamps format 5, in one
  transaction. The release after this one removes that step.
- **A new worker reads no projection at enrolment.** `GET
  /v1/cluster/projection` is removed. An accepted worker stores its node id
  with its certificate and takes its first projection from its first
  session.
- **The primary's node is seeded with statuses alone** when its
  `secondary.db` does not exist yet. Its instances come from its first
  snapshot.

### Before upgrading

- Every node must have started v0.0.641, as for v0.0.642 and v0.0.643. A
  node whose database is below format 4 stops at start and names v0.0.641.
  The primary's database must be format 6, the format of v0.0.641 to
  v0.0.643.
- The conversion to format 7 refuses a log it cannot rewrite. Each of these
  is fixed on v0.0.643 before the upgrade:
  - a deployment in space 0 other than `opendeploy` and `opendeploy-net`:
    delete it;
  - a deployment of a user that references a system deployment: remove the
    reference;
  - a grant that names system deployments alone: delete the grant, or name
    a deployment of a user in it.
  A cluster whose deployment 1 or instance 1 is not of a system deployment,
  or with a member node that holds no system deployment, cannot convert on
  this release. Nor can a log with a block whose events are of different
  times (`block <n> holds events of different times`), which no release
  wrote.
- The data directory of the primary needs free space for one more copy of
  `primary.db`.
- With Backup enabled, the primary writes the log again under `format7/`
  and deletes `format6/` once `format7/` holds the whole log. Copy
  `format6/` elsewhere first to keep a backup that v0.0.643 restores.
  A restore of this release reads `format7/` alone.

### Rollout

- Workers first, the primary last. This is the last rollout through the
  system deployments: upgrade `opendeploy` alone, and leave
  `opendeploy-net`.
- The cluster protocol changes, so a worker on this release cannot report
  its release to a v0.0.643 primary, and the group upgrade overlay of
  v0.0.643 halts after 10 minutes on the first worker. Run it once for each
  node, with Align versions off and that node alone changed: each worker,
  then the primary. Closing the overlay after the write stops its loop and
  leaves the write made.
- A worker on this release converts `secondary.db` and waits for the
  primary. Its containers and its proxy keep running, but no container that
  stops is started again until the primary follows. Upgrade the primary
  promptly after the workers.
- The primary converts its database when it starts and serves nothing until
  it is done. It copies the database to `primary.db.pre-format-7` first.
- Each node then connects and receives its software: the agent at the
  release its `opendeploy` deployment last stated, and the proxy at the
  release its `opendeploy-net` deployment last stated, with no hash. The
  node installs no release it does not hold, so the proxy is built from the
  binary the node already holds. The node removes the proxy container of
  the earlier release, starts the proxy as instance 1 at its new address,
  and rewrites the `resolv.conf` of each container it adopts. DNS and
  ingress on the node are interrupted once.
- A worker left on v0.0.643 after the primary has moved receives nothing.
  Upgrade it on the node:

  ```sh
  sudo /var/lib/opendeploy/bin/opendeploy upgrade
  ```

### After upgrading

- The primary logs `database converted from format 6 to format 7 in
  <duration>: blocks=<n>, mutations removed=<n>, system deployments=<n>,
  their instances=<n>, their chunk records=<n>, node access policies=<n>,
  network policies=<n>, node payloads rewritten=<n>, node status payloads
  rewritten=<n>, grant payloads rewritten=<n>, settings payloads
  rewritten=<n>`.
- If it stops instead, with `conversion from format 6: the database is left
  at format 6, with a copy at <path>/primary.db.pre-format-7: <reason>`,
  the database is unchanged, and v0.0.643 starts on it.
- A release before this one refuses the converted database. To go back,
  stop the primary and put `primary.db.pre-format-7` in place of
  `primary.db`. Writes made since the conversion are lost. Delete the copy
  once the cluster is known to be good.
- A node logs `applying a snapshot blockSeq=<n> instances=<m> stored=false`
  once its first session gives it a snapshot, and only then adopts its
  containers. At its first start on this release, with the primary still on
  v0.0.643, it logs `no primary snapshot after 15s and no stored projection;
  the node waits for the primary`. Later, with the primary away, it logs `no
  primary snapshot after 15s; starting from the stored projection` and
  starts from the stored tree.
- A node logs `removed the proxy container <id> of an earlier release` once
  it runs the proxy of this release.
- Open Nodes. Each node shows its agent and its proxy at the release it
  runs. Upgrade the proxies from *Upgrade software* to a release with its
  hashes, so that every node states the hash of what it runs.
- The logs of the proxy of v0.0.643 stay under the id of its removed
  deployment, which no query reaches, until retention removes them. The
  history of the system deployments is gone from the log and from
  Deployments.
- The dashboard asks a cluster admin to rotate the root key again, also in
  a cluster where a user had rotated it: the `RootKey` the upgrade made is
  authored by the primary's node. Rotate it once from Settings, or leave
  the prompt.
- An instructions URL with `?user_id=` that was given to an agent no
  longer works, and an agent that asks for a session with a user id is
  refused. Create an agent link on Sessions and give the agent its line.
  Agent sessions that are open keep working until they expire, and a
  request that waited for an approval at the upgrade can still be approved.
- A browser tab opened before the upgrade must be reloaded.

## v0.0.643 (released 2026-12-04)

v0.0.643 does not hold the removal of what Litestream left. A cluster that
ran Litestream starts v0.0.642 first (see its entry).

### What changed

- **A restore is two steps, and the installer reaches no bucket.** First
  copy the block files of the backup to the new node with any S3 tool, into
  a directory that holds `format6/` as the bucket does. Then run
  `opendeploy install primary --restore-blocks <directory>`. The Restore
  command of the Settings page shows both steps, the copy with the AWS CLI.
- **The root key is asked for at the terminal.** The restore asks for it
  with the echo off, also when it runs as `curl ... | bash`.
  `--root-key-file <file>` reads it from a file for a restore with no
  terminal. The key is no longer an argument of the command.
- **The old restore flags are removed.** `--restore-backup`, the
  `--restore-s3-*` flags and `--root-key` are not accepted. A script that
  passes them fails at the flag.
- **The removal of what Litestream left is removed.** v0.0.642 was the one
  release that held it.
- **The State page has two tabs.** Breakdown is the page as it was, and
  Replication is the Replication tab of the Nodes page, which moved here.
  The State page is shown to a cluster admin, so the backup status and the
  archive status are now shown to a cluster admin alone.
- **The size of the write log.** The Breakdown tab has a Log size card in
  place of the Backup card: the bytes of every block before compression.
  The primary keeps the size in the table `log_size` and sends it to a
  cluster admin in each block frame (`log_size_bytes`).
- **Hide minor tables.** A checkbox of the Breakdown tab, checked at first,
  leaves seven small tables out of the core tree: the cluster settings, the
  Nix store resets, the ACME issuance attempts, the invites, the recoveries
  and the two directory tables.
- **The Access policies tab of the Nodes page is named Space policies.**

### Before upgrading

- A cluster that ran Litestream (Backup enabled on v0.0.640 or earlier)
  starts v0.0.642 first, with Backup enabled, and waits for the line
  `backup deleted <n> files of Litestream` in the log of the primary. This
  release does not remove what Litestream left. A cluster that skips
  v0.0.642 still starts, and keeps the two tables, the directory beside the
  database and the `.ltx` files of the bucket until an operator removes
  them.
- The storage format and the cluster protocol are unchanged.
- A restore runbook or script that passes `--restore-backup` needs the two
  steps above.

### After upgrading

- At its first start the primary measures the write log once: it reads and
  encodes every block and writes the size to `log_size`. The start takes
  longer by the time of that read, which grows with the log.

## v0.0.642 (released 2026-12-04)

v0.0.642 requires v0.0.641: the primary and every node start v0.0.641
before they start this release.

v0.0.642 is a required release for the removal of what Litestream left.
It is the one release that holds that code. A cluster that had Backup
enabled on v0.0.640 or earlier starts its primary on v0.0.642, with Backup
enabled, and stays on it until the primary has logged `backup deleted <n>
files of Litestream`, before it starts a later release. A later release
starts without this, and leaves the tables, the directory beside the
database and the files of the bucket where they are.

### What changed

- **The conversions of v0.0.641 are removed.** This release converts no
  database. A primary or a node that did not start v0.0.641 does not start
  on it.
- **What Litestream left is removed.** The primary drops the tables
  `_litestream_seq` and `_litestream_lock` from its database and removes
  `.primary.db-litestream` and `primary.db.litestream-lock` from the data
  directory. With Backup enabled it deletes the files Litestream wrote to
  the bucket, `<backup path>/<four hex digits>/*.ltx`, once the blocks in
  `format6/` hold the whole write log. After that a restore is possible
  from the blocks alone, with v0.0.641 or later.

### Before upgrading

- The primary and every node must be on v0.0.641. A primary whose database
  is below format 6 stops at start and names v0.0.641, and so does a node
  whose database is below format 4. A primary without `machine.id` in its
  data directory stops with `reading machine.id`.
- With Backup enabled, check that the Replication tab reads in sync on
  v0.0.641. This release deletes the Litestream copy of the database from
  the bucket.

### Rollout

- Secondaries first, primary last, as for every release. Nothing is
  converted and the cluster protocol is unchanged.

### After upgrading

- With Backup enabled, the primary logs `backup deleted <n> files of
  Litestream` after its first upload.
- The primary logs `removed <path>, which Litestream left` for the
  directory and the lock file.
- `primary.db.pre-format-3` to `primary.db.pre-format-6` in the data
  directory are no longer of use and can be deleted.

## v0.0.641 (released 2026-12-04)

v0.0.641 is a required release. Every cluster starts it once, on the
primary and on every node, before it starts a later release. The release
after it removes the conversions this one runs: a primary database below
format 6, the one write of `machine.id`, and a worker database below
format 4.

### What changed

- **The backup is the write log.** With Backup enabled, the primary uploads
  the blocks of its write log to `<backup path>/format6/` every 5 seconds,
  as files named by the range of blocks they hold, and merges small files
  into larger ones. Litestream is removed, with the `opendeploy litestream`
  command. The first start on this release uploads the whole log. The
  Litestream objects under the backup path are not read, not written and
  not deleted.
- **A restore replays the log.** `opendeploy install primary
  --restore-backup true` takes the same flags. It downloads the blocks,
  checks the seal of each one, and builds the database from them. It
  restores from the blocks alone: a bucket that holds only the Litestream
  objects of an earlier release is restored with v0.0.640, followed by an
  upgrade.
- **The backup status states blocks.** The Replication tab shows the last
  block, the last block the bucket holds and the time of the last sync, and
  the State page has a Backup tile. In the `backup_status` of
  `/v1/global/event-stream`, `local_block_seq`, `remote_block_seq`,
  `last_sync_at`, `format`, `other_formats`, `files` and
  `last_compaction_at` take the place of `local_txid`, `remote_txid`,
  `last_successful_sync_at` and `wal_size_bytes`. `db_size_bytes` is the
  database file with its write-ahead log.

- **The primary's tables keep everything.** The database is storage format
  6. Every version of a deployment, every instance, every status an
  instance or a node reported and every deleted deployment stays in the
  tables. Format 5 removed them from the tables when they left the
  dashboard and read them back from the write log for the history views.
  The events and the mutations of the core stream of the write log are
  unchanged, the seal of every block is written again under a new hash
  rule, and nothing but a replay reads the log now.
- **A status is a version.** Each status an instance or a node reported has
  a version, counted from 1, which the write log states. The upgrade
  removes from the log the status reports that gave their instance no
  status in earlier releases: a report logged before its instance was
  created, and a report with an older time than the one before it.
- **The history of a deployment is read from the tables.** The history
  sidebar, Recently deleted, the run report and a node's exposure report
  show what they showed, with two differences. A run report is answered for
  any instance of a deployment, also an old instance of a deployment that
  is not deleted. A status that was written to the log before its instance
  existed is not listed (see Rollout).
- **The stream states how many elements a list holds.** A frame carries the
  versions and the instances the dashboard shows, as before, and a count of
  all the versions and all the instances of the deployment, and of the
  statuses an instance or a node had. A status is carried as a version of
  the statuses of its instance or its node: a JSON reader of
  `/v1/global/events` finds the number in the `version` of the entry, and
  the path of a status is two elements longer than on v0.0.640. The `live_versions` leaf of a
  deployment is gone. A script that reads `/v1/global/event-stream` or
  `/v1/global/events` must skip a leaf kind it does not know (`list`).
- **A cluster admin sees how much the cluster holds.** The State page, last
  in the Cluster group of the sidebar, shows the last block, the last event
  of each stream and a bar for each kind of entity, split into what is
  reconciling, history, unreferenced, finalised, evicted or deleted. The
  stream sends a cluster admin a count for each entity type (`counts` at
  the root of each tree, a leaf whose kind follows the type, such as
  `deployment_counts`) and a block frame for every block, also one with no
  change. A count states how many entities of the type were ever written
  and how many a delete removed from the tables. The upgrade counts the
  removed ones from the log. A script that reads the stream as a cluster admin receives
  more messages than on v0.0.640 and must skip a leaf kind it does not
  know.
- **A message of the stream holds a block frame.** `block` takes the place
  of `frame` in a message of `/v1/global/event-stream` and in the answer of
  `/v1/global/events`. It holds `block_seq`, the `time` of the block, and a
  frame for each tree: `core` and `reported`, each with `write_seq`, the
  number of the last event of its stream, and `changes`. A change no longer
  states `tree`. The `snapshot` field is gone: the first block frame of a
  stream, and the answer of `/v1/global/events`, hold everything the caller
  sees, and every other block frame holds changes. The receipt of a write is
  a block frame with `core` alone. A script that reads a frame or a receipt
  as JSON reads `core.changes` and `reported.changes`.
- **The primary reads which node it is from a file.** `machine.id` in the
  data directory, next to `machine.key`, holds the identifier of the
  primary's node. A new install writes it, and a restore writes it from the
  restored database. The first start of this release on an existing primary
  writes it once, from the node that has the primary role. The release after
  this one does not, so a primary must start on this release before it moves
  to a later one.
- **A new cluster starts with its node and its default domain policy.** The
  first block of a new cluster holds the primary's node and the
  `default_ingress_domains` policy, and is authored by the root key. A start
  no longer creates either. An existing cluster keeps its history, and a
  default domain policy that an operator deleted stays deleted.
- **Most entities are written through one endpoint.** `POST /v1/write`
  takes an operation group and a list of mutations. `operation_group_id` is
  required: `1` is a write of entities, and `2`, `3` and `4` are the move of
  a deployment, a plain value and an asset to another space. A mutation
  states one entity whole, as the
  write leaves it, and the version the write makes: the entity's
  `metadata.authorship.version` plus one, and 1 for a create. The mutations
  of a request are accepted together or not at all. The agent instructions
  (`/v1/agent-sessions/instructions`) describe it.
- **42 endpoints are removed.** A script or an agent that called one of them
  writes through `/v1/write`:
  - `/v1/spaces/create`, `/update`, `/delete`;
  - `/v1/vault-directories/*` and `/v1/asset-directories/*` (`create`,
    `move`, `rename`, `delete`);
  - `/v1/network-policies/*`, `/v1/space-domain-policies/*` and
    `/v1/node-access-policies/*` (`create`, `update`, `delete`);
  - `/v1/access/grants/*` and `/v1/access/grant-templates/*` (`create`,
    `update`, `delete`);
  - `/v1/nodes/rename`, `/v1/nodes/drain`;
  - `/v1/deployments/create`, `/update`, `/delete`, `/move`;
  - `/v1/plain-values/create`, `/set`, `/rename`, `/delete`, `/move`;
  - `/v1/assets/rename`, `/v1/assets/delete`, `/v1/assets/move`;
  - `/v1/secrets/delete`;
  - `/v1/cluster-settings/update`.

  The asset upload, node evict and every other secret endpoint, the move of
  a secret among them, are unchanged. `/v1/moves/preview` is unchanged.
- **A deployment is written whole.** There is no partial update of a
  deployment. A script reads the deployment from the snapshot, changes it,
  and sends all of it as an update mutation: a new version of the workload
  with `scheduling.running` true to deploy it, `scheduling.running` to stop
  or start, `scheduling.restart_generation` plus one to restart, or another
  `spec`. The version of the mutation replaces `expected_block_seq`.
- **The primary no longer rewrites a spec.** The create and update endpoints
  trimmed paths and names, cleaned a flake path, made a hostname and a
  prefix canonical, and cleared a readiness signal that the upgrade strategy
  does not use. The write refuses a deployment that is not in this normal
  form (`400 deployment_not_normal`). The dashboard computes the form. The
  agent instructions list its rules.
- **The cluster settings are written whole.** An update of the
  `system_config` entity states every setting. A cluster installed by a
  release that did not have them may hold no value for four settings
  (`auth.password_login_enabled`, `auth.require_passkey`, `archive.enabled`,
  `archive.s3_path`). They keep their defaults, and the next write of the
  settings states them. The Settings page does this, and has a Default
  button on each setting that has a default of the release.
- **A move to another space is a write.** The write states the clone, each
  rewritten referrer and the delete, and the primary refuses a write that
  differs from the move it derives. The agent instructions describe the
  shape. The receipt holds every entity the move touched, where the move
  endpoints answered with the clone alone.
- **What the write refuses that the removed endpoints accepted.**
  - An update that changes nothing (`400 write_unchanged`). The endpoints
    answered with the entity as it was.
  - A body that is not in normal form: a name with surrounding space, or a
    list of a domain policy or a node access policy that is not sorted and
    free of duplicates. The endpoints rewrote it.
  - A stale version (`409 version_conflict`). It replaces
    `expected_block_seq`, which was optional and absent on most of these
    endpoints.
  - A space with the name of another space.
  - A grant or a grant template that names a space that does not exist.
  - A plain value set that moves deployments to the new version, when one of
    those deployments has a spec that is no longer valid or the caller may
    not update it. The set and the deployments are one write, and the caller
    chooses the deployments: there is no check that it listed every
    deployment that pins the value.
- **An asset environment variable no longer carries the key of the asset.**
  `asset.key` of an environment variable is gone from a deployment spec. A
  stored spec keeps the bytes of the field until the deployment is written
  again, and nothing reads them.
- A browser tab that was open before the upgrade calls the removed
  endpoints. Reload it.
- **The cluster protocol is 20.** A node numbers the statuses of its
  instances and reports them in batches, and the primary writes a batch as
  one block. A node and a primary on different protocols do not hold a
  session: a node on this release reconnects until the primary runs it.
- **The worker database is format 4.** A node converts `secondary.db` at its
  first start on this release. It keeps the last status of each instance and
  drops the older rows, which the primary holds. A node cannot go back to
  the previous release with the converted file.
- Each instance on a worker gains one status at the upgrade, a copy of the
  status before it: a node reports the status it had as a new version at
  its first session. A status a node had not sent before it was upgraded is not
  sent.

### Before upgrading

- The primary must be on v0.0.639 or v0.0.640.
- With Backup enabled, the bucket needs room for the write log beside the
  Litestream objects it holds. Until the Replication tab reads in sync on
  this release, the Litestream objects are the only whole backup, and
  v0.0.640 is the release that restores them.
- The data directory needs free space for one more copy of `primary.db`,
  and for its content to grow by more than half.

### Rollout

- Secondaries first, primary last, as for every release.
- The conversion runs when the primary starts. It copies the database to
  `primary.db.pre-format-6`, checks the write log against its seals,
  removes the status reports that gave no status, builds every table again
  from the log, writes the version of each status into the log, writes the
  seal of every block again, and compares what the dashboard shows with the
  tables it replaces. It changes no event and no mutation of the core
  stream. The primary serves nothing until it is done.
- Measured on a copy of the database of a cluster of two nodes, with 7,753
  blocks: the conversion took about one second. The tables hold 2,091
  deployment versions where format 5 held 21, 1,369 instances where it held
  19, 4,985 statuses of instances and 446 of nodes. The content of the file
  grew from 4.8 MB to 7.7 MB. The file stayed at 8.9 MB, because the
  conversion wrote into free pages the conversion to format 5 had left.
- On that copy 346 of 5,331 logged statuses are removed from the log and
  are in no table: reports that a conversion of an early release placed in
  the log before the create of their instance. For 345 instances, created
  between 18 August and 8 September 2026, it was the only status. The
  history of a deployment listed them on v0.0.640 and does not list them
  now. The instances are listed.
- A browser tab opened before the upgrade must be reloaded.

### After upgrading

- The primary logs `database converted from format 5 to format 6 in
  <duration>: blocks=<n>, deployment versions=<n>, instances=<n>, instance
  statuses=<n>, node statuses=<n>, status reports removed from the
  log=<n>`.
- The data directory holds `machine.id`, with mode 600. Its content is the
  identifier of the primary's node.
- If it stops instead, with `conversion from format 5: the database is left
  at format 5, with a copy at <path>/primary.db.pre-format-6: <reason>`,
  the database is unchanged at format 5, and v0.0.640 starts on it.
- Open Deployments. The list, the history of a deployment and the list of
  deleted deployments load, and the history shows the versions it showed
  before the upgrade.
- A release before this one refuses the converted database. To go back,
  stop the primary and put `primary.db.pre-format-6` in place of
  `primary.db`. Writes made since the conversion are lost.
- `primary.db.pre-format-6` stays in the data directory after a conversion
  that succeeded. Delete it once the cluster is known to be good.
- With Backup enabled, the primary logs `backup bucket directory format6
  holds blocks to 0 in 0 files` at its first start and uploads the whole
  log. The Replication tab reads in sync once the bucket holds every block.
  Delete the Litestream objects under the backup path once it does:
  everything under the path but the `format6` directory.
- The data directory gains `backup-work`, which holds a file while it is
  uploaded. `.primary.db-litestream` is no longer used and can be deleted.
  The tables `_litestream_seq` and `_litestream_lock` stay in the database
  and nothing reads them.
- The database grows with every status report from now on. No rule removes
  an old status.

## v0.0.640 (released 2026-12-03)

### What changed

- **One button on the Users page makes both links.** *Invite or recover
  user* replaces *Invite users*. It opens a choice of two cards: an invite,
  or a recovery link for a user chosen in the dialog. The icon on a user's
  row still makes a recovery link for that user.

### Before upgrading

- The primary must be on v0.0.639.

### Rollout

- Secondaries first, primary last, as for every release. The cluster
  protocol and the database format do not change.

### After upgrading

- Reload the browser tab. Open Users & access as a cluster admin: the
  toolbar button reads "Invite or recover user".

## v0.0.639 (released 2026-12-03)

### What changed

- **The master password is gone. The recovery code is the root key.** The
  code generated under Settings, Secrets recovery, is now called the root
  key. It still unlocks the secrets after a restore. It also takes the
  place of the master password: on the sign-in page, *Use the root key*
  creates a cluster admin or sets a new password for one. It signs nobody
  in and opens no session. A new install prints the root key, and the
  dashboard asks the first cluster admin to rotate it.
- **Users join through an invite and an approval.** A cluster admin creates
  an invite under Users & access and sends its link. Whoever follows it
  chooses a username and a password, and waits. The account can sign in and
  sees nothing until a cluster admin approves it and gives it its grants,
  or rejects it. One invite can serve many people, with an optional limit.
  The enrol links, the "Enrol or recover" page and creating a user directly
  are gone.
- **A recovery link locks the account until an approval.** A cluster admin
  makes a recovery link for a user from the Users page. Following it sets a
  new password, removes every passkey and ends every session of the user,
  and the account waits for a cluster admin to approve. A recovery link
  alone no longer takes over an account.
- **Only a cluster admin invites, approves, rejects and recovers.** A user
  with `create` on `user` and `access` who is not a cluster admin could
  create users and links. It no longer can.
- **The restore flag is `--root-key`.** It was `--recovery-code`.
  `scripts/restore_primary.sh` and the restore command under Settings use
  the new name.
- **`opendeploy primary new-root-key`** replaces the root key from the
  primary's host, with the primary stopped. It is the way back when the
  root key is lost and no cluster admin can sign in.
- **The browser follows the primary as a node does.** The Web UI opens its
  stream with a snapshot of what the user may see and then receives the
  changes of each block of the write log. A change of what a user may see,
  such as a new grant, arrives with the block that caused it. The page no
  longer reloads its whole state after a grant, a template or a policy
  change.
- **A rule names single deployments and no other entity.** The entity
  position of a rule (`entity_refs`) accepts `deployment#<id>` alone. It
  accepted a space, a secret, a plain value, an asset, a node, the cluster
  settings, a user, a grant template, a grant, a domain policy and a node
  access policy. A secret, a plain value or an asset that needs other
  readers belongs in another space.
- **Adding a reference to a deployment needs `view` on what it names.** A
  deployment create or update that adds a reference to a secret, a plain
  value or an asset requires `view` on that kind in the space. A reference
  the deployment already holds stays. Until now a user allowed to update one
  deployment could bind any secret of its space.
- **The delete of a deployment is its next version.** The history of a
  deleted deployment shows the delete as a version of its own, one above the
  last. It was shown at the version of the last write.
- **The API answers of write endpoints changed shape.** A write returns a
  `StateFrame`: the leaves of the entity it wrote. It returned a
  `CoreWriteUpdate`. `/v1/global/events` and `/v1/global/event-stream` return
  a `frame` in place of `snapshot` and `events`.
- **The API names a write by its block.** The write log is a sequence of
  blocks, numbered from 1.
  - A frame states its block as `block_seq`. The field was `seq`.
  - A write request names the block that last wrote the entity as
    `expected_block_seq`. The field was `expected_seq`. 0 skips the check,
    as before.
  - An entity carries `metadata` in place of `meta`: `acceptance`
    (`block_seq`, `write_seq`, `time`), `authorship` (`author_kind`,
    `author`, `session`, `version`, `time`) and `created_time`. They take
    the place of `updated_seq`, `updated_time`, `updated_actor`, `version`
    and `created_time`.
  - The author of a write is a user, a node, the root key, a user invite
    or a user recovery, and a write made in a session of a user names the
    session. It was one number, with
    0 for the system and a negative number for an agent.
- **Ten read endpoints are removed**: `/v1/cluster-settings/get`,
  `/v1/agent-sessions/list`, `/v1/user-sessions/list`,
  `/v1/access/grant-templates/list`, `/v1/access/grants/list`,
  `/v1/deployments/get`, `/v1/nodes/enrollments/list`, `/v1/secrets/status`,
  `/v1/vault-directories/list` and `/v1/asset-directories/list`. Each is
  answered by `/v1/global/events`.
- **The reason of a crash stays after a reload.** The line "The agent could
  not start this container" and the other reasons under a Crashed instance
  were shown when the report arrived and were gone after the page was
  loaded again. The primary now stores the reason with the status.
- **The database format is 5.** The first start converts the database in
  one step and keeps a copy beside it, `primary.db.pre-format-5`. The
  conversion writes the write log again as blocks, with a table of events
  for each of the two streams (core and reported). It builds every entity
  table again from the new log and compares the result with the tables it
  replaces. It changes no deployment, secret or other entity. It adds two
  things the old tables did not hold: the version that deletes a
  deployment, and the crash reason of a status.
- **A block number is not a sequence number of v0.0.638.** Each write event
  of the old log that holds a mutation becomes one block, and the blocks
  are numbered from 1 with no gap. A sequence number read from v0.0.638
  names nothing after the upgrade.
- **The cluster protocol is 19.** The record of a deployment that a node
  receives carries the metadata of its write in the new form.
- **A node converts its own database.** The agent of each node converts
  `secondary.db` to format 3 at its first start on this release. It
  rewrites the assignments the node cached. It keeps no copy.
- **Sessions are in the core tree.** Nothing changes for a user. A script
  that follows `/v1/global/event-stream` finds the sessions of a user under
  the core tree (tree 1, `sessions / <user>`).

### Before upgrading

- **Generate a recovery code and keep it.** On v0.0.638 open Settings,
  Secrets recovery, and generate a recovery code if the cluster has none or
  nobody holds the one it has. After the upgrade that code is the root
  key, and the master password stops working. A cluster that is upgraded
  with no recovery code has no root key: a cluster admin makes one under
  Settings, Root key and recovery, and when nobody can sign in the host
  command `opendeploy primary new-root-key` makes one. The dashboard asks a
  cluster admin to make one while the cluster has none.
- **Have every invited user sign in first, and use or drop the links that
  are out.** The upgrade drops every enrol and recovery link and their
  history. A user who was created and never signed in is active after the
  upgrade and may have no credential: a cluster admin sends it a recovery
  link.
- **Read the rules of the cluster for a single entity that is not a
  deployment.** Open Users & access, then Grants and Grant templates, and
  look for a rule whose instances name anything but `deployment#<id>`. The
  first start refuses a database that holds one. It names up to 10 grants
  and templates, writes nothing, makes no copy and leaves the database at
  format 4. Remove the entity from each rule on the release that is running,
  then upgrade.
- **A user who updates deployments needs `view` on the values it adds.** A
  user with `update` on deployments and no `view` on secrets, plain values
  or assets of the space can no longer add a reference to one. Grant `view`
  on the kind, or have another user add the reference.
- **Scripts and agents that call the API need the new answers.** An agent
  session reads its manual from `/v1/agent-sessions/instructions`, which
  describes them. A script written against `snapshot`, `events`,
  `mutations`, `seq`, `expected_seq`, `meta` or a removed endpoint has to
  change. A token kept from v0.0.638 is not valid after the upgrade. Read
  the entity again and send its `metadata.acceptance.block_seq`.
- **v0.0.638 is a required release.** Every node, the primary and each
  secondary, must have run v0.0.638 with the cluster connected before it
  starts this release. The code that converted a database or a node of an
  earlier release is removed.
  - A primary database that never started v0.0.638 is refused at the first
    start: `this database was last started by a release before v0.0.638:
    start it on v0.0.638 once before upgrading`. Nothing is written.
  - A secondary is not refused: its database has no mark that tells
    v0.0.638 from an earlier release. A secondary that last ran a release
    before v0.0.634 stops at start with `reading the cluster prefix: no
    projection is stored`. Start it on v0.0.638 and let it connect to the
    primary once.
  - Leave the primary on v0.0.638 with the secrets store unlocked until it
    has logged `the certificates the primary obtained are carried over`,
    when the cluster held certificates the primary obtained itself (a
    cluster first installed before v0.0.637). A certificate that was not
    carried over is ordered again by a node.
- **Free space.** The first start needs room for a copy of the database and
  for the conversion. The conversion is one transaction that writes the log
  and every entity table again before it drops the old ones, so
  `primary.db-wal` grows while it runs.
- **`primary.db` is larger after the conversion.** The database of one live
  cluster went from 5.9 MB to 8.8 MB. The file is not compacted, and the
  pages the old tables held are used again.
- A tool that reads `primary.db` directly finds the write log in `blocks`,
  `core_write_events`, `core_write_event_mutations`, `reported_write_events`
  and `reported_write_event_mutations`. The tables `write_events`,
  `write_event_mutations` and `global_seq` are gone. An entity table holds
  the metadata of the last write of a row in one `metadata` column, as an
  encoded `WriteMetadata`. The columns `seq`, `event_time`, `author` and
  `created_time` are gone.

### Rollout

- Secondaries first, primary last, as the group upgrade orders it. The
  cluster protocol changes, so a secondary on this release reads a protocol
  mismatch against a v0.0.638 primary and retries until the primary follows.
  Its workloads keep running from the local cache.
- A worker left on v0.0.638 after the primary has moved receives nothing,
  its own upgrade included. Upgrade it on the node:

  ```sh
  sudo /var/lib/opendeploy/bin/opendeploy upgrade
  ```

- The conversion runs when the primary starts. The primary serves nothing
  until it is done.
- A node takes a snapshot of its projection when it connects to the
  converted primary. The block numbers start again from 1, and a snapshot
  replaces what the node stored whatever its number.
- A browser tab opened before the upgrade must be reloaded. Its page reads
  the old answers.
- The user sessions that were open stay valid. A root session of the master
  password does not.
- The dashboard asks a cluster admin to rotate the root key when the write
  log does not show that a user generated the recovery code. That is the
  case for an old code, whose keyslot an earlier upgrade wrote into the
  log. Rotating gives a new key, shown once, and ends the old code. A code
  a user generated since is not asked about: rotate it under Settings if it
  may have been seen by someone who should not hold it.
- Observed on a cluster of two nodes on 2026-12-03, with 7,836 blocks after
  the conversion. The worker restarted on this release, retried the
  v0.0.638 primary, and started its workloads from the cache after 15
  seconds. The primary converted its database in 1.7 seconds. The worker
  connected at its next retry, 8 seconds after the primary restarted, and
  applied a snapshot.
  Every container on both nodes kept its process, and no ingress hostname
  stopped answering. An agent session approved before the upgrade stayed
  valid. A recovery code had been generated on v0.0.638 just before, so
  the dashboard did not ask for a rotation.

### After upgrading

- The primary logs `database converted to format 5 in <duration>:
  blocks=<n>, mutations=<n>, core events=<n>, reported events=<n>, events
  with no mutation dropped=<n>, mutations of link and root sessions left
  out=<n>`.
- If it stops instead, with `format 5 conversion: the database is left at
  format 4, with a copy at <path>/primary.db.pre-format-5: <reason>`, the
  database is unchanged at format 4, and v0.0.638 starts on it.
- Open Deployments. The list, the history of a deployment and the list of
  deleted deployments load.
- If the dashboard asks to rotate the root key, or to make one, do it and
  store the new key. The same control is under Settings, Root key and
  recovery, which says so when the cluster has no root key.
- Open Users & access. Every user is listed with no "awaiting approval"
  tag, and a cluster admin sees the Invites tab.
- A release before this one refuses the converted database. To go back,
  stop the primary and put `primary.db.pre-format-5` in place of
  `primary.db`. Writes made since the conversion are lost.
- `primary.db.pre-format-5` stays in the data directory after a conversion
  that succeeded. It is written with mode `0644` inside a directory that
  only root and its group reach. Delete it once the cluster is known to
  be good.
- A node that has started this release holds `secondary.db` at format 3.
  v0.0.638 refuses it: `this database was written by a newer release
  (format 3, this binary reads 2)`.

## v0.0.638 (released 2026-12-01)

### What changed

- **The built-in grant `default_user_visibility` is always enabled.** It lets
  every user see the user list. It could be disabled; it can no longer be
  edited, disabled or deleted, and its status on the Users page is not a
  switch.

### Before upgrading

- **A cluster that disabled the grant has it enabled again at the first
  start.** Every user then sees the user list. To keep the list closed to
  some users, add a grant that selects them with a rule that denies `view`
  on users. A deny beats every allow. Add it before the upgrade, since a deny
  has no effect on a list that is already closed.
- The primary must be on v0.0.637.

### Rollout

- Secondaries first, primary last, as for every release. The cluster
  protocol and the database format do not change.

### After upgrading

- Open Users, then Grants. `default_user_visibility` shows "enabled" and has
  no switch.

## v0.0.637 (released 2026-12-01)

### What changed

- **A node obtains ingress certificates.** A node that publishes a hostname
  orders its certificate from the ACME CA with an account key of its own,
  kept in `acme_account.key` in the node's data directory. The primary opens
  no order and holds no ACME account. Each try is recorded as an attempt:
  which node ran it, which nodes answered the challenge, and why it failed.
- **A deployment shows its certificates.** The networking pane lists each
  hostname of the deployment's ACME routes with the expiry of its
  certificate, what the last attempt waits for, or its failure and the time
  of the next attempt.
- **A failed issuance is retried with a growing delay.** 1 minute, 5 minutes,
  30 minutes, 2 hours, 6 hours, then 24 hours. Until now a failure was
  retried on every deployment change.
- **Renewal starts when a third of the certificate's lifetime is left.** It
  was 30 days before expiry.
- **A route can state `tls-alpn-01`.** `cert = acme("tls-alpn-01")` in the
  editor, or `certSource.acme.challenge: TLS_ALPN_01`. The challenge is
  answered on port 443, so port 80 need not be reachable. HTTP-01 stays the
  default. Every route of a hostname states the same method across the
  cluster, and a save that would break this is refused.
- **ACME certificates are internal secrets.** The certificate of a hostname
  is `internal.acme.cert.<hostname>` in the `_system` space. No deployment
  can bind it. It was `acme.cert.<hostname>` in the default space, where a
  deployment of any space could read the key.
- **A node keeps a certificate until it holds the next one.** A renewal whose
  secret cannot be fetched no longer removes the certificate the node
  serves. A node fetches certificate secrets when it stores a projection,
  not when it writes the bundle, and tries a failed fetch again after 30
  seconds.
- **The `_system` space is the cluster admin's space.** A user with secret
  permissions at the cluster level sees the secrets of `_system` in the
  vault and can create secrets there. A cluster setting can name such a
  secret. No deployment can bind one. Plain values, assets and folders are
  still not allowed in `_system`.
- **The system's own secrets are listed and closed.** They are the secrets of
  `_system` under the name prefix `internal.`. A cluster admin sees their
  names and versions. No user reveals, sets, renames, moves or deletes one.
- **Internal secrets are renamed.** Each secret under `opendeploy.` in
  `_system` is renamed to the same name under `internal.` at the first start.
  The secret ids do not change and nothing is sealed again.
- **A domain policy change is refused while an instance still serves the
  hostname.** A change to the space domain policies was refused when it left
  the current version of a deployment holding a hostname its space was no
  longer allowed. It is now also refused while an instance runs an older
  version that routes the hostname. The message names the version. Replace
  or stop that instance, then make the change.
- **A node reads its network from the projection tree it holds.** The
  assembled network map and its cache on a worker are removed. A worker
  programs its network from the stored tree when the agent starts.
- **The cluster protocol is 18.** The ACME state beside the projection tree
  is removed. The attempts of a node are in the tree.
- **The API changes.** `/v1/secrets/create` and `/v1/secrets/generate` take
  `system_space`. Entity type 27 (`acme_issuance_attempt`) appears on the
  event stream. `/v1/nodes/exposure` lists a hostname only when it has an
  issued certificate.

### Before upgrading

- The primary must be on v0.0.636.
- **Port 443 or port 80 of every node that publishes a hostname must be
  reachable from the CA.** The CA may connect to any address the hostname
  resolves to. A hostname published on two nodes is answered by both, and the
  attempt waits until each has reported that it serves the answer.
- A firewall that allowed the ACME CA to reach the primary alone must allow
  it to reach the publishing nodes.
- Each node needs outbound HTTPS to the ACME directory. Until now only the
  primary did.
- An API client or script that read `acme.cert.<hostname>` from the default
  space must stop. The certificate is no longer readable by a user.

### Rollout

- Secondaries first, primary last. The cluster protocol changes, so a
  secondary on this release retries against a v0.0.636 primary until the
  primary follows. Its workloads keep running, and it keeps serving the
  certificates in its bundle.
- A worker left on v0.0.636 after the primary has moved receives nothing.
  Upgrade it on the node with `sudo /var/lib/opendeploy/bin/opendeploy
  upgrade`.
- **No certificate is issued again by the upgrade.** Once the secrets store
  is unlocked, the primary copies each valid `acme.cert.<hostname>` of a
  claimed hostname into `internal.acme.cert.<hostname>` and records an issued
  attempt for it. The old secret is deleted in the same write unless a
  deployment or a cluster setting binds it. One that is bound stays and is
  no longer updated.
- A node takes no step of its own. It leaves its bundle as it is until it
  holds the internal secret of a hostname, then replaces that entry with the
  same certificate.
- The primary's ACME account key (`acme_account_key`) is deleted once the
  certificates are carried over. The first renewal of each hostname is made
  under the account of a node. After that a secret named
  `acme.cert.<hostname>` is never read as a certificate.
- A hostname with no valid certificate gets an attempt in the ordinary way.
- With the secrets store locked, the primary creates no attempt and carries
  no certificate over. It looks again each minute.
- A worker deletes its stored `acme_state` when the agent starts.
- There is no format conversion of the primary database.

### After upgrading

- Open a deployment with an HTTPS route. Each ACME hostname shows
  "certificate valid until" with the date it had before the upgrade.
- Open the vault as a cluster admin. The `_system` space lists the internal
  secrets, `internal.acme.cert.<hostname>` among them.
- A secret named `acme.cert.<hostname>` that is still in the default space is
  bound by a deployment or a setting. Unbind it and delete it.

## v0.0.636 (released 2026-11-30)

### What changed

- **A grant is an entity of its own and selects its users.** A grant no
  longer belongs to one user. It applies a role or one rule to the users it
  selects: a list of users, or all users with a list left out. A grant has an
  optional name, can be disabled without being deleted, and can be edited.
- **Global rules are removed.** Each one becomes a grant for all users with
  the same name and rule. A deny still beats every allow, and a deny now
  applies only to the users its grant selects.
- **`default_user_visibility` is a built-in grant.** It lets every user see
  the user list. It can be disabled and enabled, and cannot be edited or
  deleted. The primary writes it again in its shipped form at each start,
  keeping whether it is disabled.
- **A user sees the grants that select it.** That includes the grants for
  all users. Until now a user saw its own grants and no global rule without
  View on Access.
- **The API changes.** `/v1/access/global-rules/list`, `/create` and
  `/delete` are removed. `/v1/access/grants/create` takes `name`, `disabled`,
  `users` and `grant` in place of `user_id` and `grant`.
  `/v1/access/grants/update` and `/v1/access/grants/list` are new. Entity
  type 14 (`authz_global_rule`) no longer appears on the event stream.
- **The primary database moves to format 3.** The first start on this
  release rewrites the grant and global rule entries of the write log in one
  transaction and rebuilds the `authz_grants` table. The `authz_global_rules`
  table is dropped. The secondary database does not change, and the cluster
  protocol stays at 16.
- **The Users page lists grants.** The second tab is Roles & grants. It
  lists every grant with its users and a status that can be clicked to
  disable or enable it.
- **A config is now a plain value.** The vault entity `Config` is renamed
  `PlainValue`, and `ValueDirectory`, the folder that holds secrets and plain
  values, is renamed `VaultDirectory`. Nothing stored changes: the entity
  type numbers 5 and 10 and every field number stay, so the write log is
  read as before and no value, version or reference moves.
- **The plain value API changes.** `/v1/configs/*` is `/v1/plain-values/*`
  and `/v1/value-directories/*` is `/v1/vault-directories/*`. Request fields
  `config_id` and `value_directory_id` are `plain_value_id` and
  `vault_directory_id`. In JSON the entity fields `config` and
  `value_directory` are `plain_value` and `vault_directory`, an env var that
  names a plain value is `plain_value: {plain_value_id, version}`, a setting
  that reads one is `plain_value_ref`, and the access rule kind `config` is
  `plain_value`. The error codes `user_config_*`,
  `config_reference_outside_space` and `value_directory_*` are
  `plain_value_*`, `plain_value_reference_outside_space` and
  `vault_directory_*`. The exported bundle lists plain values under
  `plain_values`.
- **The editor function `config(...)` is `plain_value(...)`.** A deployment
  that references a plain value shows `plain_value("space", "folder/name")`
  in the code editor. The editor refuses `config(...)` and names the new
  function. Stored deployments are not affected, since a deployment stores
  the reference and not the text.
- **The Web UI says "plain value".** Vault, the deployment form, Settings
  and the rule explainer use the new name.
- **A scheduled instance is now an instance.** `ScheduledInstance`,
  `ScheduledInstanceStatus` and `ScheduledInstanceTarget` are renamed
  `Instance`, `InstanceStatus` and `InstanceTarget`. The entity type numbers
  2 and 16 and every field number stay, so the write log and the messages
  between the primary and its nodes are read as before, and the cluster
  protocol version does not change. In JSON the entity fields
  `scheduled_instance` and `scheduled_instance_status` are `instance` and
  `instance_status`, `scheduled_instances` in a deployment response is
  `instances`, and `scheduled_instance_id` is `instance_id` in a status, in
  `/v1/deployments/run-report` and in the metrics queries and their series.
- **Stored names are unchanged.** The SQL tables keep their names
  (`configs`, `config_versions`, `value_directories`, `scheduled_instances`,
  `scheduled_instance_status`, and `local_scheduled_instance_cache` on a
  node), so neither rename converts a database. The metrics files keep the
  column `scheduled_instance_id`. The worker endpoint keeps the path
  `/v1/cluster/configs`.
- **Two log names change.** A log query filters on the ordinal of an
  instance with the field `instance_ordinal`, which was `instance`. The
  stored column already had that name, so every log file is read as before.
  The agent's own log lines carry the instance id under the key
  `instance_id`, which was `scheduled_instance`. Lines written before the
  upgrade keep the old key until they are 30 days old.

- **A deployment, secret, plain value and asset keeps one space for life.**
  A move to another space is a new operation. It creates a copy in the
  destination under a new id, rewrites the references to the old object so
  they name the copy, and deletes the old object, in one write. The copy
  starts at version 1. A moved deployment keeps its volume.
- **A deployment is stopped for its move.** A move is refused while the
  deployment runs. The copy is created stopped. Deployments that reference
  a moved object get a new version and restart through their upgrade
  strategy.
- **What a move does not carry.** The history, logs and metrics of the old
  object stay on the deleted object in the old space. Grants that name the
  old object are not carried. A move is refused while a deployment pins a
  version of a value or asset that is not the current one, and a secret
  move needs the secrets store unlocked.
- **A move needs three permissions.** `delete` on the old object, `create`
  in the destination, and `update` on every deployment or network policy it
  rewrites. A move needed `update` before.
- **Deleted deployments can be opened.** The Deployments page lists the
  deleted deployments of each space in pages. A deleted deployment opens
  read-only with its history, run reports, logs and metrics. Logs are what
  the nodes still hold, 30 days.
- **The move API changes.** The `assigned_space` kind of
  `/v1/deployments/update` is removed, and an update that names another
  space is refused with `deployment_space_fixed`. A deployment is moved with
  `POST /v1/deployments/move`. `/v1/secrets/move`, `/v1/plain-values/move`
  and `/v1/assets/move` with another `space_id` create the copy and answer
  with its create, and take the list of referencing deployments.
  `POST /v1/moves/preview` answers what a move would rewrite, what would
  refuse it and which grants are not carried. A move inside one space is
  unchanged.
- **The deleted list is paged.** `/v1/deployments/recently-deleted` takes
  `space_id` and `offset` and answers a `total`. `/v1/deployments/history`,
  `versions`, `log-query`, `run-report` and `/v1/metrics/query` answer for a
  deleted deployment.
- **A deployment has an optional `volume_id`.** It names the volume
  directory on the node. It is absent on every deployment that was created,
  which keeps the directory named by its own id, and set on a copy made by a
  move. No directory is renamed by the upgrade.
- **A deployment has one version.** `spec_version` is removed. `version`
  advances on every write, and every version is a new instance, as before. A
  status carries no version label: it belongs to an instance, and the
  instance names the version it runs. Nothing restarts more or less often
  than before.
- **Removed and changed fields.** `meta.spec_version` of a deployment,
  `deployment_spec_version` of a preparer status, of a runner status and of a
  run report are removed. Use `meta.version` and
  `instance.deployment.version`. The prepare output request takes `version`,
  the deployment version, where it took `spec_version`; 0 is still the
  latest.
- **The primary database is converted to format 4.** History is rewritten
  once so every object has only the space it is in now, and the space field
  is removed from every logged instance. The write log gains a `Clone`
  mutation, stored as a create with the id of its source.
- **The cluster protocol is 17.** A node's list of live deployments carries
  the volume of each.

### Before upgrading

- **The primary must be on v0.0.635.** The conversion is written for the
  database that release leaves. A primary from before v0.0.616 still refuses
  to start, as before.
- **Let every space move finish first.** A deployment moved to another
  space on v0.0.635 is replaced through a rollover. Upgrade once the old
  instance has stopped.
- Take the usual backup of the primary database. The first start also writes
  its own copies beside the database before it changes anything:
  `primary.db.pre-format-3`, then `primary.db.pre-format-4`. It needs free
  space for two more copies of the database.
- An API client or script that moves a deployment between spaces with
  `assigned_space` must call `/v1/deployments/move`, and must stop the
  deployment first. Anything that holds the id of an object across a move
  must read the new id from the answer.
- An API client or script that creates grants or global rules must be
  changed. A grant for one user is `users: {exact_users: {values: [id]}}`.
  What was a global rule is a grant with `users: {all_users_excluding:
  {values: []}}`.
- An API client, script or agent that reads or writes configs or value
  folders, or that reads instances, statuses, run reports or metrics, must
  move to the new paths and field names. A log query that filters on
  `instance` must filter on `instance_ordinal`. An agent working from
  an older copy of the instructions page has to fetch it again.
- Deployment text kept outside OpenDeploy, for example in a repository,
  must say `plain_value(...)` where it said `config(...)` before it is
  pasted into the editor.

### Rollout

- Secondaries first, primary last, as the group upgrade orders it. The
  cluster protocol changes, so a secondary on this release reads a protocol
  mismatch against a v0.0.635 primary and retries until the primary follows.
  Its workloads keep running from the local cache.
- A worker left on v0.0.635 after the primary has moved receives nothing,
  its own upgrade included. Upgrade it on the node:

  ```sh
  sudo /var/lib/opendeploy/bin/opendeploy upgrade
  ```

- The conversions run when the primary starts, format 3 and then format 4.
  The primary serves nothing until they are done. On a database of 7,400
  writes both took under a second.
- The format 4 conversion sets the space of every logged version of an
  object to the space the object is in now. A running workload takes its
  address from the space of the version it pins. That space changes only
  for an instance still running a version from before a space move, which
  is the case while the move's rollover has not finished.
- The format 4 conversion also drops the spec version columns. A worker
  drops its two columns when the agent starts.
- Running containers are adopted across the upgrade and are not restarted.
  An agent on this release finds a container by its deployment and
  instance. A container started by v0.0.635 keeps its name, which holds the
  old spec version. A container of a new instance holds the deployment
  version in its name.
- An issued TLS certificate is issued for each deployment version. A stop
  and start or a restart is a new version, so its container starts with a
  new certificate and key; v0.0.635 kept the certificate until the spec
  changed. The names in it and the CA do not change. As before, an agent
  that restarts fetches a new one from the primary, and the files of a
  running container change at its next start.
- Prepare output written before the upgrade is no longer shown. The files
  stay on the node under the build logs directory.
- **A conversion that cannot finish changes nothing.** The primary stops at
  start with `format 4 conversion: the database is left at format 3:` and
  the cause. The one expected cause is two objects that would hold the same
  name at the root of one space in the rewritten history. The message names
  them. The database is as v0.0.635 left it apart from the format 3 step,
  and `primary.db.pre-format-3` is the database v0.0.635 opens. Report the
  message before retrying.
- Each grant keeps its id and becomes a grant for the one user it belonged
  to. Each global rule receives a new grant id and keeps its name.
- A `default_user_visibility` rule that was deleted becomes the built-in
  grant, disabled.
- A rule that an operator created under the name `default_user_visibility`
  after deleting the shipped one is kept as an ordinary grant named
  `default_user_visibility_<id>`, with its own rule. The built-in grant
  stays disabled beside it.
- A rule or role that named a global rule as an instance names the grant it
  became.
- **There is no rollback by reinstalling.** v0.0.635 refuses to open a
  format 3 or format 4 database. To go back, stop the primary, put
  `primary.db.pre-format-3` in place of `primary.db`, and start v0.0.635 on
  every node. Every write made after the upgrade is lost.

### After upgrading

- Open Users & roles, then Roles & grants. Every former global rule is in
  the Grants table with "all users" in the Users column.
- Check that a user who is not an admin still sees what it saw before.
- A stopped deployment that has never run reads "Stopped" on the Deployments
  page. It read "Unknown" before.
- Open Deployments, then Deleted deployments, and open one. Its history is
  shown.
- `primary.db.pre-format-3` and `primary.db.pre-format-4` can be deleted
  once the cluster has run this release.

## v0.0.635 (released 2026-11-29)

### What changed

- **A volume belongs to the user its container runs as.** Before a container
  starts, the agent gives the default volume directory and the issued TLS
  files to the uid and gid of the container's process, as containerd
  resolved them. That covers a numeric `user`, a `user` name found in the
  image's `/etc/passwd`, and an image that sets its own `USER`. Until now the
  agent read only `user` from the deployment, looked a name up among the
  accounts of the node, and gave the volume to root when `user` was empty.
- **No account on a node is used.** A `user` name means a user inside the
  image and nothing else.
- **The volume, asset and Nix store roots are closed to local users.**
  `/var/lib/opendeploy-volumes`, `/var/lib/opendeploy-assets` and
  `/var/lib/opendeploy-nix` change from mode `0755` to `0700` when the agent
  starts. Containers are not affected, running ones included: a container
  reaches its mounts through its own mount namespace and never through these
  directories. `/var/lib/opendeploy-releases` stays `0755`; it holds only the
  public release binaries.
- **A container that cannot be started says so.** The instance shows as
  crashed with "The agent could not start this container", and its history
  line carries `reason="start failed"`. `crash_reason` gains the value
  `START_FAILED` (5). Until now such an instance showed as crashed with no
  note and empty logs. The start is still retried.
- **A volume whose owner cannot be set stops the start.** Until now the agent
  logged a warning and started the container anyway.

### Before upgrading

- Check every deployment whose `user` is a name and not a number. The name
  must exist in the image. If an account of the same name exists on the node
  with a different uid, the volume directory moves from the node account's
  uid to the image's uid at the next start. Files already in the volume keep
  their owner.
- A deployment with a numeric `user` and no group, such as `"1000"`: the
  group of its volume directory changes from the uid's number to the group
  the image's `/etc/passwd` gives that uid, or to 0 when the image has no
  entry. Write `"1000:1000"` to keep the group.
- A deployment with no `user` whose image sets `USER`: its volume directory
  moves from root to the image's user at the next start, and the workload can
  now write there.
- Anything on a node that reads the three roots without root stops working,
  for example a monitoring or backup job under its own account. Run it as
  root.
- A node still on the old `User=opendeploy` unit must be moved to the root
  unit first, as the v0.0.620 entry describes.

### Rollout

- The usual order holds: secondaries first, primary last.
- The modes of the three roots change when a node's agent restarts on this
  release. No container is restarted.
- A volume's owner is set when its container next starts, not at the
  upgrade. The change covers the volume directory alone and not the files
  in it.
- A primary still on v0.0.634 accepts the new crash reason from an upgraded
  secondary, and its Web UI shows it as "The agent stopped this container.
  This version of the Web UI does not know why." until the primary follows.
- A rollback is safe. An agent on v0.0.634 sets the three roots back to
  `0755` when it starts and applies its own owner rule at the next start of
  each container.

### After upgrading

- On each node, the three roots are private:

  ```sh
  sudo stat -c '%a %U %n' /var/lib/opendeploy-volumes /var/lib/opendeploy-assets /var/lib/opendeploy-nix
  ```

  Each line starts with `700 root`.
- An instance that shows "The agent could not start this container" has the
  error in the logs of the `opendeploy` deployment on its node, on the line
  "starting container failed". The usual cause is a `user` name the image
  does not have: use a number.

## v0.0.634 (released 2026-11-29)

### What changed

- **A node receives its state as one pruned projection tree.** The primary
  holds one projection tree for the cluster and sends each node the part
  within its scope, with the hashes of the rest. A session opens with a
  snapshot of that part and then carries one frame for each commit that
  changed something the node holds. The node derives its scheduled instances,
  its live deployments and its network map from the tree. The `instances`,
  `net_map` and `deployments` sections of `NodeProjection` are removed.
  Cluster protocol 15 → 16.
- **The primary no longer stores a stamp for each node's network map.** The
  stamp is derived from the tree. The `node_netmap` table is dropped on first
  start.
- **A worker stores the tree it received.** The secondary database gains a
  `projection_tree` table, and `local_kv` gains the key
  `projection_tree_spine`. Both are written in the transaction that applies a
  frame. Nothing reads them yet.
- **The enrolment response carries the node id.**
- **Writes go through one contract.** A write adds its mutations to the
  commit as it applies them, and the store no longer derives them afterwards.
  Nothing changes in the write log or for an API client.

Nothing changes in the Web UI.

### Before upgrading

- Nothing needs doing. Take the usual backup of the primary database.

### Rollout

- Secondaries first, primary last, as the group upgrade orders it. A
  secondary on this release reads a protocol mismatch against a v0.0.633
  primary and retries until the primary follows. Its workloads keep running
  from the local cache.
- Once the primary is on this release, each node reconnects and receives a
  snapshot of its tree.
- A worker left on v0.0.633 after the primary has moved receives nothing,
  its own upgrade included. It keeps running what it has. Upgrade it on the
  node:

  ```sh
  sudo /var/lib/opendeploy/bin/opendeploy upgrade
  ```

- A rollback moves every node back. A primary on v0.0.633 and a worker on
  this release do not connect. The older primary creates `node_netmap` again
  on start, and the older worker leaves the `projection_tree` table unused.

### After upgrading

- Every node shows as connected on the Nodes page.
- A change to a deployment reaches its node: restart one and watch the
  instance move through its states.

## v0.0.633 (released 2026-11-26)

### What changed

A Web UI release. Nothing changes on disk or on the wire.

- **Secrets / Configs is now Vault in the sidebar.** Only the name of the
  sidebar entry changes. The page itself is the same.

### Before upgrading

- Nothing needs doing.

### Rollout

- Only the primary serves the Web UI, so the change shows once the primary
  is upgraded. Reload any open tab.

### After upgrading

- Nothing to check.

## v0.0.632 (released 2026-11-26)

### What changed

- **The primary records every sealed log and metrics file.** Each node lists
  its sealed files to the primary once an hour, and the primary keeps one
  record per file with its size, row count, time range and SHA-256. The
  records are cluster state in the primary database. They are made whether or
  not the archive is on.
- **Nodes can send those files to the backup bucket.** Two new settings in the
  Backup section, "Archive logs and metrics" (off by default) and "Archive S3
  path" (default `opendeploy/archive`). With the archive on, each node sends
  its sealed files to the backup bucket under that path. The primary signs
  each upload for one file's size and hash, so a node holds no bucket
  credentials.
- **Nodes › Replication shows the archive.** One row per node: files in the
  bucket out of files recorded, and what is still to send.
  `POST /v1/archive/status` returns the same counts.
- **Run metrics are sealed as one file per deployment.** A day of a node's run
  metrics is now compacted into `d<deployment>_n<node>_<seq>.parquet` files
  with a `n<node>_<seq>.manifest` beside them. Node metrics keep one file per
  day and gain a manifest.
- **Sealed log files are hashed.** The log catalog gains a `sha256` column. A
  file that will not be rewritten is hashed in the background, one file at a
  time, and is then left out of roll-up.

- **The Metrics page explains its columns and lays charts out in a grid.**
  Every column header of the two overview tables has an info icon that says
  what the number is and where it is read from. A chart tab shows its charts
  in one, two or three columns, and each chart has a button that expands it
  to the whole tab. The column count is kept in the browser.
- **Dashboards is no longer in the sidebar.** It was a placeholder for a
  page that does not exist.

Nothing reads from the bucket yet, and nothing deletes a local file or a
bucket object.

### Before upgrading

- Nothing needs doing to upgrade. The archive is off until you turn it on.
- **Before turning the archive on, check every node can reach the bucket.**
  Until now only the primary talked to the backup bucket. With the archive on,
  each secondary sends its own files, to the same endpoint URL the primary
  uses. A node that cannot reach it logs a failed upload for each file every
  hour and its files stay "not archived" on the Replication tab.
- The bucket must accept a presigned `PUT` with `x-amz-checksum-sha256` as a
  signed header. MinIO and SeaweedFS were checked. AWS S3 documents the same
  behaviour and was not tested. A bucket that reports no checksum on `HEAD` is
  accepted on the object's size.
- To check a bucket before turning the archive on, run
  `go test ./app/primary/domain/chunks/ -run TestRealBucket -v` in `backend/`
  with `ARCHIVE_S3_TEST_BUCKET`, `ARCHIVE_S3_TEST_ACCESS_KEY_ID`,
  `ARCHIVE_S3_TEST_SECRET_ACCESS_KEY` and, outside AWS,
  `ARCHIVE_S3_TEST_ENDPOINT` and `ARCHIVE_S3_TEST_REGION` set. It uploads one
  small object under `opendeploy/archive-test/` and removes it.

### Rollout

- The usual order holds: secondaries first, primary last. A secondary on the
  newer version asks an older primary for the chunk endpoints, gets a 404,
  logs one `chunk archive pass failed` warning an hour, and carries on. The
  cluster protocol version did not change.
- On its first start each node migrates its log catalog (one `ALTER TABLE`)
  and begins hashing the sealed log files it already holds: one file at a
  time, with a pause after each as long as the hash took. A node with many
  gigabytes of logs takes a while to list them all. Its node metrics files get
  a manifest in the first maintenance pass, which reads each file once.
- The first listing reaches the primary 2 minutes after a node's agent starts.
  Each node then adds one record per sealed file in one commit per 2,000
  files.
- Run metrics files sealed before the upgrade keep their name, are still
  read, and are never recorded or archived.
- A rollback keeps every file. A rolled-back agent does not read the
  per-deployment run metrics files, so the days sealed by the newer agent are
  missing from that node's deployment charts until it is upgraded again. Node
  metrics and logs are unaffected.
- A rolled-back agent does not know sealing and may roll a sealed level 1 log
  file up. After the next upgrade the node lists the new file, and the record
  of the old one is released.
- A rolled-back primary keeps running: it ignores the chunk tables and the
  archive settings. `opendeploy primary rebuild-tables` on the older version
  fails once the write log holds chunk records, because that version does not
  know entity types 24 to 26.

### After upgrading

- Nodes › Replication lists each node with its recorded files once the first
  listing has arrived. Before the archive is turned on the badge reads `off`
  and every file counts as not archived.
- After turning the archive on, uploads start at each node's next hourly
  pass, oldest day first. Restarting a node's agent brings the pass forward to
  2 minutes after the start.
- Changing "Archive S3 path" or the backup bucket later does not move
  objects. Files already recorded as archived are not sent again.

## v0.0.631 (released 2026-11-25)

### What changed

- **Each node measures the size of every deployment volume.** The agent
  walks `{dataDir}-volumes/{deploymentID}` every 30 minutes and records the
  allocated bytes and the number of entries. Each volume has its own slot in
  the 30 minutes, one walk runs at a time, and a walk reads file metadata
  only.
- **The Metrics page shows it.** The Deployments overview has a Volume
  column, and a volume whose deployment is not running on that node gets a
  row of its own. A deployment's charts have a Volume chart.
- **The API returns it.** `POST /v1/metrics/latest` has a new `volumes` list,
  and `POST /v1/metrics/query` serves `volume_bytes` and `volume_inodes` as
  one series per deployment and node.

### Before upgrading

- Nothing needs doing. The run metrics row gains two optional columns.
  Files written before the upgrade are read as they are, with no volume.

### Rollout

- The usual order holds: secondaries first, primary last. A node reports
  volumes once its own agent is upgraded, and the Web UI shows them once the
  primary is. A primary on the newer version reads a secondary still on the
  older one as having no volumes.
- Do not upgrade the primary before a secondary. The newer Web UI asks for
  the volume fields, and a secondary on the older version refuses a chart
  query that names a field it does not know.
- A rollback is safe: an older agent ignores the two columns in files a
  newer one wrote.

### After upgrading

- The first measurement of every volume runs one minute after an agent
  starts. Open Metrics and check the Volume column fills in.
- A volume with tens of millions of files can take longer than the 10 minute
  limit. The agent then logs "measuring the volume of deployment N took
  longer than 10m0s" once and that volume has no reading.

## v0.0.630 (released 2026-11-25)

### What changed

A Web UI release. Nothing changes on disk or on the wire.

- **The history table's columns fit their content and can be dragged.** Time,
  Type, V and By are as wide as their content and Change takes the rest, so a
  long user name is shown in full. Drag the edge between two columns to set
  a width; double-click the edge to fit the content again. The widths are
  kept in the browser and shared by every deployment.
- **Denser rows on the Spaces, Domain policies and Access policies pages.**
  The controls in a row are 24px tall.
- **The "Check a hostname" and "Check a placement" helpers are removed** from
  the Domain policies and Access policies toolbars. The line on evaluation
  order takes their place beside Add policy. The server decides as before.

### Before upgrading

- Nothing needs doing.

### Rollout

- Only the primary serves the Web UI, so the change shows once the primary
  is upgraded. Reload any open tab.

### After upgrading

- Nothing to check.

## v0.0.629 (released 2026-11-25)

### What changed

- **A Crashed status says why when the agent ended the container itself.**
  The runner status has a new field, `crash_reason`, with four values: the
  container's network could not be recovered after an agent restart, its
  address could not be published, its readiness listener failed, or it did
  not report ready before the readiness timeout. A container that exits on
  its own has no reason, as before.
- **The Deployments page shows the reason** under the instance table of the
  inspector and as the tooltip of the Crashed status. The run report shows
  it under the facts of the run, the history shows it on the status line,
  and `POST /v1/deployments/run-report` returns it as `crash_reason`.
- **More statuses carry the exit code.** A container the agent stops after
  reattaching to it carries the exit code of that stop (143 or 137), and a
  rollover candidate that exits before it signals readiness carries its own
  exit code. Both were published without one.

### Before upgrading

- Nothing needs doing. The field is one new enum on the status message. A
  status without a reason is encoded exactly as before.

### Rollout

- The usual order holds: secondaries first, primary last. A primary still on
  the older version stores and forwards the field without reading it, so a
  reason published during the rollout is kept.
- The Web UI shows reasons once the primary is upgraded. Reload any open tab.

### After upgrading

- Nothing to check on a healthy cluster: a reason appears only when an agent
  ends a container. Statuses written before the upgrade have none.

## v0.0.628 (released 2026-11-25)

### What changed

Node metrics, and two fixes for a rollover that an agent restart interrupts.

- **Every node records its own host metrics.** The agent samples CPU, load,
  memory, pressure, network, disk IO and filesystem usage every 10 seconds.
  The samples are stored beside the container metrics, under
  `/var/lib/opendeploy-metrics/node/`, with the same day files, compaction
  and 90 day retention.
- **The Metrics page has two overviews.** "Overview" is now "Deployments
  overview". "Nodes overview" lists every node with its CPU, load, memory,
  disk and network figures, and a row opens a tab of charts for that node.
- **The Nodes page shows disk usage.** The Disk column reads as the used
  percent and the size of the filesystem that holds the OpenDeploy data,
  for example `48% of 196 GiB`, amber at 80 percent and red at 90. The
  inspector lists that filesystem and any other filesystem an OpenDeploy
  directory sits on.
- **Two new endpoints**, `POST /v1/metrics/nodes/query` and
  `POST /v1/metrics/nodes/latest`, and four new cluster session frames that
  carry them between the primary and a secondary.
- **An agent restart during a rollover no longer removes the serving
  container's network.** After a restart each runner of a deployment swept
  the deployment's leftover network namespaces, and the first to recover
  could remove the namespace of the other placement before that placement
  had recovered it. The sweep now keeps the network of every container that
  still exists for another placement of the deployment.
- **A rollover candidate that is still warming up stays a candidate across
  an agent restart.** It keeps `STARTING` and listens for the readiness
  signal again. Before, it was adopted as an ordinary runner and published
  `RUNNING` at once, so the scheduler promoted it and stopped the placement
  that was serving. The readiness timeout starts again from the restart. A
  signal sent while no agent is listening is lost, so a workload should exit
  when the send fails; it is then started again.

### Before upgrading

- Nothing needs doing. No existing file changes format.

### Rollout

- The usual order holds: secondaries first, primary last. The restart that
  installs this version already reattaches with the new code, so a rollover
  in progress on a node is handled correctly by the upgrade itself.
- A secondary still on an older version ignores the new frames. Until it is
  upgraded, the Nodes overview lists it without figures and shows a timeout
  warning after 5 seconds, and its node tab fails after 20 seconds.

### After upgrading

- Open Metrics, then Nodes overview, and check every connected node has a
  row with figures. Rates need two samples, so allow 20 seconds after an
  agent starts.
- Open Nodes and check the Disk column fills in.
- After a rollback, an older agent leaves the `node` directory under the
  metrics root untouched. It can be deleted by hand.

## v0.0.627 (released 2026-11-25)

### What changed

Two Web UI changes and one addition to the backup status. Nothing changes on
disk.

- **The Replication tab on the Nodes page shows the size of the primary
  database.** The tile reads as the total with the write-ahead log in
  brackets, for example `7.75 MB (1.87 MB WAL)`. It is shown whether or not
  backups are configured.
- **`BackupStatus` carries two new fields**, `db_size_bytes` (the size of
  `primary.db`) and `wal_size_bytes` (the size of `primary.db-wal`). The
  primary reads both with a file stat every two seconds and sends the status
  only when a value changed. A missing file reads as zero.
- **The deployment select on the Logs page is a searchable menu.** Each row
  is the deployment's name with its space on the right. It lists the
  deployments of the spaces shown, and hiding the selected deployment's
  space clears the selection.
- **Sizes of 1 GB and over are shown in GB**, on the Assets page too.

### Before upgrading

- Nothing needs doing.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  serves the Web UI and builds the backup status, so nothing is visible
  until it restarts.

### After upgrading

- Open Nodes, then Replication, and check the Database size tile shows a
  size. A viewer without `view` on the cluster sees "unknown", as they see
  no backup status at all.

## v0.0.626 (released 2026-11-25)

### What changed

Only the Sessions page of the Web UI changes. Nothing changes on disk or on
the wire.

- **Rows are shorter** on both tabs.
- **The cross that ended a session is a small text button.** It reads
  Revoke on a live session, Reject on a pending agent request, Cancel on an
  unused sign-in link and Sign out on the row for this browser. A row that
  can no longer be acted on has no button.
- **Both tabs call the client address "IP address".** The Agent sessions
  tab called it "Origin".
- **The agent prompt has no title bar and no longer collapses.** It is one
  sentence and the prompt with a Copy button.

### Before upgrading

- Nothing needs doing.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  serves the Web UI. Reload any open tab afterwards.

## v0.0.625 (released 2026-11-25)

### What changed

- **Node access policies decide which node may run which space's
  deployments.** They replace the per-node list of allowed spaces. A policy
  selects nodes and gives them one rule, written like an access rule: an
  allow or a deny over the running permission and a selection of spaces.
  Enabled denies are checked first, then enabled allows, and what no allow
  covers is refused. They are managed on the Nodes page under Access
  policies, and each has an enable toggle.
- **Every cluster holds two built-in policies** that cannot be edited or
  deleted. `system_everywhere` lets every node run the `_system` space and
  is always enabled. `all_spaces_everywhere` lets every node run every
  space and can be disabled.
- **A policy change never strands a deployment.** Creating, changing,
  disabling or deleting a policy is refused with `409
  node_access_policy_placements_in_use` when it would leave a deployment,
  running or stopped, on a node that may no longer run it. The message
  lists them.
- **A placement the policies refuse is `409 node_space_not_allowed`**, as
  before, and the message now names the deny or says that no policy allows
  it.
- **`POST /v1/nodes/allowed-spaces` is removed**, and a node no longer
  carries `operator.allowed_spaces`. The state stream sends the spaces each
  visible node may run as `node_access`. The Spaces column of the Nodes
  page, the node inspector and the deployment form read it; the inspector
  no longer edits it.
- **Managing the policies needs the `access` permission** at the cluster
  level, the one that covers roles, grants and global rules. Cluster admins
  hold it.
- **A space cannot be deleted while a node access policy names it.**

### Before upgrading

- **Write down every node whose allowed spaces were narrowed.** The lists
  are not converted. After the upgrade every node may run every space until
  the matching policies are created. On the Nodes page, a node whose Spaces
  column does not read `all` is one to note, with the spaces its inspector
  lists.
- **A user limited to some spaces sees every node after the upgrade**,
  until a policy denies a node their spaces again. Node visibility follows
  the policies as it followed the lists.
- Scripts that call `/v1/nodes/allowed-spaces` or read
  `operator.allowed_spaces` need changing.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  reads the policies; nodes see no change.
- **Do not roll the primary back** once it has started on this release. The
  first start drops the `allowed_spaces` column of the `nodes` table and
  writes the two built-in policies to the write log, and an earlier release
  needs the column and does not know the entity.

### After upgrading

- **Recreate each narrowed node as a deny.** For a node that ran only some
  spaces, add a policy with the effect Deny, that node, and "All spaces
  except" the spaces it ran. The policy is refused if a deployment placed
  since the upgrade contradicts it; the message names it.
- To start from nothing instead, add the allows the cluster needs, then
  disable `all_spaces_everywhere`.
- The Access policies tab can check one node against one space and names
  the deny that refuses it.

## v0.0.624 (released 2026-11-25)

### What changed

Only the Slate theme of the Web UI changes. Nothing changes on disk or on
the wire.

- **The content panel's top-left corner is square.**
- **A hairline runs down the sidebar's right edge for the full height**, in
  place of the one that started below the header.
- **The header and the toolbar below it share one left inset**, so a tab, a
  search field and the first column line up.

### Before upgrading

- Nothing needs doing.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  serves the Web UI. Reload any open tab afterwards.

## v0.0.623 (released 2026-11-24)

### What changed

Only the Web UI changes. Nothing changes on disk or on the wire.

- **The Web UI has three themes: Slate, Graphite and Classic.** Classic is
  the look of earlier releases. A cog at the bottom left of the sidebar,
  and of the sign-in and enrolment pages, picks one. The choice is kept in
  the browser.
- **Every tabbed page uses the Deployments page's tabs**, in Classic too.
- **The Metrics page is tabbed.** The table of running containers is the
  Overview tab, and a click on a row opens that deployment's charts in a
  tab that can be closed.
- **The connection indicator reads "Connected"** in place of "Connection
  healthy". Hovering it shows when the connection opened, the last
  heartbeat and update, the number of updates, the bytes received and the
  last write sequence.
- **The space filter has a search box and presets.** It is the same on
  Deployments, Secrets / Configs, Assets, Logs and Metrics. A selection can
  be saved under a name and applied on any of the five pages. Presets are
  kept in the browser and are not sent to the server.

### Before upgrading

- Nothing needs doing.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  serves the Web UI, so the new look appears once the primary is upgraded.
  Reload any open tab afterwards.

### After upgrading

- **Everyone sees Slate until they pick a theme.** Choose Classic from the
  cog to get the earlier look back.
- The spaces each page had hidden stay hidden. Presets start empty.

## v0.0.622 (released 2026-11-24)

### What changed

- **Domain policies decide which space may publish which ingress
  hostname.** A policy is an allow or a deny over a selection of spaces and
  a selection of domains, written like an access rule. Enabled denies are
  checked first, then enabled allows, and a hostname no allow covers is
  refused. They are managed on the Spaces page under Domain policies, and
  each has an enable toggle.
- **A deployment save is refused when its space is not allowed one of its
  ingress hostnames**, with `403 ingress_domain_not_allowed`. This covers
  create, every kind of update, and a move to another space.
- **A policy change never takes a route off the air.** Creating, changing,
  disabling or deleting a policy is refused with `409
  space_domain_policy_routes_in_use` when it would leave a hostname some
  deployment already publishes without permission. The message lists them.
- **Managing policies is a new permission**, the `domain_policy` entity
  kind at the cluster level. Cluster admins hold it. Space admins and agent
  sessions do not.
- **A space cannot be deleted while a domain policy names it.**

### Before upgrading

- **Nothing needs doing for existing routes.** The first start on this
  release creates the policy `default_ingress_domains`, which allows every
  space every hostname, so every stored route stays allowed.
- **Check custom rules that use `all_entity_types_excluding`.** Such a rule
  conveys `domain_policy` from the first start on this release, because the
  list was written before the kind existed. Add the kind to the list where
  that is not intended.

### Rollout

- The usual order holds: secondaries first, primary last. Only the primary
  reads the policies; nodes and the proxy see no change.
- **Do not roll the primary back** once it has started on this release. The
  first start writes the default policy to the write log, and an earlier
  release does not know the entity.

### After upgrading

- While the default policy is enabled any space can publish any hostname
  nobody has taken. To keep a domain for one space, add a deny for every
  other space that lists the domain and `*.` the domain. The Domain
  policies tab says so while more than one space exists.
- Deleting the default is remembered: it is not created again on a later
  start.

## v0.0.621 (released 2026-11-24)

### What changed

- **Deleting a deployment removes its volumes.** Its node removes
  `/var/lib/opendeploy-volumes/<deployment id>` permanently, once its last
  instance there is gone. Stopping a deployment keeps them. The delete
  dialog says so. Earlier releases kept the directory for ever.
- **A delete is refused while another deployment mounts the volume**
  through `crossDeploymentMounts`, with `reference_in_use` naming the
  deployments that mount it.
- **One deployment per ingress hostname on a node and port.** A save is
  refused when another deployment already publishes the same hostname on
  the same node and port, whatever the listen addresses of the two routes.
  Before, two routes on different addresses both saved, and the proxy,
  which routes by hostname alone, sent the traffic of both to the backends
  of both.
- **The proxy never joins two deployments into one route.** Where stored
  routes still collide, the deployment with the lowest id keeps the
  hostname and the other is not published.

### Before upgrading

- **Copy out anything you still need from the volumes of deleted
  deployments.** Once the primary runs this release, every node removes
  the volume directory of each deployment that no longer exists, including
  those deleted under earlier releases. A node also removes the directory
  of a deployment that exists but is placed on another node, which is what
  a deployment leaves behind on the node it was created on before its
  placement changed. To see what will go, list
  `/var/lib/opendeploy-volumes` on each node and compare the directory
  names with the ids of the deployments placed on that node. Entries whose
  name is not a deployment id are left alone.
- **Check for deployments that share an ingress hostname.** Two
  deployments that already publish one hostname on the same node and port
  keep their stored specs. The one with the higher id stops being
  published and shows the warning `not published on node …`, and neither
  can be saved again until one changes its hostname.

### Rollout

- The usual order holds: secondaries first, primary last. A node on this
  release removes nothing until a primary on this release sends it the
  list of its deployments, and a node on an earlier release ignores the
  list.
- Rolling back is safe at any point. Nothing on disk changes format.
  Volumes already removed stay removed.

### After upgrading

- Each node logs `removed volume directory … of a deleted deployment`
  under the `VolumeSweep` tag for every directory it removes.

## v0.0.620 (released 2026-11-24)

This release needs commands run as root on every node, over SSH, after the
version is rolled out. They are listed under "Per-node conversion" below.

### What changed

- **The agent runs as root.** `opendeploy.service` sets `User=root` and
  `NoNewPrivileges=yes` and grants no ambient capabilities. Earlier
  releases ran it as the `opendeploy` user with seven capabilities, a
  sudoers drop-in and group access to the containerd socket, which was
  root-equivalent without saying so.
- **Nothing creates the `opendeploy` account or
  `/etc/sudoers.d/opendeploy`.** A fresh install has neither.
- **Every runtime root is `root:root`.** `/etc/opendeploy/env` is `0600`.
  A deployment's default volume directory and issued TLS files still
  belong to the container's user.
- **The containerd socket is root-only.** `config.toml` no longer sets
  `gid`, so `/run/opendeploy/containerd.sock` is `root:root 0660`.
- **`opendeploy upgrade` requires root.** Running it as the `opendeploy`
  user to swap only the binary is gone. As root it now also restarts
  containerd when `config.toml` changed.
- **`git` runs as root with `HOME` set to the Git cache directory.** It
  no longer reads a `.gitconfig` from the service user's home, and `ssh`
  started by it reads root's keys.
- **The installer changes no ownership on an existing node.** The
  conversion below is done by hand, once. `opendeploy upgrade` and
  `opendeploy install` refuse to run while `/var/lib/opendeploy` is not
  owned by root, so the unit cannot be switched before the files are.

### Before upgrading

Check each node for anything that depends on the `opendeploy` account:

- **`git@` repositories.** `sudo ls -la /var/lib/opendeploy/.ssh`. Keys and
  `known_hosts` there must move to `/root/.ssh` during the conversion, or
  builds from those repositories fail to fetch.
- **Git settings.** `sudo ls -la /var/lib/opendeploy/.gitconfig
  /var/lib/opendeploy/.config/git`. A proxy, CA or credential helper set
  there stops applying. Move it to `/etc/gitconfig`.
- **Operator access through the group.** `getent group opendeploy` lists
  members. A member who used the group to reach the containerd socket or
  read the logs needs `sudo` afterwards.
- **Scripts and cron jobs** that run `sudo -u opendeploy …` or
  `opendeploy upgrade` as that user: `sudo crontab -u opendeploy -l`.
- **Host `git`** is still required on every node that builds from a
  repository, and on the primary.

### Rollout

1. **Roll the version out from the Deployments page first**, secondaries
   then primary, as usual. An agent on this release still runs under the
   old unit: it logs `opendeploy is running as uid … instead of root` at
   start and otherwise behaves as before. Do not start with the SSH steps:
   a node whose binary differs from its `opendeploy` deployment's target
   restarts into the target.
2. **Convert each node**, secondaries then primary, with the commands
   below.

Do not roll back to a release that ran unprivileged after a node is
converted. That is not supported.

### Per-node conversion

Run as a user with `sudo` on the node. The agent is stopped for about a
minute, most of it the runtime download in step 4. Containers keep
running throughout; on the primary the Web UI and API are down for that
time.

1. Save the files the conversion replaces, record the state to compare
   against afterwards, and stop the agent. The `readlink` output names the
   release the node runs; it must be this one.

   ```bash
   CTR="sudo /var/lib/opendeploy/runtime/bin/ctr --address /run/opendeploy/containerd.sock -n opendeploy"
   sudo readlink -f /var/lib/opendeploy/bin/opendeploy
   sudo install -d -m 700 /root/opendeploy-pre-root
   sudo cp -p /etc/systemd/system/opendeploy.service /etc/sudoers.d/opendeploy \
     /var/lib/opendeploy/runtime/config.toml /etc/opendeploy/env /root/opendeploy-pre-root/
   $CTR tasks ls | sort > /tmp/tasks.before
   sudo systemctl stop opendeploy
   ```

   On the primary, also take a database backup first:
   `sudo sqlite3 /var/lib/opendeploy/primary.db ".backup /root/opendeploy-pre-root/primary.db"`.
   After the stop, `systemctl is-active opendeploy` may answer `failed`
   instead of `inactive`; both mean stopped.

2. Give the runtime roots to root. The volume and Nix store commands
   change only the directories the agent created. Do not replace them
   with a recursive `chown`, and do not select files by owner inside a
   volume: the `opendeploy` uid is commonly 999, which is also the user
   of images such as Postgres, so files inside a volume that list
   `opendeploy` as owner belong to the container.

   ```bash
   sudo find /var/lib/opendeploy -xdev -path /var/lib/opendeploy/issued-tls -prune -o -exec chown -h root:root {} +
   [ -d /var/lib/opendeploy/issued-tls ] && sudo chown root:root /var/lib/opendeploy/issued-tls
   sudo chown -R -h root:root /var/lib/opendeploy-assets /var/lib/opendeploy-build-logs \
     /var/lib/opendeploy-run-logs /var/lib/opendeploy-log-archive \
     /var/lib/opendeploy-metrics /var/lib/opendeploy-releases
   sudo find /var/lib/opendeploy-volumes -maxdepth 1 -exec chown -h root:root {} +
   sudo find /var/lib/opendeploy-nix -xdev -maxdepth 3 -user opendeploy -exec chown -h root:root {} +
   sudo chown root:root /etc/opendeploy/env && sudo chmod 600 /etc/opendeploy/env
   ```

   `issued-tls/<deployment>` is skipped because its files belong to the
   container's user.

3. Remove what only the unprivileged service needed, and make the
   containerd socket root-only. Restarting containerd here, while the
   agent is stopped, leaves the containers running and gives the agent a
   settled daemon to attach to.

   ```bash
   sudo rm -f /etc/sudoers.d/opendeploy
   sudo rm -rf /var/lib/opendeploy/.cache
   sudo rm -f /var/lib/opendeploy/.bashrc /var/lib/opendeploy/.profile /var/lib/opendeploy/.bash_logout
   sudo sed -i '/^  gid = /d' /var/lib/opendeploy/runtime/config.toml
   sudo systemctl restart opendeploy-containerd
   ```

   `.cache` holds Nix client caches from releases that ran Nix on the
   host. Keep `.certs` (the Web UI certificate cache) and
   `.primary.db-litestream` (backup state). Move `.ssh` to `/root/.ssh`
   here if the check above found one.

4. Rewrite the unit and start the agent as root.

   ```bash
   sudo /var/lib/opendeploy/bin/opendeploy upgrade
   sudo systemctl start opendeploy
   ```

   `upgrade` with no version re-stages the installed binary, writes the
   new unit, reloads systemd and restarts the service. The explicit
   `start` covers a rerun, where nothing changed and `upgrade` restarts
   nothing. On a primary it also removes `OPENDEPLOY_INITIAL_*` lines
   left in `/etc/opendeploy/env` by an old install; they have been unused
   since the settings moved into the database.

5. Verify.

   ```bash
   systemctl show -p User -p NoNewPrivileges -p ActiveState opendeploy
   ps -o user= -p "$(systemctl show -p MainPID --value opendeploy)"
   sudo stat -c '%U:%G %a' /run/opendeploy/containerd.sock /etc/opendeploy/env
   $CTR tasks ls | sort | diff /tmp/tasks.before - && echo "containers unchanged"
   sudo find /var/lib/opendeploy /etc/opendeploy -xdev -user opendeploy -not -path '/var/lib/opendeploy/issued-tls/*'
   ```

   Expect `User=root`, `NoNewPrivileges=yes`, `ActiveState=active`;
   `root`; `root:root 660` and `root:root 600`; an empty
   task diff; and no output from the last command. On the Cluster page
   the node is connected on this release. The agent log has no
   `running as uid` warning after the restart.

6. Remove the account, once the node has been checked.

   ```bash
   sudo userdel opendeploy
   getent passwd opendeploy; getent group opendeploy
   ```

   Never pass `-r`: the account's home is `/var/lib/opendeploy`. If
   `userdel` answers `user opendeploy is currently used by process …`, the
   process is a container's that shares the uid; `sudo userdel -f
   opendeploy` removes the account and leaves the process and the
   directory alone. Both `getent` commands print nothing afterwards.
   Files inside volumes that listed `opendeploy` as owner show the
   numeric uid from then on.

### Reverting a converted node

Possible until the account is deleted in step 6, with the files saved in
step 1: stop the agent, copy the unit, sudoers file and `config.toml`
back, run `systemctl daemon-reload`, repeat the step 2 commands with
`opendeploy:opendeploy` (and `root:opendeploy`, mode `640`, for the env
file), restart `opendeploy-containerd`, and start the agent.

### After upgrading

- Delete `/root/opendeploy-pre-root` once the node is settled. The saved
  env file of an old primary install can hold the initial master password
  hash.
- A node that still shows the `running as uid` warning has not been
  converted. It works, through a fallback that a later release removes.
- Later upgrades from the Deployments page need no SSH step.

## v0.0.619 (released 2026-11-24)

v0.0.618 was tagged and never published: its build stopped at the new
vulnerability check on an OpenTelemetry advisory published that week
(GO-2026-6974). This release is the same code with that module bumped.

### What changed

- **Users sign in with their own username and password.** A passkey is
  optional per user, added from Users & roles › You. The new setting
  `auth.require_passkey` (installer `--require-passkey true`, restore
  override `REQUIRE_PASSKEY`) turns password sign-in off. The old
  `auth.password_login_enabled` setting and `--password-login` flag are
  accepted and ignored.
- **The master password signs nobody in.** It opens a 10-minute root
  session that can only create users with their grants, issue single-use
  enrol or recovery links (`/enrol/<token>`, valid 7 days), and open a
  session for a user. It no longer takes a username, creates a user, or
  grants `cluster_admin`; a new user gets exactly the grants its creator
  chooses. Signing in as any user with the master password is gone.
- **Host ports below 1024 need `use_privileged_ports`.** A deployment that
  forwards a host port below 1024, TCP or UDP, or that takes a TLS
  passthrough host port below 1024 other than 443, can only be created or
  updated by a caller holding the new `use_privileged_ports` permission on
  it. Like the other two host permissions it is checked against the saved
  and the proposed spec on every update, including a version change and a
  stop or start. Cluster admins hold it; space admins and agent sessions do
  not.
- **A port forward must be free on its node.** A save is refused when
  another deployment on the node forwards the same protocol and port, or
  when the port belongs to the platform: the Web UI, cluster and enrollment
  listeners on the primary, and the WireGuard port (51833/UDP) on every
  node. UDP forwards are checked for the first time. A settings change that
  moves a listener onto a forwarded port is refused.
- **A port forward no longer matches loopback.** The DNAT rules exclude
  `127.0.0.0/8` and `::1`. Before, a host-local connection to
  `localhost:<port>` on a forwarded port timed out, whether it was meant
  for the forward or for a host service on the same port. Now it reaches
  the host service. Reach a forward from the host on a node address.
- **containerd 2.3.7 and runc 1.5.3** replace 2.3.5 and 1.5.1 as the
  bundled runtime, and the agent is built with Go 1.27.4. The release
  build now fails when govulncheck finds a reachable advisory.

### Before upgrading

- **Check that every user has a way in.** A user with a passkey signs in
  with it as before. A user who relied on master-password login has no
  password of their own after the upgrade: open a root session with the
  master password and issue them a recovery link, or open a session for
  them, and have them set a password under Users & roles › You.
- **Password sign-in is on unless `auth.require_passkey` is set.** No
  existing user has a password, so nothing opens until a user sets one.
  Set `auth.require_passkey` after the upgrade to keep the cluster
  passkey-only.
- **List the deployments that hold a port below 1024.** After the upgrade
  only a caller with `use_privileged_ports` can deploy a version to them,
  stop or start them. If a space admin or an agent session runs those
  deploys, grant the permission on those deployments first thing after the
  upgrade; the permission cannot be granted before it.
- **Check custom rules that use `all_verbs_excluding`.** Such a rule
  conveys `use_privileged_ports` from the first start on this release,
  because the list was written before the permission existed. Add the
  permission to the list where that is not intended. The builtin
  `space_admin` template is updated at startup.
- **Check for forwards that share a port.** Two deployments that already
  forward the same protocol and port on one node keep running, the older
  one receiving the traffic, but neither can be saved again until one
  changes its port. The same applies to a deployment that forwards a
  platform port, and no cluster settings change is accepted while one
  exists.

### Rollout

- **Every node restarts containerd once**, when its agent first starts on
  this release and installs the new runtime.
- **Do not roll the primary back** once it has started on this release. The
  first start adds columns to the `users` and `user_sessions` tables and
  rewrites the builtin grant templates to name the new permission, and an
  older binary rejects a permission it does not know when it encodes a
  template.
- Workers see no change on the cluster connection, so the usual order
  holds: secondaries first, primary last.

### After upgrading

- Existing users show as pending on the Users page until their next
  sign-in. Their sessions and grants are unaffected.

## v0.0.617 (released 2026-10-08)

### What changed

- **One node projection per node replaces the per-worker table reads.**
  The primary publishes each node's scheduled instances, network map, and
  ACME subset from one in-memory fold of the write stream
  (`app/primary/nodepublisher`). A node receives its complete
  `NodeProjection` at enrollment and at the head of every session, then one
  per commit that changed something it holds, and applies each in one
  transaction. The secondary replays its status history above the
  watermark carried on each instance row instead of the primary echoing
  status rows. Cluster protocol 13 → 15.
- **Network maps are scoped per node.** A node's map holds the nodes and
  routes within its policy reachability: its own placements, the spaces
  its placements may initiate to, and the global space. A cluster whose
  deployments are all host-mode sees each node's map shrink to the node
  itself, which removes the WireGuard peer between nodes that no workload
  traffic used. Per-node stamps live in the new `node_netmap` table,
  written on first start.
- **Invariants are enforced at write time only.** Enrollment and the
  session hello reject a node without a WireGuard key or with an underlay
  address family different from the cluster's; the primary checks its own
  family at boot and refuses to start on a conflict. Deployment validation
  stores the canonical ingress hostname, and a listen setting with a 4in6
  host is rejected. The render, the netstate writer, and the ingress
  evaluator read the stored values without re-checking them, and the
  evaluator's lower-id fallback for two stored claims that collide is gone.
- **The settings page loads on a cluster whose system config revision
  sits at seq 0**, which is any cluster that has not saved settings since
  the v0.0.614 backfill.
- **Deleting a space is refused while anything still uses it.** The check
  runs under the write lock and covers deployments, secrets, configs, value
  and asset directories, assets, network policies, and access grants,
  templates, and global rules that name the space; the refusal lists every
  kind in the way. Before, only active deployments blocked the delete.
- **The data model conversion and the previous contract are gone.**
  `api-contract-old`, `backend/apigenold`, the conversion package, the
  primary and secondary open-time conversions, and the pre-v0.0.615
  refusal are removed. The primary checks the `format_version` row and the
  secondary the `format_version` cache key, and both refuse to start on any
  other value, naming v0.0.616 as the release to start first.

### Before upgrading

- **Every node must have started v0.0.616 once.** A primary that skips it
  refuses to start with `this database predates the data model contract:
  start it on v0.0.616 once before upgrading`, and a secondary with `start
  this node on v0.0.616 once before upgrading`. There is no repair in this
  release; install v0.0.616, start, then upgrade.
- **Keep a v0.0.616 binary.** It is the only release that can open a
  database or a litestream backup written before the data model
  conversion. A restore from an older backup goes through it first.

### Rollout

- Secondaries first, primary last, as the group upgrade orders it. A
  secondary on this release reads a protocol mismatch against a v0.0.616
  primary and retries until the primary follows; its workloads keep
  running from the local cache.
- A node whose row has no WireGuard key or whose underlay family differs
  from the cluster's is refused at its next hello. No known cluster has
  such a node.

### After upgrading

- The `primary.db.pre-datamodel-conversion` copy beside each primary
  database can be deleted once the cluster has run this release.

## v0.0.616 (released 2026-10-06)

### What changed

- **The API contract is generated from the data model DSL under
  `datamodel/`.** Every protobuf message, enum, and endpoint shape in
  `api-contract/` is written from the model, and the Go and JS code is
  generated by the cleanproto branch `feat/go-presence-and-oneofs`, pinned
  by commit. Optional fields are `Maybe[T]` in Go instead of pointers,
  unions are `oneof` wrappers, ids and seqs are `uint64`, and ports,
  container limits, instance ordinals, and pids are unsigned. Requests
  are checked against the schema's buf rules on decode and responses
  before encode.
- **Request and model shapes change for API clients.** Secret, config,
  asset, and directory create requests take `key` instead of `name`, and
  renames take `new_key`. `/v2/deployments/update` is
  `/v1/deployments/update` with a required `update` union. Access rule
  templates are grant templates at `/v1/access/grant-templates/*`. An env
  var that addresses a deployment carries `address{deployment_id,
  space_id}`. Node addresses are typed `IpAddress` and `IpPrefix` values.
  The agent instructions page describes the new shapes; an agent working
  from an older copy of that page has to fetch it again.
- **HCL block names follow the type renames.** The source blocks are
  `remote_image` and `nix_image_build`; the editor rejects the previous
  `container_image` and `nix_docker_build` names with a rename hint. Mounts
  and ingress use `host_mount`, `https`, and `tls_passthrough`. A spec can
  no longer say `flush_interval_ms = -1`, `readiness_timeout_seconds = 0`,
  or an unspecified networking mode.
- **The self deployment and `opendeploy-net` are container specs
  recognised by identity.** There is no `OpendeploySpec`; the primary
  rewrites an edited self deployment spec at start.
- **64-bit fields reach the browser as `bigint`** unless the schema opts
  them into a guarded JS number. Ids, seqs, and counters are numbers;
  nanosecond times are `bigint`.
- **Keyslots have their own id and a wrapping union.** The machine slot id
  `node * 256 + 1` and the recovery slot id 2 are rewritten to fresh ids at
  conversion; the wrapped SMK, nonce, and salt bytes are copied unchanged.
- **Cluster protocol 12 → 13**, checked on the enrollment hello as well as
  the session hello.
- **The previous contract ships one last time** as `api-contract-old` and
  `backend/apigenold`, used only by the conversion. The release after this
  one removes both, the conversion package, and the version 1 branch of
  the `format_version` check, so it is a mandatory stop in the same sense
  v0.0.614 is for v0.0.615.

### Before upgrading

- **The primary must have started on v0.0.615 at least once.** `pq.Open`
  refuses a database that still has a `deployment_event_log` table or no
  `write_event_mutations` table, naming v0.0.615 as the step to take.
- **Back up `primary.db`.** The conversion rewrites every write log payload
  and is one-way. The primary also writes its own copy beside the database
  (below).
- **Dry-run the conversion against a copy of `primary.db`.** With the new
  binary's tree:

  ```sh
  OPENDEPLOY_CONVERSION_CHECK_DB=/path/to/copy.db \
    go test ./storage/primarydb/pq/ -run TestConversionOfAClusterCopy -v
  OPENDEPLOY_CONVERSION_CHECK_SECONDARY_DB=/path/to/secondary-copy.db \
    go test ./storage/secondarydb/sq/ -run TestConversionOfASecondaryCopy -v
  ```

  The primary test fails on any payload the conversion refuses; a refusal
  is a failed rollout, not something the primary repairs at start.
- **Agents and scripts that call the API** need the new request shapes
  before the primary moves. Browser sessions and agent tokens stay valid.

### What the primary does on first start

1. Copies `primary.db` to `primary.db.pre-datamodel-conversion` beside it.
   The copy stays until the operator deletes it.
2. In one transaction: rewrites every `write_event_mutations.payload` from
   the old contract to the new one, lifts the two deployment counters into
   the `version` and `spec_version` columns, renumbers the keyslot entity
   ids, and writes the `format_version` row. `write_events`, `asset_store`,
   `entity_ids`, and `global_seq` are untouched.
3. Applies the new schema, drops every materialised table, and rebuilds
   them from the converted log. Secret ciphertexts and keyslot bytes are
   copied as bytes; nothing is unsealed and the machine key is not needed.
4. Two historic-row repairs are logged rather than refused: an env var
   that carries only an asset display key beside a `"<unknown ref>"`
   literal is dropped, and the first system config revisions written before
   the networking init take the latest revision's ULA prefix. The latest
   mutation of an entity is never repaired.
5. A later start converts nothing.

### What each secondary does on first start

- Converts its cached `ScheduledInstanceState` blobs, the `cluster_network`
  and `worker_cluster_net_map` entries, and the runner extra blobs under
  its own `format_version` key, so workloads can start before the primary
  answers. A cached blob the conversion refuses is dropped and fetched
  again at the session head rather than stopping the node.
- Deletes `acme_state`; the primary resends it at the session head.
- Drops the `deployment_id` column from `scheduled_instance_status`.
- `netstate.pb`, `certbundle.pb`, the metrics WAL frames, and the raw log
  lines keep their tag numbers and are not touched, so the separate
  `opendeploy-net` process and the agent can upgrade at different moments.

### During the rollout

The group upgrade walks secondaries first and the primary last. Between a
secondary's upgrade and the upgraded primary's first snapshot reaching it:

- the secondary cannot connect (protocol 13 against 12) and retries with
  backoff; the mismatch is logged, not a decode failure;
- its converted instance cache keeps running workloads running and lets
  it cold-start an instance whose inputs are already cached;
- a secondary that has not been upgraded cannot connect to the upgraded
  primary either, so upgrade the primary promptly after the secondaries.

### Cluster notes

**flippingcopilot** (primary coflip-staging 54.39.100.199, secondary
coflip-prod 54.39.100.89, both on v0.0.615). Dry runs on fresh copies of
both databases on 2026-10-05 and again on 2026-10-06 at the release
commit, zero refusals both times. On 2026-10-06: 5,957 payloads
converted, 22 deletes, 1,466 counters lifted, two keyslots renumbered
(machine slot 513 → 1, recovery slot 2 → 2); a second rebuild reproduces
the snapshot; every reader runs; every secret ciphertext and keyslot
wrapping hashed identical before and after. The secondary converted 8 of
8 cached instances and 3,552 status rows. The e2e harness ran green on
the release commit on 2026-10-06 (2,012 flow steps, 30m38s).

**allevia**: not dry-run yet. Run both conversion tests against copies of
its `primary.db` and the secondary's `secondary.db` before upgrading.

## v0.0.615 (released 2026-10-04)

### What changed

- **Secrets, configs, assets, both directory kinds, spaces, users, network
  policies, the three authz tables, agent and user sessions, Nix store
  resets, keyslots, and the system config are materialised tables rebuilt
  from the write log.** `secret_event_log`, `config_event_log`,
  `asset_event_log`, `value_directory_event_log`,
  `asset_directory_event_log`, `space_event_log`, `user_event_log`,
  `network_policy_event_log`, `authz_rule_template_event_log`,
  `authz_grant_event_log`, `global_access_rule_event_log`,
  `agent_session_event_log`, `user_session_event_log`,
  `nix_store_reset_event_log`, `secret_keyslot_event_log`, and
  `system_config_event_log` are replaced by `secrets` + `secret_versions`,
  `configs` + `config_versions`, `assets` + `asset_versions`,
  `value_directories`, `asset_directories`, the namespace tables
  `value_names` and `asset_keys`, `spaces`, `users`, `network_policies`,
  `authz_rule_templates`, `authz_grants`, `authz_global_rules`,
  `agent_sessions`, `user_sessions`, `nix_store_resets`,
  `secret_keyslots`, `system_config`, and the id counter `entity_ids`. The
  reducer in `pq/materialise.go` maintains them from the committed
  mutations; the write log is the only durable history. A deleted value
  takes its version rows with it (its history stays in the log); the delete
  endpoints already refuse a value a deployment references. A deleted
  space, user, policy, template, grant, rule, or keyslot has no row at all.
  Sessions and resets keep the entity id they had on the stream; new ones
  take theirs from `entity_ids`. The agent session document never carried
  `revoked_at`, so the column is gone: the status says revoked and the
  row's `event_time` says when. The system config's version on the wire is
  now the seq of its last write, not a row id.
- **The write log is required, not backfilled.** The startup backfill that
  v0.0.614 ran is gone; a database whose log stops short of `global_seq`
  refuses to start.
- **`SecretEvent`, `ConfigEvent`, `AssetEvent`, and `NetworkPolicyEvent`
  lose `version`, `event_id`, `event_type`** (tags 2, 4, 6 reserved), and
  `AuthzGrantEvent` is removed from the schema. The event stream and the
  browser tree are unchanged; the one-shot and list responses carry `seq`,
  `author`, the times, `value_version` where there is one, and `value`.
- **New operator command** `opendeploy primary rebuild-tables`: regenerates
  the materialised tables from the write log. Run it with the primary
  stopped.

### Before upgrading

- **The primary must have started on v0.0.614 at least once**, so its write
  log is complete. A primary skipping from v0.0.613 or earlier refuses to
  start with `the write log ends at seq N but the database is at seq M`.
- **Back up `primary.db`.** The table move is one-way.

### What the primary does on first start

- In one transaction: rebuilds the new tables from the write log, checks
  them row by row against the old tables' live state (sealed secret bytes
  included), and drops the sixteen old tables. One log line. Any mismatch
  leaves the database untouched and the primary refuses to start, naming
  the first differing row.
- Writes seq 0 (the two seeded spaces) to the write log on a fresh
  database only.

### After upgrading

- Secrets stay sealed throughout: the rebuild moves ciphertext, never opens
  it, and the machine keys and keyslots are untouched.
- Check `primary.db` size: the eleven dropped tables held a full copy of
  every event, so `VACUUM` reclaims the space when convenient.

## v0.0.614 (released 2026-10-01)

### What changed

- **Secret ciphertexts are bound to the secret id alone, and every row is
  re-sealed.** The AEAD associated data is `opendeploy-secret:s<secret_id>`
  instead of `(secret_id, value_version)`. At the first start where the
  secrets store unlocks (machine key present, or a recovery unlock), every
  `secret_event_log` row is opened under its old binding and re-sealed in
  place. `Secret` field 3 (`seal_id`, never released) is reserved.
- **System secrets live in the secret event log, in space 0.** The cluster
  and workload CA material, the web UI CA and bundle, and the ACME account
  key move from the `system_secrets` table into `secret_event_log` as
  secrets in the root of space 0, authored by the system, during the same
  re-seal pass; the table is dropped once every row has moved. Space 0
  values are unreachable through every API and never appear in the state
  stream, whatever the caller's grants.
- **Space 0 is closed to users.** Secret, config, and asset requests in
  space 0 are refused before any grant is consulted, and a deployment can no
  longer be created in space 0 or moved into it (`spaceId must be between 1
  and 4095`). Cluster-level checks that name space 0 (nodes, users,
  settings, access) and the self and netproxy deployments are unaffected.
- **Asset content lives on disk and in S3, never in the database.** The
  `inline_blob` column of `asset_store` and the `asset_migrations` table are
  gone. Every asset version now carries a `storage_key` on
  `asset_event_log` and on `Asset`, naming its content file in the
  large-asset root and its S3 object. Uploads of every size stage to
  `large-assets/<key>` and, with backup enabled, are copied to S3 before the
  version is committed. Design and status: `docs/engineering/assets.md`.
- **`user_event_log.last_login_at` is dropped** from the table and from the `User`
  proto (field 4 reserved). The users page no longer shows a last-login
  column; the newest personal session for the user carries the same time.
- **Bearer tokens are opaque and every existing token is invalid.** Tokens
  are now `u_<id>.<secret>` (browser and bootstrap sessions) and
  `a_<id>.<secret>` (agent sessions), verified against the session row's
  hash instead of an RSA signature. The `public_keys` table is dropped.
  Every operator is signed out on upgrade and every agent token stops
  working; agents must request a new session.
- **`personal_sessions` becomes `user_session_event_log`** with a `kind` column,
  and the `/v1/personal-sessions/*` endpoints become `/v1/user-sessions/*`.
  The old table is dropped rather than migrated: its rows held hashes of the
  old token format and could never match again. The per-request activity
  touch and `last_active_at` are gone with it; the sessions page loses its
  "Last active" column.
- **Sessions are part of the state stream.** Every create, approval, and
  revocation is a commit that stamps a `global_seq` and publishes the session in
  `CoreUpdate.agent_sessions` or `CoreUpdate.user_sessions` to its owner. The
  `StateStreamMsg.agent_sessions` sidecar (field 8) is reserved, `UserSession`
  gains `user_id` and loses `current`, and `LoginResponse` gains
  `session_id`. Session rows are never deleted.
- **Scopes are gone.** A user session has a `UserSessionKind`, `FULL` or
  `BOOTSTRAP` (master-password exchange, passkey registration only), and an
  agent session always acts as a full, delegated session. Route policies
  name the kinds they accept. `agent_session_event_log.scopes` is dropped; `scopes` is
  reserved on `AgentSession` (5) and `LoginResponse` (3), which gains `kind`.
- **Passkey logins no longer grow the user record.** Each login used to append
  a copy of the credential to the user's blob. The credential is now replaced
  by id, and existing duplicates are collapsed onto the newest copy at startup.
- **Nine tables become append-only event tables.** `spaces`, `users`,
  `value_directories`, `asset_directories`, `system_config_revisions`,
  `nix_store_resets`, `agent_sessions`, `user_sessions`, and
  `secret_keyslots` become `space_event_log`, `user_event_log`,
  `value_directory_event_log`, `asset_directory_event_log`,
  `system_config_event_log`, `nix_store_reset_event_log`,
  `agent_session_event_log`, `user_session_event_log`, and
  `secret_keyslot_event_log`, named like every other event log. Each keeps
  one row per event (`global_seq`, `event_time`, `author`, entity id,
  `event_type`, full document) and is never updated or deleted in place. Live state is the
  newest row per entity that is not a delete, and `primary.db` grows by one
  row per space rename, directory move, settings save, passkey login, or
  session transition. A deleted space's id is no longer reused. Nothing
  changes on the wire.
- **Keyslots are keyed by kind and node.** `secret_keyslot_event_log.slot` (`machine`
  or `recovery`) becomes `kind` (`SecretKeyslotKind`: 1 machine, 2 recovery)
  plus `node_id`, so a future replica can hold its own wrapped copy of the
  master key. The wrapped bytes and their bindings are unchanged. Evicting a
  node deletes its machine slot. Every keyslot write is a commit with a seq
  and the acting user as author.
- **Settings saves are no longer blocked by an asset transition.** The
  reconciler converges placement from the `asset_store` flags; `BackupStatus`
  field 8 (`asset_migration_running`) is reserved and `asset_pending > 0` is
  the "syncing" signal in the cluster page.

### Before upgrading

- **Back up `primary.db`.** The secret re-seal, the `storage_key` backfill,
  and the dropped `inline_blob` column are one-way.
- **Make sure the secrets store will unlock.** The re-seal needs the master
  key. A primary whose `machine.key` is missing starts locked as before, and
  the re-seal then runs at the recovery unlock; until then internal reads
  (cluster TLS, ACME) fail as they would on any locked store.
- **Free disk under `large-assets/` on the primary** for the sum of the
  inline asset blobs currently in `primary.db`:

  ```sql
  SELECT COUNT(*), COALESCE(SUM(LENGTH(inline_blob)), 0)
    FROM asset_store WHERE local_status = 0 AND remote_status = 0;
  ```

### What the primary does on first start

- Adds `storage_key` to `asset_event_log` and backfills it from the
  `asset_store` row with the same sha256; drops `asset_migrations`,
  `personal_sessions`, and `public_keys`, and sweeps the long-dead
  `system_config`, `secret_config_directories`, `config_displays`, `events`,
  `local_runtime_inputs`, and `local_scheduled_instance_cache` tables that
  older installs still carry. Nothing reads any of them.
- After the secrets store unlocks, re-seals every `secret_event_log` row
  under the `secret_id` binding (and the copy of its bytes in the write log,
  which was filled from the table before this pass), appends each
  `system_secrets` row to the event log in space 0, and drops `system_secrets` (and the `seal_id` column
  on databases from unreleased v0.0.614 builds). One log line with the row
  counts. A row that opens under no known binding is logged and left, the
  artifacts stay, and the pass retries at the next unlock.
- Rebuilds `spaces`, `users`, `value_directories`, `asset_directories`,
  `system_config_revisions`, `nix_store_resets`, `agent_sessions`,
  `user_sessions`, and `secret_keyslots` as the `*_event_log` tables: the
  new table is created beside the old one, every row is copied in as a
  create event with `global_seq = 0` (the config revision keeps its id,
  which is its version number; the `user_event_log.last_login_at` and
  `agent_session_event_log.scopes` columns are not carried over; the machine keyslot
  takes the primary's node id), and the old table is dropped. One log line per table. This runs once
  and takes well under a second at the row counts these tables have.
- Rewrites each user whose passkey list holds duplicate credential ids,
  keeping the newest entry per id, and logs one line per user changed.
- Writes each inline blob to `large-assets/<key>`, flags the row as locally
  present, and then drops the `inline_blob` column. A blob whose length does
  not match `size_bytes` is skipped with an error log and left in the column,
  which then stays until the row is fixed by hand.
- With backup enabled, the reconciler uploads every locally present row that
  has no S3 copy, so `asset_pending` is non-zero until the former inline
  content is in the bucket.

### During the rollout

- Every browser lands on the login page and every agent token is refused
  with 401 from the first request after the primary restarts.
- Agent sessions that were approved but not yet collected still hand out a
  token, in the new format, on pickup.
- Secondaries are unaffected: the cluster protocol is unchanged and the
  asset content endpoints serve the same bytes from the new location.

## v0.0.613 (2026-09-25, commit 837917a)

### What changed

- **Value references are `(id, version)` pairs.** Every secret, config, and
  asset reference in deployment specs, cluster settings, ACME bindings,
  worker caches, and the cluster wire moves from an event log row id to
  `ValueRef{id, version}`: the stable entity id plus its value version.
  The reference shape is described in `docs/engineering/secrets.md`.
- **Value event logs drop the space facet.** `space_version` and
  `space_changed` are removed from `secret_event_log`, `config_event_log`,
  and `asset_event_log`, and from the `SecretEvent`, `ConfigEvent`, and
  `AssetEvent` protos.
- **Cluster protocol 11 → 12.** An upgraded secondary refuses an old
  primary, and the other way round.

### Before upgrading

- **Back up `primary.db`.** Every change below is one-way: the dropped columns
  and the rewritten blobs cannot be read by v0.0.612. Rolling back means
  restoring the pre-upgrade database, not reinstalling the old binary.
- **Check for duplicate value versions.** The new partial unique indexes on
  `(entity id, value_version) WHERE value_changed != 0` are built at startup,
  and a duplicate stops the primary. Run this read-only query against the
  primary database; it must return no rows:

  ```sql
  SELECT 'secret', secret_id, value_version, COUNT(*) FROM secret_event_log
   WHERE value_changed != 0 GROUP BY secret_id, value_version HAVING COUNT(*) > 1
  UNION ALL
  SELECT 'config', config_id, value_version, COUNT(*) FROM config_event_log
   WHERE value_changed != 0 GROUP BY config_id, value_version HAVING COUNT(*) > 1
  UNION ALL
  SELECT 'asset', asset_id, value_version, COUNT(*) FROM asset_event_log
   WHERE value_changed != 0 GROUP BY asset_id, value_version HAVING COUNT(*) > 1;
  ```

- **Dangling references in current versions stop startup.** The migration
  also stops the primary if a deployment's latest version, or a version a
  live instance runs, references a value row that does not exist, and for
  any dangling asset mount, ingress certificate, or settings reference.
  Dry-running the migration against a copy of `primary.db` finds these
  before the real upgrade.
- **Free disk on each secondary** for one extra copy of the assets its
  deployments mount (see the asset cache notes below).

### What the primary does on first start

1. Drops the space facet columns from the three value event logs
   (`migrations.sql`).
2. Builds the three unique indexes on `(entity id, value_version)`.
3. Rewrites every `deployment_event_log.value` and
   `system_config_event_log.config_blob` in one transaction
   (`pq/migrate_value_refs.go`), replacing each row id with its pair. Rows
   without references are left byte-for-byte unchanged, and later starts
   rewrite nothing.
4. In a deployment version that is neither the latest nor run by a live
   instance, a dangling env var reference becomes the literal value
   `"<unknown ref>"`, with a `Store` warning in the primary's system log
   naming the row, version, field, and old row id. Redeploying such a
   version passes validation and starts with that placeholder string.

### What each secondary does on first start

- **Runtime input cache is rebuilt.** The encrypted `local_runtime_inputs`
  table is dropped and recreated with a version column. Secrets and configs
  are fetched again from the primary on the next prepare. Until then the node
  cannot cold-start workloads that use secrets or configs without reaching
  the primary.
- **Asset cache files are renamed.** Cached assets are now named
  `<asset_id>@<version>` (plus `_x` for executable mounts). Files from both
  earlier layouts (`<row id>`, and `<old asset id>_<version>` from before
  2026-07-06) are no longer used and the retention sweep deletes them.
  Assets still in use are downloaded again under the new name on the next
  prepare. Running containers are not affected: their bind mounts hold the
  file data until the container is replaced, and only then is that space
  freed.

### During the rollout

The group upgrade walks secondaries first and the primary last. Between a
secondary's upgrade and the upgraded primary's first snapshot reaching it:

- the secondary cannot connect (protocol 12 against 11) and retries with
  backoff;
- its cached instance specs still have the old shape and decode with empty
  references;
- running containers keep running, and the operator retries the input fetch
  in the background;
- a container that crashes in this window cannot restart (its env var and
  asset references do not resolve) and retries with backoff until the
  snapshot arrives.

Upgrade the primary promptly after the secondaries to keep this window
short.

### Cluster notes

**flippingcopilot** (primary coflip-staging 54.39.100.199, secondary
coflip-prod 54.39.100.89). A dry run on copies of both databases taken
2026-09-25 10:00 UTC:

- no duplicate value versions;
- 745 of 1,461 blobs rewritten; all 5,178 resolvable references map to
  exactly their original rows; cluster settings resolve (GitHub token →
  secret 50@2, backup and large-assets S3 keys → secret 52@1); config
  revisions and the snapshot load; a second start rewrites nothing;
- 108 dangling env var references (secret rows 5 and 18, asset rows 5, 6,
  and 19) in 70 historical versions of deployments 3, 4, 5, 6, 23, 24, and
  27, written 2026-06-18 to 2026-07-15. None is in a latest or live version,
  so they become `"<unknown ref>"` and the primary starts;
- coflip-prod drops 21 cached runtime inputs; 6 of its 8 cached instances
  hold old-shape references until the primary's snapshot arrives;
- coflip-prod's asset cache: about 2.9 GB of orphaned pre-July files and about
  2 GB of row-id files are deleted by the sweep; the ones still in use
  (the largest is 1.1 GB) are downloaded again.

**allevia**: not dry-run yet. Run the duplicate query and a dry run of the
migration against a copy of its `primary.db` before upgrading.
