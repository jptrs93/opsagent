# Container resources and GPUs

A plan from 2026-12-07, with the admission of an instance as the user stated
it on 2026-12-08. It covers two things that are designed together: the CPU
and memory a deployment reserves and is limited to, and the GPUs a
deployment is given.

Steps 1 to 3 were built on 2026-12-08 and released in v0.0.647. The built form
is in [api.md](../engineering/api.md#the-resources-of-a-container),
[engine.md](../engineering/engine.md#container-resources),
[deployments.md](../product/deployments.md#resources) and
[frontend.md](../engineering/frontend.md). Step 4 is not built.
[What was built](#what-was-built) lists what was checked and the choices
made while building, which the user has not confirmed. The sections
[What exists](#what-exists) and [Design](#design) are the plan as it was
written, and describe the code before the work.

The first workload is the training job of flippingcopilot, which today is a
Python container that tests its service account on the node
`cillian-desktop` (32 CPUs, 64 GB, one RTX 5090 with 32 GB).

## Standing

| Point | Standing |
|---|---|
| GPU support and requests and limits are done at the same time | Stated by the user on 2026-12-07 |
| NVIDIA GPUs are the one kind of device. The enum stays so that other kinds can be added | Stated by the user on 2026-12-07 |
| A node states its capacity (CPUs, memory, disk, devices) in `Node.reported` | Stated by the user, built |
| A write is refused only when what a deployment states exceeds the total capacity its node states. What is free on the node is not read at the write | Stated by the user on 2026-12-08 |
| An instance that does not fit when it is scheduled is created as `PENDING` and is placed when the cluster changes | Stated by the user on 2026-12-08 |
| A pending instance keeps the node of its deployment while a user names the node | Agreed on 2026-12-08 |
| Once a scheduler chooses nodes, a deployment of 100 instances has an instance for each one that cannot be placed, each `PENDING` | Stated by the user on 2026-12-08 |
| The order in which pending instances are placed is whatever the simplest implementation gives. It need not be deterministic | Stated by the user on 2026-12-08 |
| A pending instance is left out of the projection of its node | Agreed on 2026-12-08 |
| A CPU limit may be stated with no CPU reservation | Agreed on 2026-12-08 |
| The CPU share is approximate: under contention an instance receives 90 to 100% of what it reserved. The scheduler counts every CPU of the node, and the host and the instances that state no CPU get about 5% each by weight | Stated by the user on 2026-12-08 |
| The agent, the proxy of a node and Nix builds are outside the accounting for now. The proxy may later state its own reservation, or take one from the software of its node. Nix builds are to be returned to | Stated by the user on 2026-12-08 |
| When a node runs short of memory the kernel kills in this order: the instances that state no memory, then the instances that reserved, then the host, which includes the agent and the proxy of a node | Stated by the user on 2026-12-08 |
| Protection from reclaim (`memory.min`) is set for every reserving instance | Agreed on 2026-12-08 |
| The memory reserve covers the agent, the proxy and the minimal services of a Linux machine, on a node that runs nothing else. It holds nothing for the instances that state no memory: whoever deploys them leaves room beyond the reservations of the node, and a scheduler that chooses nodes will place them where memory is left, with no promise | Stated by the user on 2026-12-08 |
| The reserve is 5% of the memory of a node, no less than 500 MB and no more than 8 GiB. The floor is low so that a machine of 1 GB, a Raspberry Pi for one, can still run instances | Stated by the user on 2026-12-08 |
| `memory_bytes` is approximate as a reservation, as the CPU share is. An instance that is killed at 90% of what it reserved is within what is promised. A kill far below that is a matter for whoever runs the machines | Stated by the user on 2026-12-08 |
| The containers together have no memory limit. An instance that reserved is capped at what it reserved, and the reservations of a node sum to no more than its memory less the reserve. An instance that states no memory may use whatever is free, the unused part of the reserve included, and is killed before anything else | Stated by the user on 2026-12-08 |
| A second crash reason tells a kill for the node from a kill at the instance's own limit | Agreed on 2026-12-08 |
| The code stays simple and the documentation states the shortcoming. No mechanism is added for the long tail of cases in which the reserve does not match what a machine holds | Stated by the user on 2026-12-08 |
| Everything else under [Design](#design) | Proposed by the assistant. None of it is confirmed |

The proposals on reservations go back to a discussion on 2026-12-04. The
user asked the questions there and confirmed no answer.

## What exists

| Part | State |
|---|---|
| Capacity of a node | `NodeReported.capacity`: `cpu_count`, `memory_bytes`, `disk_bytes` and `devices`, each device with its kind, the UUID the driver gives, its model and its memory. Read by `lib/nodecapacity` from `/proc/driver/nvidia/gpus` and `nvidia-smi`, at install and every 10 minutes |
| Limits in the container runtime | `ctrd.Resources` (`MemoryBytes`, `CPUs` as whole CPUs, `Pids`) becomes `memory.max`, swap equal to the memory limit, a CFS quota and a pids limit (`buildSpecOpts`, `lib/engine/ctrd/client.go`). Only a Nix build container sets it. The spec the container runner builds (`lib/engine/runner/container.go`) sets none |
| The deployment spec | `ContainerRuntime` holds `dev_shm_size_kb` and `file_descriptor_limit` and no CPU, memory or device field. The form has a Resources section for those two |
| Devices in a container | None. No device node, no CDI, no driver library reaches a container. `containerd/v2/pkg/cdi` (`WithCDIDevices`) is in the module the agent already uses, and it is not called |
| Placement | A user names the one node of a deployment (`dedicated_nodes`). No component chooses a node, so nothing reads a request today. The laws of placement are checked at the write (`deployment_and_scheduling`, `datamodel/entities/core/deployment.dm`) |
| Upgrade strategies | With `RECREATE` the scheduler creates the next instance after the one before is final (`schedulerPass.step`), so two instances of a deployment never run together. With `ROLLOVER` the standby and the serving instance overlap |
| An OOM kill | Read for a build (`oomKilled` reads `memory.events` before the task is deleted). A workload that is killed shows as `CRASHED` with exit code 137 and no reason |
| OOM scores | No code sets one. The unit of containerd states `OOMScoreAdjust=-999` and every container inherits from it: all 48 container processes of the worker of flippingcopilot ran at -998 on 2026-12-08. The agent runs at 0. A container is therefore killed after the agent and almost every other host process today. A container keeps the score it was created with, so after the release that sets scores a container of an earlier release stays at -998 until it is created again |
| The parent cgroup | `/sys/fs/cgroup/opendeploy` holds every container with the defaults: weight 100, no memory limit, no protection. The cgroup tree of that worker is mounted with `memory_recursiveprot`, and the machine has swap |
| Metrics | A sample holds `cpu_throttled_usec`, `cpu_nr_throttled`, `mem_oom` and `mem_oom_kill`. No sample holds a limit, and no GPU is sampled |
| Nix builds on a node | A build container is limited to three quarters of the memory and every CPU of the machine. `nix.conf` names `cache.nixos.org` alone and a flake cannot change it. A Nix store is capped at 15 GB |
| Web UI | The inspector of a node shows the capacity and the GPUs (`lib/nodeCapacity.js`). No page shows what is reserved |

A GPU machine in the cluster therefore runs every workload without its GPU.

## Design

### One message on the deployment

`ContainerRuntime.resources` (field 12), a `ContainerResources` message.
Every field is optional, and a deployment that states none behaves as it
does today.

| Field | Meaning | On the node |
|---|---|---|
| `memory_bytes` | The memory the instance reserves, which is also its limit | `memory.max`, no swap beyond it, `memory.oom.group` so an OOM kill ends the container and not one process of it |
| `cpu_millis` | The CPU the instance reserves, in thousandths of a CPU | `cpu.weight` in proportion. The instance may use idle CPUs beyond it |
| `cpu_limit_millis` | A hard CPU limit, for a workload that must not burst. At least `cpu_millis` | `cpu.max` |
| `devices` | A list of `{kind, count}`, one entry for each kind. The kind is the `DeviceKind` of the capacity | The devices are injected ([Devices](#devices)) |

- **One number for memory.** A limit above the reservation lets one instance
  exhaust the machine, and then the kernel chooses a victim. With the
  reservation equal to the limit no instance takes the memory of another.
  The cost is that memory does not burst.
- **File cache counts.** The cap covers the file cache of the instance, so
  a workload that reads large files from cache reserves for it. The
  containers of the two flippingcopilot nodes held 36 and 64 GB of file
  cache on 2026-12-08, against 46 and 48 GB of process memory.
- **A reservation is approximate, a limit is exact** (stated by the user
  for the reservation). An instance is always killed when it passes its
  `memory_bytes`. On a node whose reservations are full and all in use,
  an instance can be killed some percent below what it reserved, because
  the reserve is a rule of thumb for what the kernel, the agent and the
  proxy hold, and the proxy and the Nix builds are not counted. The kernel then kills the reserving instance that holds the
  most, so the shortfall falls on one instance and is not spread.
- **What a memory reservation is.** The kernel sets no memory aside.
  `memory.max` is a cap, and the reservation is arithmetic of the
  scheduler: every reserving instance is capped at what it reserved and
  the caps of a node sum to no more than its memory less the reserve, so
  each can reach its amount. Memory an instance does not use is free for
  an instance with no cap. Unlike CPU it cannot be taken back at once: the
  kernel first drops file cache, and memory a process wrote to is freed
  only when the process is killed.
- **Protection from reclaim** (agreed). `memory.min` of a reserving
  instance is its `memory_bytes`. It protects the memory the instance
  holds and sets none aside: an instance that reserved 6 GB and uses 2 GB
  has 2 GB protected, and the other 4 GB is free for an instance with no
  cap. When the machine runs short, the kernel reclaims nothing from the
  reserving instance and the pressure falls on the instances that state
  no memory. Without it a node
  that runs short drops the file cache of every instance before it kills
  one, and a reserving instance slows down for that time.
  - `memory.min` is a floor and not a cap: a cgroup may use more, and only
    what is above the floor is reclaimed. It is the request of the kernel,
    as `memory.max` is the limit. One number sets both here, and a later
    `memory_limit_bytes` would raise `memory.max` alone.
  - It is written through the `unified` map of the OCI spec. Each group
    above the instance states the sum of the reservations of the running
    instances below it ([The cgroup tree](#the-cgroup-tree)): the agent
    writes the number into `memory.min` of `opendeploy` and of
    `best_effort` at its start, before a reserving instance starts and
    after one ends. The protection of a child is bounded by that of its
    parent, and with no limit on the containers together every shortage
    is one of the whole machine, so without the sums the protection never
    acts.
  - With the tree mounted as `memory_recursiveprot`, the part of the sum
    that the reserving instances do not use protects the other containers
    of `opendeploy`. That is the amount of unused reservation an instance
    with no cap has borrowed, and it shrinks as the reserving instances
    grow, so the borrowed memory becomes reclaimable as it is wanted back.
  - This is read from the kernel documentation and source, and the step
    that builds it checks it on a VM.
  - **Each instance as a group at the root**, with no parent, was raised
    by the user on 2026-12-08 and set aside the same day in favour of the
    parent. It needs no sum, and no
    container is protected by the unused reservation of another. Its
    costs: every container stands beside the slices of systemd, where no
    other runtime puts containers and which systemd documents as its own;
    the one weight that sets the host against the containers goes, and
    the weights of the instances are scaled to do the same; and the
    fallback sweep of the uninstall, which finds the containers of a node
    by the directory `opendeploy` (`containerCgroup`), finds them by name. The parent was kept.
  - Kubernetes has it since v1.37 as the kubelet setting
    `memoryReservationPolicy: TieredReservation`, with the default `None`.
    Its posts name the cost: protected memory is never reclaimed, file
    cache included, so a node whose requests fill it has no slack and
    kills more. The reserve below is that slack.
- **CPU is a share with an optional limit.** A reservation does not set
  CPUs aside. It is a weight: when the CPUs are contended, each instance
  gets time in proportion to what it reserved, and a CPU the instance does
  not use goes to whoever wants it. The reservations of a node sum to no
  more than its CPUs, so an instance that wants what it reserved gets at
  least that. A hard limit throttles on an idle machine, so it is a field
  of its own. CPUs that no other process may use (a `cpuset`) are not
  planned.
- **The host and the instances that reserve nothing get a fixed small
  share.** Stated by the user on 2026-12-08. The scheduler counts every
  CPU of the node and ignores both. The documentation states: the CPU
  share is approximate, and under contention what is delivered is 90 to
  100% of what was reserved.

  The tree is in [The cgroup tree](#the-cgroup-tree).
- **A device is a count of a kind.** The spec does not name a UUID. A
  deployment that moves to another node keeps its spec. A model or a
  minimum memory can be added to the entry later.
- **A CPU limit without a reservation** is allowed. It caps the instance
  and reserves nothing.
- **Value laws:** `memory_bytes` at least 4 MiB, `cpu_millis` at least 1,
  `cpu_limit_millis` at least `cpu_millis`, a device count of at least 1,
  no kind twice, kinds in ascending order. A deployment that states a
  device states `RECREATE`, since a rollover needs the device twice.

### The cgroup tree

cgroup v2 is one tree for every resource. The place of a group decides both
whom it competes with for CPU and whose memory protection bounds its own,
so the tree is designed for CPU and memory together. The parent `opendeploy`
was agreed on 2026-12-08. The rest of the tree is proposed.

```
/sys/fs/cgroup
├── system.slice          cpu 100             the agent, containerd, sshd (untouched)
├── user.slice            cpu 100             a login session (untouched)
└── opendeploy            cpu 2000            memory.min = sum of every reservation below
    ├── <states CPU>      cpu by cpu_millis   a full node sums to 9,400
    ├── <states CPU>
    ├── <the proxy>       cpu 100
    └── best_effort       cpu 500             memory.min = sum of the reservations below
        ├── <states no CPU>   cpu 100
        ├── <states no CPU>   cpu 100
        └── <a Nix build>     cpu 100
```

- **CPU decides the branch.** An instance that states `cpu_millis` stands
  directly under `opendeploy`. An instance that states none stands under
  `best_effort`, whether it states memory or not.
- **Memory is set on the instance, wherever it stands.** Each group above
  it states the sum of the reservations below it, since the protection of
  a child is bounded by its parent. The agent writes both sums.

| An instance that states | Stands under | `cpu.weight` | `memory.max` and `memory.min` | `oom_score_adj` |
|---|---|---|---|---|
| CPU and memory | `opendeploy` | By `cpu_millis` | `memory_bytes` | 0 |
| CPU alone | `opendeploy` | By `cpu_millis` | None | 1000 |
| Memory alone | `best_effort` | 100 | `memory_bytes` | 0 |
| Neither | `best_effort` | 100 | None | 1000 |
| The proxy | `opendeploy` | 100 | None | -900 |
| A Nix build | `best_effort` | 100 | Its limit of today, no protection | 1000 |

- **The weight of an instance** is `9,400 * cpu_millis / (1,000 * CPUs)`,
  at least 1. `cpu_limit_millis` is `cpu.max` in either branch.
- **The shares under full contention:** a busy host slice takes about 5%
  from the containers, and inside `opendeploy` the instances that state
  CPU hold 94%, `best_effort` 5% and the proxy 1%. An instance then
  receives about 90% of the CPU it reserved. A second busy host slice,
  a login session that computes, takes another 5%.
- **A weight** is a number from 1 to 10,000 that is compared among the
  children of one cgroup alone, and it acts only while those children
  compete. Without the weight on `opendeploy` a busy host slice is
  entitled to half of the machine.
- **The agent makes the two groups** at its start and writes their weights
  and sums. A container is placed by the cgroup path in its OCI spec, and
  its own values are written by the runtime from the `unified` map of the
  spec. A container of an earlier release stays where it was created,
  directly under `opendeploy` with the default weight of 100, until it is
  created again.
- **The proxy** has a fixed weight for now. The user named a reservation
  of its own as the later form.

### Compared with Kubernetes

| | Kubernetes | This plan |
|---|---|---|
| Memory | A request, which the scheduler counts, and a limit, which the kernel enforces. They may differ | `memory_bytes` is both. There is no limit above the request |
| CPU | A request (scheduler and `cpu.weight`) and a limit (`cpu.max`) | The same: `cpu_millis` and `cpu_limit_millis` |
| GPU | An extended resource, a whole count, request equal to limit | The same: a count of a kind |
| Classes | `Guaranteed` (request equal to limit for CPU and memory), `Burstable`, `BestEffort` (nothing stated), derived from the fields | No named class. An instance that states memory is as `Guaranteed` for memory, CPU is as `Burstable` unless the limit equals the reservation, and an instance that states nothing is as `BestEffort` |
| What a class does | Sets `oom_score_adj` and the order in which the kubelet evicts pods when a node runs short, and gives whole CPUs to `Guaranteed` pods under the static CPU policy | Nothing evicts. With no memory limit above a reservation, the instances that reserve cannot exhaust a node together. The instances that reserve nothing can, see [Instances that reserve nothing](#instances-that-reserve-nothing) |
| An instance that cannot be placed | A pod stays `Pending` with an event that names the resource | An instance with the target `PENDING` and the resource |

A separate memory limit can be added later as `memory_limit_bytes`, as CPU
has one. It needs a rule for which instance the kernel kills when the node
runs short, which is what the classes of Kubernetes are for.

### Admission

Stated by the user on 2026-12-08. The first form of this plan was a law that
refused a write by what was free on the node. It was set aside: a report of
a node could break it, a rollover had to be left out of it, and nothing
could wait for a resource.

**At the write.** A deployment that names a node is refused when what it
states exceeds the total capacity the node states at that time:
`memory_bytes` above its memory, `cpu_millis` above 1,000 times its CPUs, or
a count above its devices of the kind. What runs on the node is not read,
and the reserve is not subtracted. Every other write is accepted.

- The refusal names the law and the path of the field, as every law does.
- A node that states no capacity (a node of a release up to v0.0.643 before
  its first report) takes no deployment that states a resource.
- A node whose capacity later falls below a deployment changes nothing for
  the deployment. The next write of that deployment is refused until it
  fits.

**When an instance is scheduled.** The scheduler gives an instance a running
target only if it fits on its node. An instance that does not fit is created
with the target `PENDING` and the resource that was short (memory, CPU or a
kind of device).

| Point | Form | Standing |
|---|---|---|
| What fits | The instances of the node that are not `PENDING` and not final, with the new one, reserve no more than the memory of the node less the reserve, its CPUs, and its devices of each kind | Proposed |
| What is counted | Instances, not deployments. The standby instance of a rollover counts, and an instance that was told to terminate counts until it is final | Proposed |
| The reserve | For memory alone: 5% of the memory of the node, no less than 500 MB and no more than 8 GiB, fixed in the code. The scheduler places reservations up to the rest. It covers the agent, the proxy, the minimal services of the machine and the memory of the kernel. CPU has no reserve, see [One message on the deployment](#one-message-on-the-deployment) | Stated by the user |
| `PENDING` | A value of `InstanceTarget`, written by the scheduler in core. It is not a status: a status is stated by a node, and no node runs the instance | Proposed |
| The node of a pending instance | The node of its deployment, while a user names the node | Agreed |
| The projection of the node | A pending instance is left out. The node receives it when it is given a running target, as it receives a new instance today | Agreed |
| When it is placed | In the block that frees the resource: an instance became final, a deployment stopped or was deleted, the node stated more, or the reserve changed. Those events add the deployments that wait on the node to the pass of the scheduler, which today visits only the deployments a block touched | Proposed |
| The order | Whatever the implementation gives | Stated by the user |
| A node whose capacity falls | Its running instances stay. No instance is placed on it until the sum fits, and the node shows as over-committed | Proposed |

- **Why a pending instance is left out of the projection.** A node holds
  what it runs. An instance in its projection brings the spec and what the
  spec references, and lets the node state a status of it. A node of an
  earlier release would read an unknown target. The cost is that a node
  cannot build or pull the image while the instance waits. Sending it for
  preparation alone is a later change.
- **What a user sees.** The pending instance is in the core tree like any
  instance. The Deployments page states what it waits for and on which
  node, and an agent or a service account reads the same leaf.
- **A rollover that does not fit twice** stays pending while the instance
  before it serves. With a device on a node that has one, that is forever,
  which is why a deployment with a device states `RECREATE`.
- **A device the machine cannot give** is a different outcome. The count
  fitted and the node could not inject the device, so the run fails with
  the crash reason `DEVICE_UNAVAILABLE` ([Devices](#devices)).
- **A scheduler that chooses nodes** creates an instance for every instance
  a deployment asks for. One that cannot be placed is `PENDING` with no
  node and is given a node when the cluster changes. `Instance.node_id` is
  fixed after creation today (`fixed_after_creation`, `instance.dm`), so
  that law becomes "set once".

### Instances that reserve nothing

Every deployment reserves nothing today, so the mixed case is the start.
An instance with no `memory_bytes` has no memory limit of its own.

| Measure | What it does | Kubernetes |
|---|---|---|
| No memory limit on the parent cgroup `opendeploy` (stated by the user) | An instance that states no memory may fill the machine, the unused part of the reserve included. When the machine runs short the kernel drops file cache, that of the agent and the other host services included, and then kills by the scores below. The host can slow down for that time and is not killed | Differs: the `kubepods` cgroup is limited to what the node can allocate, so no pod reaches the memory kept for the system |
| An `oom_score_adj` for every container and for the agent: 1000 for an instance that states no memory and for a Nix build, 0 for an instance that reserved, -900 for the proxy, -999 for the agent as containerd has it | The order the user stated: instances that reserved nothing, then instances that reserved, then the host | The default: 1000 for `BestEffort`, -997 for `Guaranteed`, -999 for the kubelet |
| The cgroup `best_effort` for the instances that state no CPU, with a small fixed weight ([The cgroup tree](#the-cgroup-tree)) | Together they get about 5% when every reserved CPU is in use, and whatever is idle otherwise | The default: the `besteffort` cgroup has the smallest share |
| A memory limit on a cgroup of the instances that state no memory: what the reserving instances leave | They cannot reach the memory that is reserved at all. Set aside by the user's statement that such an instance may use whatever is free | An option that is off by default (`--qos-reserved`, alpha) |

The second and the third are part of step 1 and step 2. The fourth is not
planned.

**When a node runs short.** A reserving instance that asks for memory
inside its reservation receives no allocation error. Its allocation waits
while the kernel reclaims, then the kernel kills the instance that states no
memory and holds the most, and the allocation completes. The scores keep
the agent, containerd and the proxy from being chosen while an instance
is left. The killed instance shows as `OOM_KILLED`
and restarts with the usual backoff.

**What the scheduler does not count** (stated by the user on 2026-12-08):
the agent, the proxy of a node and Nix builds.

| Part | For now | Standing |
|---|---|---|
| The agent and containerd | Under `system.slice`, covered by the memory reserve and the CPU share of the host | Stated by the user |
| The proxy of a node | A container under `opendeploy` that states nothing. It is part of the host in the order of kills, with an `oom_score_adj` of -900, and stands beside the instances that state CPU with a fixed weight. The memory reserve covers it | The order was stated by the user. The rest is proposed |
| A Nix build | A container under `opendeploy` with its own limit of three quarters of the machine. It is treated as an instance that reserves nothing, so under pressure a build is killed before an instance that reserved, and fails as an OOM kill | Proposed |

### Devices

A container is given a GPU through CDI, the Container Device Interface. A
CDI spec on the host names each device and states what a container needs to
use it: the device nodes, the driver libraries of the host as bind mounts,
and hooks that run when the container is created.

| Part | Proposal |
|---|---|
| The CDI spec | Made by the NVIDIA Container Toolkit on the host. OpenDeploy does not write it. From toolkit 1.18.0 a systemd unit (`nvidia-cdi-refresh`) writes `/var/run/cdi/nvidia.yaml` at an install or an upgrade of the toolkit or the driver and at a boot. An older toolkit needs `nvidia-ctk cdi generate` run by hand |
| The host | The NVIDIA driver and the NVIDIA Container Toolkit are prerequisites of a GPU node, installed by its operator, as the driver is today. The toolkit is 1.20.1 or later, the first whose refresh unit also loads the kernel modules and creates `/dev/nvidia-uvm` before a container starts |
| The name of a device | `nvidia.com/gpu=<UUID>`, the UUID the capacity states. The spec holds the names by index and by UUID by default since toolkit 1.15.0 |
| Which device an instance gets | The reconciler chooses when a run starts: the devices of the kind in the order of the capacity, less the ones its running containers hold. It reports the ids in the status of the instance |
| Injection | `cdi.WithCDIDevices(names...)` of `containerd/v2/pkg/cdi` among the spec options of the runner. It reads `/etc/cdi` and `/var/run/cdi` in the process of the agent and edits the OCI spec: the device nodes with their cgroup rules, the mounts and the hooks. No containerd setting is involved. The module `tags.cncf.io/container-device-interface` is a new dependency |
| The hooks | The spec names `/usr/bin/nvidia-cdi-hook` on the host, and runc runs it when the container is created. A hook that fails stops the start of the container |
| A device that cannot be given | The run fails with a crash reason of its own (`DEVICE_UNAVAILABLE`), and the usual backoff applies. This covers a host with no toolkit, a spec that does not name the UUID, and a GPU that left the machine |
| Two instances and one GPU | Not possible in the first step. The scheduler counts whole devices, and `RECREATE` ends one instance before the next starts |

- **The primary does not assign the device.** The scheduler makes the count
  fit before an instance runs, so the choice on the node always succeeds
  while the hardware is there. The primary counts devices and does not name
  them.
- **The node does not state whether it can inject.** A node with a GPU and
  no toolkit accepts a GPU deployment and fails its run with the reason.
  The other form is a field of the device in the capacity, which the
  scheduler reads.
- **The node states the versions of the driver and the toolkit, for
  information alone** (the user, 2026-12-08). They are in its reported
  status, read at the start of the agent and every ten minutes, and nothing
  decides on them. The assistant chose the two fields, the ten minutes and
  the row in the inspector.
- **No new permission in the first step.** The capacity of the node and the
  node access policies bound who takes a GPU: a user who may write a deployment
  on the node may reserve its GPU. A verb as `use_host_mounts` is listed
  under [Open points](#open-points).

### What an image needs

The driver libraries come from the host. An image brings the CUDA runtime
libraries that its framework was built against, and not the driver.

- **Where the driver appears.** The CDI spec mounts each driver file at
  the path it has on the host. On Ubuntu that is
  `/usr/lib/x86_64-linux-gnu`, with `nvidia-smi` at `/usr/bin/nvidia-smi`.
- **An image from a registry** (`nvidia/cuda`, `pytorch/pytorch`) finds the
  driver libraries through the loader cache. The hook `update-ldcache`
  writes `/etc/ld.so.cache` in the container with the `ldconfig` of the
  host, whether the image has one or not.
- **An image built with Nix** does not read that cache: the glibc of
  nixpkgs reads a cache inside its own store path. The flake states where
  the driver is, as `LD_LIBRARY_PATH` or as links under
  `/run/opengl-driver/lib`, the path that CUDA packages of nixpkgs search.
  The path depends on the distribution of the host, so an image is built
  for the hosts it runs on.
- **The hook worked in a Nix image.** The hook writes into `/etc`. In the
  image of the training job, built with nix2container, it wrote
  `/etc/ld.so.cache` and made the links by soname beside the driver files
  (seen on 2026-12-08). A process of the image still does not read that
  cache, so it opens a driver library by its path.
- **Building a CUDA image with Nix** has three costs on a node: CUDA
  packages are unfree and `cache.nixos.org` holds no build of them, so a
  framework builds from source unless a prebuilt package is used
  (`torch-bin`) or the node's `nix.conf` names another cache; the closure
  is several GB against a store cap of 15 GB; and the build container
  takes up to three quarters of the memory of the machine.

### The wire and the formats

- **The spec** is a payload of the write log. A field is added and no
  storage format changes.
- **A worker of an earlier release** ignores the fields and runs the
  workload with no limit and no device. The plan was that the step that
  adds enforcement raises the cluster protocol, so a cluster does not hold
  a limit that one node does not apply. The protocol was not raised
  ([What was built](#what-was-built)).
- **The status of an instance** gains the devices of the run and the crash
  reasons `OOM_KILLED` and `DEVICE_UNAVAILABLE`.
- **Two reasons for an OOM kill** (proposed): `OOM_KILLED` for an instance
  that passed its own limit, and `NODE_OUT_OF_MEMORY` for one the kernel
  killed because the node or the containers together ran short.
  `memory.events` of the container tells them apart: `oom_kill` counts
  every kill in the cgroup, and `oom` counts the times its own limit was
  reached. The second reason is how a reserve that is too small for a
  machine becomes visible without an investigation.
- **`InstanceTarget`** gains `PENDING`, and an `Instance` gains the resource
  it waits for. No node receives a pending instance, so this part needs no
  change of the cluster protocol.
- **The node contract** carries the resources in the instance the core
  hands the reconciler, as it carries the rest of the spec.

## Steps

Each step ends with the backend suite, the frontend tests and a VM run.

| Step | What it builds | How it is checked |
|---|---|---|
| 1. Limits | `ContainerResources` with `memory_bytes`, `cpu_millis` and `cpu_limit_millis` in the proto and `datamodel/entities/core/deployment.dm`, the value laws, the runner setting them, `Resources.CPUs` in thousandths, `memory.oom.group`, `memory.min`, the `oom_score_adj` of every container and of the agent, the crash reasons `OOM_KILLED` and `NODE_OUT_OF_MEMORY`, the Resources section of the form and the `resources` block of the code view, the protocol number | Unit tests of the value laws and of the spec options. A VM case: a container that allocates past its limit is killed and shows the reason, and its cgroup holds the limit and the weight |
| 2. Admission | The law of the write against the total capacity of the node, the memory reserve, the two groups with their CPU weights and the sums of the reservations as their `memory.min`, the target `PENDING` with the resource, the check in the scheduler and the events that wake the deployments that wait, a pending instance left out of the projection, what a deployment waits for on the Deployments page, reserved against capacity in the inspector of a node and on the Nodes page | Unit tests of the law, and of the scheduler for each resource, for a rollover, for a stopped deployment and for a node whose capacity fell. A VM case: a write that exceeds the node is refused, a second deployment that does not fit is pending, and it runs once the first is stopped |
| 3. Devices | `devices` in the spec with its laws, the device row of the law and of the scheduler's check, the choice of a device in the reconciler, `WithCDIDevices`, the devices in the status, `DEVICE_UNAVAILABLE`, the GPUs of a deployment in the form and of a node with their holder | Unit tests of the choice. A VM case with a CDI spec the harness writes for a made-up device (a device node and an environment variable), since the VMs have no GPU. By hand on `cillian-desktop`, with an image from a registry and with a Nix image: `nvidia-smi` inside the container lists the GPU, and a second deployment that asks for it is pending until the first stops |
| 4. The training job | The image of `coflip-server/training-job` with a CUDA framework, the deployment with a device and a memory reservation | The container logs that the framework sees the GPU and runs a small computation on it |

Steps 1 and 2 need no GPU. Step 3 can follow step 1 without step 2 if the
check of step 2 is cut to its device row.

## What was built

Steps 1 to 3, on 2026-12-08, released in v0.0.647.

### What was checked

| Check | Result |
|---|---|
| The backend suite (`go test ./...`) | Passes |
| The frontend tests (`pnpm test`) and build | Pass |
| VM run: a container that passes its memory limit shows `OOM_KILLED`, a second deployment that does not fit is pending and runs once the first is stopped, and the cgroup of a container on the worker holds the limit, the weight and the scores (`cases/container-resources.js`, `test-orchestrator/resourcescheck.go`) | Passes. The full run of 2026-12-08 passed in 32m27s (flows 26m37s), with the three cases and the check of the orchestrator on worker-1: `Container resource check on opendeploy-secondary passed`. The five runs before it stopped for reasons outside this work: three on the host losing its network during a Nix build, one on the host sleeping, and one on a request of a websocket case that never reached the node. The three cases passed in each of the four that got to them |
| VM case: a write that exceeds the node is refused | Not written. The editor refuses it before the write (`resourceProblems`), and the law is covered by its unit test |
| VM case with a made-up CDI device | Not written. The path from `RunnerStatus.devices` to `cdi.WithCDIDevices` is covered by unit tests of the choice, and by the run on `cillian-desktop` below |
| By hand on `cillian-desktop` | Done on 2026-12-08, on v0.0.648 with the toolkit 1.20.2 and the driver 580.196.07. The deployment `training_job` stated one GPU, its run stated the UUID of the RTX 5090 in `devices`, and its container saw the GPU through NVML and ran a kernel on it through the CUDA driver API, with a sample of the result equal to the CPU's (`coflip-server/training-job/gpu_test.py`, standard library alone, no CUDA toolkit in the image). Not run: a CUDA framework in the image, two deployments that want the one GPU, and the device after a restart of the agent |
| A node with cgroup v1 | Not run. A container start is expected to fail there, since the spec of every container holds `unified` keys, and the metrics already need cgroup v2. A fresh install refuses such a machine (asked for by the user on 2026-12-08). The refusal is covered by a unit test alone; the installs of the VM run passed the check on cgroup v2 machines. A node that is already installed is not checked at an upgrade of its agent: the allevia nodes are to be confirmed before they are upgraded, and the work goes on as if they are cgroup v2 |

### Choices made while building

The assistant made these. The user has confirmed none.

| Choice | Why | The other form |
|---|---|---|
| The cluster protocol stays 21 | A protocol mismatch ends the session of a worker (`handleClusterHello`), and the upgrade of its software arrives over that session. A raise would cut every worker off from its upgrade | Raise it and upgrade workers first, or a law that refuses resources on a node whose agent states a release without enforcement. Until then a worker of an earlier release applies no limit while the primary counts its reservations |
| `memory.oom.group` is 1 on every container, not on the reserving ones alone | A kill takes the whole container, and `memory.events` of the container tells a kill at its limit from a kill for the node exactly | Set it for a container that states memory alone |
| The agent sets its own `oom_score_adj` to -999 by writing `/proc/self/oom_score_adj` | An upgrade of the agent replaces the binary and not the unit file | `OOMScoreAdjust` in the unit. What the agent starts on the host inherits -999 either way |
| The capacity law applies to a create and to an update that changes the resources | A deployment on a node whose capacity fell can still be stopped and edited | Check every write |
| A node that states no capacity takes no deployment that states resources | The law has nothing to compare with | Accept it and leave the instance pending |
| The columns `pending_resource` and `runner_devices` are added by an open, with no step of the storage format | Every existing row takes the default, and no payload of the log changes | Format 8 with a conversion |
| A partial index of the instances of a node that are not finalised | The scheduler's count reads them at every placement | Read every instance of the node |
| A pending instance of a deployment that stops, is deleted or moves to another version goes straight to `FINALIZED` | It never ran, so there is nothing to terminate | `TERMINATE` first |
| A node may not state a status or an instance session for a pending instance, and fetches none of its references | The node was never sent it | No check |
| Under `ROLLOVER` the standby counts beside the serving instance | It is the simplest count, and both run at once. Open point 11 | Count a rollover once |
| The device table of a node is in memory, filled from the last status of each instance a runner adopts | No new table on the worker | A table in `secondary.db`. A run that starts fresh in the moment before another runner has adopted could be given a device that runner holds |
| The CPU count of the weight is `runtime.NumCPU()` of the agent | The agent runs on the machine it weighs for | The capacity the node states |
| `RunnerStatus.devices` is cleared when the instance stops and when a start gets no device | The field states what a run holds | Keep the last devices |
| The devices of a deployment in HCL are `nvidia_gpus = <count>` inside `resources` | One kind exists | A `devices` list with a kind |
| The Reserved row of a node is computed in the browser from what the viewer receives | No new leaf of the state trees | A count the primary sends. A viewer who does not see every deployment on the node sees less than the scheduler counts |

### Found while building

- A pending instance with no status and a finalised one that never ran
  needed a label on the Deployments page. A finalised instance with no
  status reads Stopped.
- The uninstall sweep and the metrics sampler read the cgroup path from the
  OCI spec or walk the tree under `/opendeploy`, so the nested
  `best_effort` group needed no change in either.
- A container of an earlier release keeps its cgroup at
  `/opendeploy/<id>`, its weight of 100 and its score of -998 until its next
  run. Nothing recreates it.

## Later

- GPU metrics: utilisation, memory and temperature of each device in the
  node metrics, and the device memory of each container.
- A limit on the size of a volume and of the writable layer.
- A Nix build that respects what is reserved: a limit from what is free on
  the node, and a place in the scheduler's count. The user marked this on
  2026-12-08 as something to return to.
- A reservation for the proxy of a node, as fields of its own or of the
  software of the node.
- `memory.min` for the agent and the proxy, if the host slows down while
  an instance that states no memory fills the machine. The user accepted
  that slowdown on 2026-12-08 and named this as the remedy.
- A share of a GPU for more than one instance.
- Other kinds of device.
- A scheduler that chooses the node of a deployment from the reservations.
- The toolkit and the driver of a GPU node as part of its node profile.

## Open points

1. **One number for memory.** The other form is a request and a limit, as
   Kubernetes has them, with a rule for who is killed when a machine runs
   short.
2. **What the reserve was measured against.** The two flippingcopilot
   nodes (125 GB and 96 CPUs each) held this outside their instances on
   2026-12-08: 0.4 to 1.1 GB in the host services (process and kernel
   memory, file cache left out), up to 0.2 GB in the proxy, and about 4 GB
   of kernel memory that no cgroup is charged for, part of which the
   kernel can free. That is about 5 GB against a reserve of 6.3 GB. No
   small machine was measured, so the floor of 500 MB rests on nothing.
   The law of the write reads the total capacity, as the user confirmed,
   so a deployment between the total and the total less the reserve is
   accepted and never placed.
3. **Whether a deployment must state memory.** A cluster setting could
   require `memory_bytes` on every deployment, which makes every
   reservation hard without the parent cgroup.
4. **A permission for a device.** A verb `use_devices` on the deployment
   kind, checked in `state.SpecAccess` as the host permissions are.
5. **Who installs the toolkit.** The installer could refuse a machine that
   has an NVIDIA driver and no CDI spec, as it refuses a machine whose
   capacity it cannot read.
6. **The device in the state.** If a later reader needs the holder of each
   GPU without the reported stream, the scheduler assigns it in the
   `Instance`.
7. **A rollover of a deployment with a device** on a node with a second
   free device. The first step refuses the strategy outright.
8. **The cache for CUDA builds.** Whether the node's `nix.conf` names a
   second substituter, as a cluster setting or fixed.
9. **`cillian-desktop` has not been rebooted on its new kernel.** The
   machine is Ubuntu 24.04 with an RTX 5090. On 2026-12-08 it was given the
   toolkit 1.20.2 from NVIDIA's apt repository and the driver 580.196.07
   (open kernel modules, `nvidia-driver-580-open` of Ubuntu), in place of
   575.64.03, whose DKMS build had failed for every kernel after 6.14 since
   2026-06-12 and had left the kernel packages half-configured. The module
   was reloaded without a reboot, so the machine still runs kernel
   6.14.0-33. Its next reboot starts 7.0.0-44, which has an initrd and the
   module of the driver and has never been booted there.
10. **Two instances on one GPU.** CDI keeps no record of who holds a
    device, so the same GPU can be injected into any number of containers,
    which then share it with no isolation of memory or faults. The plan
    counts whole devices. A deployment could state that it shares.

11. **A rollover that never fits.** The scheduler could treat it as a
    recreate, or the page could say that the node cannot hold the
    deployment twice.
12. **Preparing a pending instance.** Whether a node builds or pulls the
    image of an instance that waits.

## Sources

The facts about the toolkit, CDI, containerd and nixpkgs were checked on
2026-12-07 against the toolkit's documentation and source
(`docs.nvidia.com/datacenter/cloud-native/container-toolkit`,
`github.com/NVIDIA/nvidia-container-toolkit`), the CDI library
(`github.com/cncf-tags/container-device-interface`), `pkg/cdi/oci_opt.go` of
containerd, and `addDriverRunpath` and `torch-bin` of nixpkgs. Nothing was
run on a GPU machine.

The facts about memory protection were checked on 2026-12-08 against the
Kubernetes posts on Memory QoS for v1.36 and v1.37 (`kubernetes.io/blog`)
and the cgroup v2 page of the kernel documentation
(`docs.kernel.org/admin-guide/cgroup-v2.html`). The option `--qos-reserved`
and the OOM scores of Kubernetes are from memory.
