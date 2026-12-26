# Machine reconciler internals

[Deployment lifecycle](../../user-docs/src/routes/design/deployments/+page.svelte)
and the [deployment reference](../../user-docs/src/routes/reference/deployment/+page.svelte)
describe product behaviour. This supplement covers the **Go reconciler
that runs as the Rust worker's child**. Paths under `lib/` are relative
to the [reconciler module](../../rust/reconciler/).

The [worker](../../rust/crates/worker/README.md#process-boundary) translates
the node projection into reconciler inputs. Follow the
[desired state builder](../../rust/crates/worker/src/desired.rs) and
[reconciler entry point](../../rust/reconciler/cmd/reconciler/) for the process
boundary. The [operator](../../rust/reconciler/lib/engine/operator.go) coordinates
preparation, runner adoption, readiness and stopping.

## Runner recovery

- On reattach, `Stop()` waits for the runner to find the previous agent's task or confirm that there is no live workload. A runner reattached solely to stop the container handles the signals and deletion itself, so `Stop()` waits for it to finish.
- Container listing and task lookup each have a 10-second timeout per attempt. If either fails or containerd reports an unknown task state, the runner logs a warning, keeps the last reported status and retries after 5 seconds. Once it selects the newest run, it retries that same container ID. A pending stop can wait indefinitely if containerd stays unavailable.
- The runner adopts a running, pausing or paused task. It can proceed without adoption when the listing has no matching container, the container or task is missing, or the task never started or already exited. A listed run still counts towards the restart number even if its task disappears during lookup.
- The version in a container id is written and never matched. A container that an earlier agent started may have another number in its id than the deployment version. The agent adopts it by placement and keeps the number of the adopted id for the placement's later runs, its readiness directory and its resolver directory, because the running container has those paths mounted. A placement with no container to adopt uses the deployment version.
- Stop sends SIGTERM, waits up to 3 seconds, sends SIGKILL if needed, then deletes the task/container/snapshot.
- A lost exit stream is not an exit. containerd is restarted by package upgrades (needrestart after a libc update) and by bundled-binary upgrades, and its unit uses `KillMode=process` so shims and containers survive; only the gRPC wait stream breaks. When the stream yields an error the runner polls the task's status every second for up to a minute: still running means it re-issues the wait on the same handle and the container is never touched; stopped means the exit code is read from the retained task status; not found, or no answer within the window, is treated as an exit with unknown code and takes the normal crash path.

## Container resources

The [scheduler](../../rust/crates/engine/src/operators/scheduler.rs)
determines placement. The reconciler applies the reservation on a cgroup
v2 host. See [resource options](../../user-docs/src/routes/reference/deployment/+page.svelte).

### What the runner sets

`runner.containerCgroup` (`runner/resources.go`) turns the resources into a
`ctrd.Cgroup`, and `ctrd.withCgroup` writes it into the OCI spec.

| Stated | Set on the cgroup of the container |
|---|---|
| `memory_bytes` | `memory.max` and `memory.min` at the amount, `memory.swap.max` at 0 |
| `cpu_millis` | `cpu.weight` at `9400 * cpu_millis / (1000 * CPUs)`, between 1 and 10000 |
| `cpu_limit_millis` | `cpu.max` as a quota of `cpu_limit_millis * 100` in a period of 100000 |
| Nothing | `cpu.weight` at 100 |

- **Memory is one number.** It is the limit and the reservation. The file
  cache of the container counts toward it.
- **The CPU share is approximate.** Under contention an instance receives
  90 to 100% of what it reserved. A share is work-conserving: an instance
  uses more while CPUs are idle. `cpu_limit_millis` is the hard limit, and
  it may be stated alone.
- **Every container is killed whole.** `memory.oom.group` is 1 on every
  container, with or without a memory limit, so the OOM killer never takes
  one process of a container and leaves the rest.
- `cpu.weight`, `memory.min` and `memory.oom.group` are written through the
  `unified` map of the spec, which only a cgroup v2 host accepts.
- An adopted container keeps the cgroup it was created with until its next
  run.

### The cgroup tree

```
/sys/fs/cgroup
├── system.slice          cpu 100   the agent, containerd, sshd
├── user.slice            cpu 100
└── opendeploy            cpu 2000  memory.min = every reservation below
    ├── <states cpu_millis>   cpu by its share
    ├── <the proxy>           cpu 100
    └── best_effort       cpu 500   memory.min = the reservations below
        ├── <states no cpu_millis>  cpu 100
        └── <a Nix build>           cpu 100
```

- **The CPU decides the branch.** A container that states `cpu_millis`
  stands under `opendeploy`, and any other under `opendeploy/best_effort`.
  The memory is set on the container wherever it stands.
- **The weights leave the host and the best-effort containers about 5%
  each** when every CPU is reserved and busy: the weights of the reserving
  containers sum to at most 9400, beside 500 for `best_effort` and 100 for
  the proxy, and `opendeploy` at 2000 stands beside the two slices at 100.
- **The agent makes the two groups** when it starts acting on the machine
  (`reconciler.prepareMemoryOrder`, `ctrd.Cgroups.Ensure`): the directories,
  the `cpu` and `memory` controllers for each, and the two weights. A failure
  is logged and the node goes on.
- **Each group carries the sum of the memory below it.** The kernel
  protects the memory of a container only as far as every group above it is
  protected. `ctrd.Cgroups` writes `memory.min` of `best_effort` as the sum
  of its containers and `memory.min` of `opendeploy` as the sum of all. It
  writes at the start of the agent, before a reserving container is created
  and after a container is deleted.
  - The sum is read from the `memory.min` of each container directory, so a
    container the agent adopted at a restart is counted.
  - A container this process is about to create is counted from a map by
    container id, because its directory does not exist yet.


### Which process the kernel kills

When the node runs out of memory the kernel kills in this order: instances
that state no memory and Nix builds, then instances that reserve memory, then
the proxy, then the agent.

| Process | `oom_score_adj` |
|---|---|
| A container that states no `memory_bytes`, a Nix build | 1000 |
| A container that states `memory_bytes` | 0 |
| The proxy of the node | -900 |
| The agent, containerd | -999 |

- A container states its score in its OCI spec. Before this, every container
  inherited -998 from containerd and was the last thing killed.
- The agent writes its own score to `/proc/self/oom_score_adj` at the same
  point it makes the groups. What the agent starts on the host inherits it.
- No memory limit is set on all containers together. An instance that states
  no memory uses what is free and is killed first.
- **The memory reserve** is what the scheduler leaves unreserved on a node
  for the agent, the proxy, the kernel and the services of a minimal Linux:
  5% of the memory, no less than 500 MiB and no more than 8 GiB
  (`noderesources.MemoryReserveBytes`). It is arithmetic of the primary and
  no cgroup setting. The reservation is approximate: on a node whose host
  uses more than the reserve, a reserving instance can be killed below its
  amount.

### Why a run ended

The runner reads `memory.events` of the container cgroup when a run ends,
before it deletes the task (`ctrd.Task.OOMKill`).

| `memory.events` | `crash_reason` |
|---|---|
| `oom_kill` is 0 | none |
| `oom_kill` above 0 and `oom` above 0 | `OOM_KILLED`: the container reached its own limit |
| `oom_kill` above 0 and `oom` is 0 | `NODE_OUT_OF_MEMORY`: the kernel killed it because the node ran short |

A Nix build reads the same file and fails as out of memory for either.

### Devices

A device is a whole NVIDIA GPU. The primary counts the devices of a node and
does not name them. The node chooses.

- **The host needs** the NVIDIA driver and the NVIDIA Container Toolkit
  1.20.1 or later, with the CDI specification it generates. OpenDeploy
  installs neither.
- **The node states the versions it finds**, for information, in its
  reported status (`nvidia_driver_version`,
  `nvidia_container_toolkit_version`). The driver is the content of
  `/sys/module/nvidia/version`, and the toolkit is the last word of the
  first line `nvidia-ctk --version` prints
  (`nodecapacity.Reader.NvidiaSoftware`). Each is stated in the form of a
  software version: a character outside that form is left out. The host
  half reads them at its start and every ten minutes (`Host.runNvidia`),
  states no status before the first read, and states a status again when
  one changes. Nothing decides on them: a version does not say whether
  the CDI specification names a GPU.
- **The runner chooses at each start of a run** (`runner.deviceTable`). It
  reads the devices of the node (`nodecapacity.Reader.Devices`) and takes
  the first of the kind, in the order the node states them, that no other
  instance holds.
- **The container is given them by CDI.** The names are
  `nvidia.com/gpu=<UUID>`, injected by `cdi.WithCDIDevices` of containerd.
- **The status states them.** `RunnerStatus.devices` is the ids the run
  holds. It is empty once the instance has stopped.
- **A start with no device** publishes `CRASHED` with the reason
  `DEVICE_UNAVAILABLE` and is retried with the backoff. This covers too few
  free devices, a device the node no longer has, and a CDI injection that
  fails.
- **After a restart of the agent** a runner that adopts a running container
  takes the devices its last status states. The table is in memory. A run
  that starts fresh in the moment before another runner has adopted could be
  given a device that runner holds.
- A deployment with a device states the `RECREATE` strategy (a value law),
  since a rollover would hold the device twice.

## The volume id

A volume directory is named by a volume id: `{dataDir}-volumes/{volumeID}`.

Follow the [deployment volume law](../../datamodel/entities/core/deployment.dm)
through [worker translation](../../rust/crates/worker/src/desired.rs) to
`Deployment.ResolvedVolumeID()` in the [reconciler model](../../rust/reconciler/apigen/model_ext.go).
The directory and mount checks must resolve the same identifier after
a move to another space.

## Volume removal

A node removes `{dataDir}-volumes/{volumeID}` once no deployment holds the volume. For a deployment with no `volume_id` that is its delete. Stopping a deployment keeps its volumes: a stopped deployment restarts on the data it left.

The node cannot tell a stopped deployment from a deleted one by its instances, because both have none. The node projection therefore carries the node's live deployments, the `live` leaf of its branch of the projection tree: every deployment placed on the node that is not deleted, running or stopped, with the volume it holds (`LiveDeployment {deployment_id, volume_id}`, the resolved value). A node holds the leaf from every snapshot and receives it again when a deployment placed on the node is created or deleted. A node reads it from the tree of its session, the node of the primary included.

`runner.VolumeSweeper` (`runner/volume_sweep.go`) runs on every node. A sweep runs when the list changes, when a projection changes the node's instances, and every 5 minutes. It lists the volume root, and for each directory whose name is a volume id:

1. It keeps the directory when a deployment in the list holds the volume.
2. It keeps the directory when the node still holds an instance whose pinned config resolves to the volume. The directory goes on a later sweep, after the instance is finalized.
3. Otherwise it renames the directory to `{volumeID}.deleting` and removes it. A sweep also removes any `.deleting` directory an earlier sweep left behind.

Entries that are not directories, and names that are not a canonical id, are left alone. Removal does not follow symlinks inside a volume.

A block that deletes a deployment and creates another with the same volume changes the list once. The list the node receives pairs the volume with the new deployment, and no list is without it.

Three rules keep the sweep from removing a live volume:

- **No list, no sweep.** The list is held in memory only. A node that starts while the primary is unreachable runs from the snapshot of its stored tree, which gives no list, and removes nothing until a session delivers a list.
- **Absent is not empty.** An update omits an unchanged list. A list that is present and empty means the node has no live deployment.
- **The list arrives before the instances.** A deployment is in the list from the block that creates it, so no later than the projection that carries its first instance. The reconciler records the list of a desired state before it applies the instances of the same desired state, and the core hands it a frame its follower accepts and nothing of a refused frame. A refused frame records nothing. The sweep reads the directory listing before the list, so a directory it finds is of a volume the list has already named, unless no deployment holds the volume any more. The runner depends on the same order: the list names the volume of a mount source before the runner prepares the container that mounts it.

The delete is refused while another deployment mounts the volume through `crossDeploymentMounts`, so a sweep never removes a volume a live deployment mounts.

A primary restored from a backup taken before a deployment was created does not know that deployment, and its node removes the volume. Deployment ids are never reused, and a volume id is a deployment id, so a volume directory passes to another deployment only through a `volume_id` that names it. Only the clone of a move has one: a create that states a `volume_id` is refused.

## Node profiles

The [profile](../../datamodel/entities/core/node_profile.dm) travels
with the desired state. Compare its version and the node version with
the [reported outcome](../../datamodel/entities/reported/node_reported_status.dm)
before interpreting missing accounts or failed sections.

- **What it writes.** The keys of each account go to a file named by the account in `/etc/ssh/opendeploy_authorized_keys/` (directory `0755`, files `0644`, owned by root), one key a line with its comment. An account takes the keys of every group of the section that lists it, in the order of the groups and a key once (`accountKeys`). A file of an account the section no longer lists is removed. A drop-in, `/etc/ssh/sshd_config.d/00-opendeploy.conf`, sets `PasswordAuthentication` and `ChallengeResponseAuthentication` to the section's choice and `AuthorizedKeysFile` to `/etc/ssh/opendeploy_authorized_keys/%u`, so sshd reads the file of the account a connection signs in to. In `EXACT` mode that is the only file, and the drop-in also sets `AuthorizedKeysCommand none`: the keys of the profile are the only keys sshd accepts, an account the profile does not list accepts none, and no account's own `~/.ssh/authorized_keys` is read. In `ADDED` mode `AuthorizedKeysFile` goes on with `.ssh/authorized_keys .ssh/authorized_keys2`, the files OpenSSH reads by default, so each account keeps its own keys beside those of the profile. The node never writes a file in an account's home. The drop-in sorts before the drop-ins a distribution or cloud-init writes, because sshd takes the first value it reads of a keyword. Every file is written atomically.
- **The checks.** The main configuration, `/etc/ssh/sshd_config`, must hold an `Include` of the drop-in directory. After the files are written, `sshd -t` checks the configuration, and `sshd -T` must print the values of the section for `passwordauthentication` and `authorizedkeysfile`, and `none` for `authorizedkeyscommand` in `EXACT` mode, so a value another file sets first is a failure. A cloud image whose sshd asks a key command first (EC2 Instance Connect, for one) therefore fails in `EXACT` mode and works in `ADDED` mode. The node then reloads sshd with `systemctl try-reload-or-restart` on `ssh.service` or `sshd.service`, whichever unit is loaded. A reload keeps open sessions. A socket-activated sshd that does not run reads the files with its next connection.
- **The accounts.** The profile creates no account. On each attempt and every 30 seconds the reconciler looks up each account either section lists (`os/user`, which reads `/etc/passwd` in a build without cgo, so an account from LDAP is reported as missing) and states the accounts it does not find as `missing_accounts` of the reported status of the node. A missing account is no failure: its file and its rule of sudo are written and give nothing until the account exists.
- **A failure** puts the files back as they were before the attempt, reloads again if the reload was what failed, and is `failures.profile_ssh` of the reported status of the node. The status states the cause as a value: `NoMainConfig`, `NoInclude`, `WriteFailed`, `CheckFailed`, `Overridden`, `ReloadFailed`, or `Unknown` for every other error. It states no text. The error is in the log of the reconciler, under the tag `Host`. The machine keeps the configuration it had. The same version of the profile is tried again after 5 minutes (`profileRetry`), and another version at once.
- **No section, no profile, an eviction.** A profile with no `ssh` section, a node that references no profile, and the eviction of the node each remove the drop-in and the directory of keys and reload sshd, which returns the machine to its own configuration.

The sudo section:

- **What it writes.** One file, `/etc/sudoers.d/zz-opendeploy` (mode `0440`, owned by root), with the line `<account> ALL=(ALL:ALL) NOPASSWD: ALL` for each account of `passwordless_users`. sudo takes the last rule that matches, so the name sorts after the files a distribution or cloud-init writes. The section adds a rule and removes none: an account that another file of the machine gives passwordless sudo to keeps it.
- **The checks.** The main configuration, `/etc/sudoers`, must hold an `@includedir` or `#includedir` of `/etc/sudoers.d`. The reconciler writes the file beside its place as `zz-opendeploy.tmp`, which sudo does not read because the name holds a dot, has `visudo -c -f` check it, and renames it into place. A file visudo refuses is removed, so sudo never reads a rule that failed. sudo reads its files on each run, and nothing is reloaded.
- **A failure** is `failures.profile_sudo` of the reported status of the node, with the cause `NoMainConfig`, `NoInclude`, `WriteFailed`, `CheckFailed` or `Unknown`, and is tried again as a failure of the SSH section is.
- **No section, no profile, an eviction** remove the file.

Both sections:

- **Drift.** Every 30 seconds the reconciler compares the files with the profile, and writes and checks them again when they differ, for example after a hand edit.
- **A restart.** The node keeps no record of what it applied. On the first desired state the reconciler reads the files: when they hold the sections of the wanted profile, that profile is applied, and otherwise it applies it. The reconciler touches no file until the first desired state.

## The session socket of an instance

The reconciler mounts the instance directory read-only at
`/run/opendeploy-session`. Mounting the directory lets a replacement
socket appear after a restart. The listener identifies the instance.
See the [request contract](../../datamodel/wire/instance_session.dm) and
[authentication guarantees](auth.md#the-session-of-an-instance).
