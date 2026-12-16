# Machine metric sources

The [worker storage guide](../../rust/crates/worker-logs/README.md)
covers import, compaction, time buckets and rates. This supplement
describes the samples the [machine reconciler](../../backend/lib/metrics/)
supplies. The [query contract](../../datamodel/protocols/client/observability.dm)
defines client requests.

## Runner hook points (`lib/engine/runner/container.go`)

- Fresh spawn: `registerSampling(task, runNumber)` after `RunTask` and the
  inbound-address claim succeed, before the STARTING/RUNNING status publish, so
  a run visible as running in the store is being sampled.
- Reattach: `registerSampling(task, currentRunNumber())` after `LoadTask` and
  network recovery succeed. The adopted task never stopped, so this is the
  same run and the same cgroup; counters continue across the agent restart and
  the run number does not increment.
- Deregister: `deleteTask`, which every teardown path (crash, stop, rollover
  candidate failure, adopted-task stop) calls exactly once after the process
  has exited. The crash path then re-enters the spawn path with `run+1` and a
  new cgroup.

## Metrics and sources

### Fast tier (per tick, per registered run)

cgroup v2 files under the resolved cgroup path:

| Metric | File | Kind |
| --- | --- | --- |
| CPU usage, user/system, throttled | `cpu.stat` | counters |
| Memory current, peak (5.19+), breakdown, oom_kill events | `memory.current`, `memory.peak`, `memory.stat`, `memory.events` | gauge + counters |
| Block IO bytes/ops per device | `io.stat` | counters |
| Process/thread count | `pids.current` | gauge |
| CPU/memory/IO pressure (PSI) | `cpu.pressure`, `memory.pressure`, `io.pressure` | gauge (avg) + counter (total stall us) |

procfs via the registered PID (netns-scoped, no `setns` required):

| Metric | File | Kind |
| --- | --- | --- |
| Network rx/tx bytes, packets, drops per interface | `/proc/<pid>/net/dev` | counters |
| TCP connection counts by state | `/proc/<pid>/net/tcp`, `/proc/<pid>/net/tcp6` | gauge |
| Open file descriptor count | `/proc/<pid>/fd` (dirent count) | gauge |

Host-network runs get no network or TCP metrics: they share the host
namespace, so per-container attribution does not exist without eBPF, which is
out of scope. The sampler records the omission rather than host-wide numbers.

### Slow tier: volume usage

| Metric | Source | Kind |
| --- | --- | --- |
| `volume_bytes` | walk of `{dataDir}-volumes/{volumeID}`, the sum of allocated blocks | held |
| `volume_inodes` | the same walk, a count of entries | held |

A volume is a plain host directory bind-mounted into the container, so
nothing keeps a running total for it: the kernel has no size for a directory
tree, `statfs` on the mount reports the whole host filesystem, and a cgroup
counts IO, not space held. The agent walks the directory. The walk is
`lib/metrics/volume.go`.

**What a walk counts.** One `lstat` per entry and no file contents, so the
cost follows the number of files, not their size. Bytes are allocated blocks
(`st_blocks` × 512, what `du` prints), so a sparse file counts what it holds.
Directories and symbolic links count as entries; a link is not followed. A
file with several hard links counts once. A directory on another device (a
mount inside the volume) is skipped. An entry that vanishes during the walk
is skipped.

**Which directories.** Every directory in the volume root whose name is a
volume id, listed every 30 seconds. That includes a stopped deployment's
volume. A directory the volume sweep has removed drops out at the next
listing. A volume id is the id of the deployment that first held the volume.
For a deployment with no `volume_id` it is the deployment's own id (see
[The volume id](engine.md#the-volume-id)).

**Whose reading it is.** A walk belongs to a volume directory. Its reading is
given to the deployment that holds the volume when the reading is used, not
to the deployment whose id is the directory name. The sampler asks
`runner.VolumeSweeper.Holders` for the holder of each volume
(`metrics.VolumeHolders`, passed to `RunVolumes`):

- Once the node has its live list, the holder of a volume is the live
  deployment the list pairs with it.
- Until then, the holder is a deployment with an instance on the node whose
  pinned config resolves to the volume.
- A volume with no holder has no reading. Its directory is one the sweep is
  about to remove, or one of a stopped deployment on a node that has not
  reached the primary since it started.

A volume that passes to another deployment keeps its last reading. The live
answer lists the reading under the new holder at once, and the sampler writes
it once more on a row of the new holder.

**When.** A new directory is measured at the listing that finds it. After
that each volume is measured every 30 minutes (`metrics.VolumeInterval`) on
its own slot: the 30 minutes are offset by a spread of the volume id, so
the walks of different volumes do not land together. The first listing runs
one minute after the agent starts, and measures every volume once in id
order. The slot that follows a measurement is always at least 15 minutes
later.

**Bounds.** One walk runs at a time. A walk pauses after every 2048 entries
for as long as those entries took (at most 200 ms), which halves its share
of a core and of the disk. A walk that runs longer than 10 minutes is
abandoned: the volume keeps its earlier reading, a warning is logged once,
and the next slot tries again.

**How a reading is stored.** A reading is not a row of its own. On the tick
after a walk, the sampler writes the reading on the sample of one run of
the deployment that holds the volume (the lowest key when several are
registered), and on no other row. Almost every row therefore has no volume. A deployment with no
running container has no row to carry a reading, so its history has a gap
while it is stopped; the live answer below still lists it.

Not built: the usage of a container's writable snapshot layer, and project
quotas. Project quotas (ext4 `project`, XFS `prjquota`) would give the same
numbers without a walk and would also allow a size limit per volume, but
they need the filesystem feature and a mount option that our nodes do not
have, so a walk stays the fallback either way.

## Node metrics

### Sampler

`metrics.RunNode` reads the host once at start and then on every aligned
10 s tick. Every read is a file under `/proc` or one `statfs` call. Nothing
is spawned and no directory is walked. A part that cannot be read is absent
from that sample and the rest is still written.

| Part | Source | Fields |
|------|--------|--------|
| CPU | `/proc/stat`: the `cpu` line, and a count of the `cpuN` lines | `cpu_usage_usec` (user, nice, system, irq, softirq, steal), `cpu_user_usec` (user, nice), `cpu_system_usec` (system, irq, softirq), `cpu_iowait_usec`, `cpu_steal_usec`, `cpu_count` |
| Load | `/proc/loadavg` | `load1`, `load5`, `load15` |
| Memory | `/proc/meminfo` | `mem_total`, `mem_available`, `mem_free`, `mem_cached` (Buffers plus Cached), `swap_total`, `swap_free` |
| Pressure | `/proc/pressure/{cpu,memory,io}` | the `psi_*` names of the run table |
| Network | `/proc/net/dev` | `net_{rx,tx}_{bytes,packets,dropped}` |
| Disk IO | `/proc/diskstats` | `io_{read,write}_{bytes,ops}` |
| Filesystems | `statfs` | `fs_data_*`, `extra_filesystems` |

CPU ticks are converted to microseconds at the fixed `USER_HZ` of 100, so the
CPU counters have the unit of the run table and a rate divided by 1e6 is
cores. Idle time is not stored; `cpu_count` gives the capacity.

Network and disk IO count physical devices only: an interface with a
`/sys/class/net/<if>/device` link and a block device with a
`/sys/block/<dev>/device` link. That leaves out loopback, veth pairs, bridges
and tunnels, and partitions, device-mapper, md and loop devices, so a byte is
counted once however many virtual layers it crosses.
