# Cluster simulator

[clustersim](../../rust/sim/clustersim) produces reproducible synthetic
block logs for testing [replay](../../rust/db/replay) against the Rust
state store and SQLite. A single thread processes events by time and
sequence. Configuration controls cluster size, workload, behaviour
and randomness. A live simulation remains future work.

The file starts with `CSIMBLK1`. Each block has a varint length followed
by its encoding. The simulator uses the [block model](../../datamodel/block/block.dm)
and the datamodel codec. Entity payloads are simplified encodings sized
against a real log. The session union uses one field tagged by its
alternative. Stream state roots are zero. Signature bytes are random,
with configurable lengths. The defaults are 64 bytes per seal and zero
per event.

Each area of the simulation has a separate pseudorandom stream. The
generator uses `xoshiro256**` with a SplitMix64 seed derived from the
configured seed and stream name.

## Architecture

```
Config ──► Sim ──────────────────────────────────────────► sink(Block)
            │  Agenda: events ordered by (time, sequence)        │
            │  handlers: people, rollout, nodes                  ▼
            │      read and change World                   blocklog::Writer
            │      make Write { author, session, group,         │
            │                   changes }                        ▼
            └──► Leader: versions, blocks, heads, seal     check::Checker
```

| Module | Concern |
|---|---|
| `config` | `Config`, its presets, its check, read from and written as TOML |
| `rng` | the random generator and its distributions: uniform, exponential, normal, lognormal, Poisson, weighted choice |
| `agenda` | the queue of timed events |
| `world` | the state the simulation holds: spaces, people, nodes, deployments, instances, secrets, values, assets, invites, the release |
| `bodies` | the payload of each entity type and its encoding |
| `encode` | a writer of tagged fields over the `datamodel` codec |
| `names` | names, paths, addresses and texts of realistic form and size |
| `sim` | the loop, the events, the setup of a cluster, the helpers of a write |
| `people` | sign-in, invites and approval, the working day, the actions of a person, agent runs, secrets, values and assets |
| `rollout` | deployments, builds, the rollout of a version, the life of an instance |
| `nodes` | enrolment, connection blips, failures, releases, reported statuses, chunks and their retention, growth |
| `leader` | versions of entities, the blocks, the branch heads and the seal |
| `blocklog` | the encoding of a block, its strict decoding, the hashes, the file writer and reader |
| `check` | the rules of a log and a summary of it |
| `main` | the command line: `generate`, `config`, `check` |

The simulation drives the world forward and emits writes. The leader turns
writes into blocks. The sink takes each block; the command line writes it to
a file and checks it on the way.

## The config

A TOML file or a preset. Each section states one area. Unknown fields are
refused. `clustersim config --preset NAME` prints a preset as TOML.

| Section | What it states |
|---|---|
| top | `seed`, `start_ms`, `days` |
| `cluster` | spaces, nodes, deployments at the start; secrets, plain values and assets a space; the days of the ramp; new nodes and new people a 30 days |
| `people` | admins, developers, spaces of a developer, actions a day, the working day, the activity of a weekend, the spread of time zones, the days of a session, agent runs a day, steps of a run and minutes a step |
| `actions` | the weight of each action of a person |
| `deployments` | replicas with weights, environment variables, the share of remote images, of service accounts, of draining, writes of a service account a day, minutes of a build |
| `instances` | prepare steps and seconds, drain and stop seconds, crashes a day, the share of flaky deployments and their crashes, restart seconds |
| `nodes` | blips a day and their seconds, failures a year and the minutes of an outage, days between releases and hours of a rollout, hours between reported statuses |
| `chunks` | log chunks an instance and a node a day, the retention of logs, metrics chunks a deployment and a node a day |
| `operators` | the count of operated deployments, the day the operators start, the median and the sigma of the updates a day of a target |
| `leader` | epoch, block interval in ms, events a block at most, the clock skew of an author, the bytes of the seal signature and of an event signature |

Presets:

| Preset | Nodes | Deployments | People | Spaces | Days |
|---|---|---|---|---|---|
| `tiny` | 2 | 4 | 2 | 2 | 3 |
| `small` | 3 | 20 | 2 | 3 | 175 |
| `medium` | 25 (+2 a 30 days) | 400 | 28 (+1) | 12 | 60 |
| `large` | 150 (+10) | 3000 | 146 (+5) | 40 | 30 |
| `xlarge` | 250 (+10) | 5000 | 258 (+5) | 60 | 60 |

`xlarge` adds 40 operators from day 4, each updating its target a median
of 400 times a day with a sigma of 0.8.

## The behaviour model (version 1)

### Setup

1. The genesis write by the root: the system config, the first guard
   key, the default node profile and the primary as node 1, accepted. The
   simulator writes no `ControlWrite`. The primary
   connects: its observed status (by the primary) and its reported status
   (by the node, group 16).
2. The root creates the first admin, approved, with a cluster admin
   grant. The admin creates the spaces.
3. The admin invites people. A person joins as the author `UserInvite`
   (the user, unapproved), and the admin approves with a grant on the
   person's spaces (group 14).
4. The admin makes node invites. A machine asks as the author `NodeInvite`
   (group 9), and the admin accepts it. The primary creates the two TLS
   secrets of the node in space 0, and the node connects.
5. Over the ramp, members of each space create its secrets, plain values,
   assets and deployments.

### People

- A person works in the window of their working day, in their time zone.
  Each day draws a Poisson number of actions and agent runs at uniform
  times in the window. A weekend day scales the rate.
- When a person's session expires, the leader issues a new `UserSession`.
- An action is drawn by weight. Admins alone edit nodes, the node profile
  and grants. The simulator keeps the session for asset ownership.
  User and agent proposals omit it from the header.
- An agent run starts with an invitation and a pending session.
  The owner approves the agent key and the agent activates it. The
  leader records the corresponding session changes separately. The
  agent writes under its own author kind and closes the read session
  if it finishes before expiry. This simulates the sequence and sizes,
  without verifying the exchange signatures.

### Deployments and instances

- A deployment of a Nix flake is built after a deploy: the primary writes
  the built version when the build ends. A remote image needs no build.
- A rollout creates the replicas of the new version, in the write that
  caused it, on the nodes of the placement. Placement is fixed when the
  deployment is created, on the least loaded accepted nodes.
- The node writes the status of an instance (group 5): created when it
  picks the instance up, prepare steps, running. When the new instances
  all run, the old ones drain (for a share of deployments) or terminate,
  stop, and the primary finalises them with the ending `Confirmed`.
- An instance not yet picked up when it is superseded is finalised at once
  with the ending `NeverPlaced`.
- Crashes come at a rate a day, higher for flaky deployments. A crash and
  its restart are two status updates.
- An instance of a deployment with a service account gets an
  `InstanceSession` when it runs. The service account writes assets in that
  session.
- Stopping, starting, restarting, editing the config and deleting a
  deployment follow the same paths.
- Operators: at the start day, for each operated deployment (one replica),
  a member of its space creates an operator deployment in that space, a
  remote image with a service account. The operator's service account
  then updates the target in the session of the operator's instance
  (group 1), a `MODEL_VERSION` value each time, and each update rolls the
  target out. An operator that does not run yet skips its turn.
- A secret, an asset or a deployment that a deployment of its space refers
  to is not deleted; the action then writes nothing.

### Nodes

- A blip: the primary writes the node disconnected, then connected.
- A failure: the node is down for an outage. Its instances wait; when it is
  back, the node reports a reboot, and each instance resumes from its phase
  (a running instance reports the loss and runs again).
- A release: each node upgrades within the hours of the rollout: the node
  update (group 15), its reported status (group 16), and a reconnect.
- A periodic reported status (group 16).
- Log chunks at a rate a node plus a rate a running instance; a daily
  retention deletes the chunks older than the retention, one write a node.
  Metrics chunks a running deployment and a node.
- Growth adds nodes and people at a rate.

### Authors and groups

| Writer | Author | Group |
|---|---|---|
| Genesis, the first admin | `Root` 0 | 0 |
| A person | `User` | 1 (approval 14) |
| An agent | `Agent` | 1 |
| A sign-in | `Node` 1 | 0 |
| A join | `UserInvite` | 0 |
| A node request | `NodeInvite` | 9 |
| An agent session request | `AgentSessionInvite` | 18 |
| The primary's components | `Node` 1 | 0 |
| Instance statuses | `Node` of the instance | 5 |
| A node upgrade | `Node` | 15 |
| A reported status | `Node` | 16 |
| Chunks and their deletes | `Node` | 0 |
| A service account, an operator | `ServiceAccount`, instance session | 1 |

## The leader and the block log

- A version is 1 at a create and one more at each update and delete. A
  write after a delete is a bug of the simulator.
- A block opens at the first write after the last one closed. It closes at
  the open time plus the interval, or when it holds the most events. Its
  time is the time it closes.
- The author time of a write is the time of the simulation less a random
  skew.
- Every write advances the global `write_seq` once. Each affected
  branch hashes its previous digest, branch tag, block sequence, time
  and the ordered pairs of global position and complete event hash.
  The seal holds both heads and the final global position.

## The checker

`check::Checker` reads blocks one at a time and refuses a log that breaks:
block numbers from 1 without a gap, time that does not go back, one epoch, a
non-empty write list, events with a mutation, an author time not
after its block, a session that fits its author, known entity types, the version rules, a payload exactly for a change, and the heads of
the seal recomputed from the events. It sums blocks, events, mutations,
writes by author and group, and creates, updates, deletes and payload sizes
and the longest history by type. `generate` checks as it writes; `check`
reads a file back.

## Determinism

A config gives one log: the same blocks, byte for byte, on one platform. The
distributions use `ln`, `exp`, `cos` and `sqrt` of `f64`, which can differ in
the last bit across platforms; a log from another platform can differ.

## Calibration against the real log

The `small` preset against the log of flippingcopilot (175 days, 3 nodes,
about 20 deployments, 2 people):

- Core events: 3,782 simulated, 2,536 real.
- Reported events: 7,252 simulated, 4,749 real.
- Deployment: 29 creates and 1,428 updates of 724 bytes; real 23 and 1,319
  of 629.
- Instance: 851 creates and 1,751 updates; real 811 and 1,488.
- InstanceStatus: 851 creates and 4,479 updates of 166 bytes; real 702 and
  3,484 of 221.
- LogChunk: 834 creates and 263 deletes; real 941 and 292.
- NodeObservedStatus: 674 updates; real 591.
- User: 35 updates of 4.6 KB; real 41 of 4.4 KB.
- AgentSession: 45 creates, 90 updates; real 74 and 100.

What the simulation does not match:

- A real node writes several statuses in one write (1.33 mutations a
  reported write). The simulator writes one (1.02).
- Real internal secrets are made at more points than the enrolment of a
  node.
- The real log holds conversions (a write of 263 instance creates); the
  simulator has none.

## The logs generated

With seed 1:

| Preset | Blocks | Events | Mutations | File |
|---|---|---|---|---|
| `small` | 10,052 | 11,034 | 12,197 | 4.4 MB |
| `medium` | 191,138 | 201,357 | 247,452 | 70.2 MB |
| `large` | 656,680 | 689,006 | 820,977 | 236.5 MB |
| `xlarge` | 8,877,795 | 9,872,732 | 11,509,788 | 3,705 MB |

The `xlarge` log is made in 112 s with 389 MB of memory. Its deployments
hold 1.2 million updates; the longest history has 162,488 versions.

The `large` log is made in 4.5 s with 89 MB of memory, and read back and
checked in 1.5 s. Most blocks hold one write: at its rate (0.27 writes a
second) a 5 ms block rarely meets a second one. The blocks of 100 writes and
more are the daily retention, when every node deletes its old log chunks.

That simulation used about 150 bytes per seal. In the `large` log the
seals accounted for about 100 MB of the 236 MB and the payloads about
110 MB. For the current two-hash heads and the planned ten-block interval,
see [sparse stream heads](event-log-storage.md#sparse-stream-heads).

## Benchmarks

[Replay](../../rust/db/replay/src/main.rs) streams blocks and reads payloads
on demand. The standard harness groups 1, 10 or 100 blocks into a MatDB
write and syncs each write. Its SQLite `NORMAL` cases take one block per
transaction. The runs `matstate-sync-100` and `matstate-sync-200`
commit each block and sync every 100 or 200 commits. Record blocks per
write and blocks per sync separately.
The [Rust tenant engine](../engineering/refining-the-engine.md#from-an-open-block-to-committed-state)
will commit each accepted tenant block and share syncs across commits.
The [local comparison](../engineering/refining-the-engine.md#performance-and-scale)
used a temporary harness to vary the write size at a fixed sync interval.

Run from the Rust workspace with a generated input file and a fresh
output directory.

```sh
cargo run --release -p replay -- sample.blocks output 16384 1 --compact --retention-days=30 matstate-100 sqlite-normal sqlite-normal-keyed
```

The [retention workload](../engineering/refining-the-engine.md#tenant-data-and-retention)
prunes during writes. Without retention, the harness tests prunes after
the reads. It checks retained records after reopen, runs the same seeded
queries on each store and compares results. Record both elapsed time and
write volume. A write with prunes can also contain adds.

### Historical measurements

The following measurements were collected on 11–12 December 2026
before [format 3 and the page buffer](../engineering/state-file-page-buffer.md).
The early runs committed one block at a time and synced every N commits.
The later retention runs combined N blocks in one write. These are
baselines for repeating the experiments on the current implementation.

#### Local reads and writes

The Mac had 24 GB of memory and 14 cores. The tests used 16 KiB pages,
a state sync every 100 blocks and SQLite WAL with `NORMAL` and
`F_FULLFSYNC`. The small through large tables give the second of two
runs. The xlarge workload ran once, with separate processes per store.
Its 40 operated deployments produced long histories. The maximum was
162,488 versions.

`large` (820,977 elements, 110 MB of metadata and values):

| | State file | SQLite, rowid | SQLite, keyed |
|---|---|---|---|
| Writes | 37.2 s | 48.9 s | 57.9 s |
| File (SQLite with its index) | 130.7 MB | 135.7 MB | 155.6 MB |
| Open, the index made in memory | 0.37 s | | |
| Lookup by key | 5.1 µs | 11.6 µs | 10.0 µs |
| Newest version of an entity | 3.5 µs | 10.8 µs | 8.9 µs |
| Every version of an entity (4.8 a read) | 12.3 µs | 17.8 µs | 9.6 µs |
| Scan of a series from a record number (1,687 a scan) | 230 µs | 232 µs | 873 µs |
| Prune of a version | 89 µs | 81 µs | 109 µs |
| Prune of an entity with its versions | 155 µs | 177 µs | 46 µs |
| Every element read after the prunes | 179 ms | 210 ms | 492 ms |

`medium` (247,452 elements, 34 MB):

| | State file | SQLite, rowid | SQLite, keyed |
|---|---|---|---|
| Writes | 10.0 s | 12.5 s | 14.9 s |
| File (SQLite with its index) | 39.9 MB | 41.7 MB | 47.9 MB |
| Open, the index made in memory | 60 ms | | |
| Lookup by key | 3.9 µs | 10.9 µs | 9.2 µs |
| Newest version of an entity | 3.5 µs | 10.2 µs | 8.3 µs |
| Every version of an entity (7.2 a read) | 14.8 µs | 20.4 µs | 9.5 µs |
| Scan of a series from a record number (560 a scan) | 79 µs | 86 µs | 220 µs |
| Prune of a version | 84 µs | 72 µs | 77 µs |
| Prune of an entity with its versions | 145 µs | 294 µs | 146 µs |
| Every element read after the prunes | 52 ms | 66 ms | 122 ms |

`small` (12,197 elements, 2.5 MB):

| | State file | SQLite, rowid | SQLite, keyed |
|---|---|---|---|
| Writes | 0.52 s | 0.76 s | 0.75 s |
| Lookup by key | 2.6 µs | 6.5 µs | 6.3 µs |
| Every version of an entity (26 a read) | 44 µs | 16 µs | 11 µs |
| Scan of a series from a record number | 10 µs | 12 µs | 22 µs |
| Prune of an entity with its versions | 204 µs | 165 µs | 50 µs |

`xlarge` (11,509,788 elements, 1.94 GB of metadata and values):

| | State file | SQLite, rowid | SQLite, keyed |
|---|---|---|---|
| Writes | 731.6 s | 690.6 s | 816.5 s |
| Writes a block | 82 µs | 78 µs | 92 µs |
| File (SQLite with its index) | 2,247 MB | 2,313 MB | 2,562 MB |
| Open, the index made in memory | 5.86 s | | |
| Lookup by key | 29.5 µs | 14.4 µs | 12.6 µs |
| Newest version of an entity | 7.9 µs | 12.6 µs | 10.9 µs |
| Every version of an entity (5,328 a read) | 11.4 ms | 12.4 ms | 1.68 ms |
| Every version, the 10 longest (68,993 a read) | 129 ms | 162 ms | 22.6 ms |
| Scan of a series from a record number (22,027 a scan) | 10.1 ms | 3.7 ms | 11.6 ms |
| Prune of a version | 146 µs | 220 µs | 221 µs |
| Prune of an entity with its versions (2,839 a prune) | 117 ms | 76 ms | 15.6 ms |
| Every element read after the prunes | 12.7 s | 5.1 s | 7.4 s |
| File after the prunes | 7,065 MB | 2,313 MB | 2,562 MB |
| Free in it | 4,818 MB | 82 MB | 462 MB |
| Peak memory of the process, the log included | 8.9 GB | 8.5 GB | 8.4 GB |

#### Linux throughput and retention

On the flippingcopilot primary, a 96-CPU Linux host with 125 GB of
memory and mirrored NVMe drives, the xlarge workload took 101.8 s with
a sync every 100 blocks. Chunk indexing and changes to encoding reduced
that to 47.4 s. For a sync per block the times were 420.8 s and 344.2 s.
The machine carried other workloads. The profiling run left about 6 GB
in `/var/tmp/matprof-20261211` at the time of measurement.

A separate 18.7 GB log used 400 nodes, 150 developers and 400 simulated
days. It held 44,885,933 blocks. The longest deployment history had
967,475 versions. Retention was 30 days. Both Rust runs retained the
same records as SQLite. These SQLite comparison runs used `FULL`.

| Blocks per write | State file | With compaction | SQLite rowid | SQLite keyed |
|---|---:|---:|---:|---:|
| 10 | 1,773 s | 1,607 s | 1,579 s | 1,593 s |
| 100 | 942 s | 978 s | 720 s | 829 s |

At 100 blocks per write, the state file took 556 s outside batches
with prunes and SQLite by rowid took 555 s. Compaction reduced the
state file from 7,147 MB to 3,472 MB. The ten longest histories took
78 ms each without compaction and 55 ms with it.

At 10 blocks per write without compaction, rewriting data pages on
prune accounted for 17.7% of CPU time and copying chunk lists for 15.6%.
Allocation accounted for about 14.5% and positional writes for 9.1%.
The samples overlap. The current implementation records dead numbers
in chunk metadata and edits affected pages.

### A commit per block on the current engine

Measured on 12 December 2026 on the flippingcopilot primary with the
format 5 code as of 15:34 AEDT plus the two `matstate-sync` runs. One
run each on a loaded node. The log is 120 days from the 400-day config
(18.4 million blocks, 23.8 million elements, 7.4 GB) with retention of
30 days. Every store ended with the held set `8ea2c5cbf434db7b`. The
state file runs used `--compact`. SQLite is by rowid with `NORMAL`, one
transaction per block and the default checkpoint of 1,000 WAL pages.
Raw results are in `rust/bench/results/mid-120d/`, which is local.

| Run | Page | Writes | Written to disk | File |
|---|---|---|---|---|
| State file, sync every 200 | 16 KiB | 317 s | 35.5 GB | 1.82 GB |
| State file, sync every 100 | 16 KiB | 314 s | 51.2 GB | 1.82 GB |
| State file, sync every 200 | 8 KiB | 361 s | 24.8 GB | 1.82 GB |
| SQLite | 16 KiB | 1,407 s | 1.82 TB | 2.18 GB |
| SQLite | 8 KiB | 770 s | 0.94 TB | 2.21 GB |
| SQLite | 4 KiB | 538 s | 0.50 TB | 2.21 GB |

- The sync interval changed write volume and not elapsed time.
- SQLite at 16 KiB checkpointed about every 190 blocks with three
  `fsync` calls per checkpoint. It wrote about 103 KB per block, mostly
  whole pages to the WAL, and spent more time in the kernel than in
  user code. Its write time fell with the page size.
- The state file at 8 KiB spent 141 s in compaction against 75 s at
  16 KiB, with twice the chunks and steps. The remaining write time was
  lower at 8 KiB.
- The state file runs at 4 KiB only while series facts are small. A
  series root has 1,240 fixed bytes and allows 4,096 bytes of facts.
- Read timings varied by about 30% between runs of the same file
  layout. Key lookups took 4 to 6 µs on the state file and 10 to 17 µs
  on SQLite. Scans from a record number took 12 to 15 ms on the state
  file and 9 to 13 ms on SQLite.

A `perf` profile of the 16 KiB run with a sync every 200 blocks
(124,000 samples, shares of process CPU, overlapping):

- `Write::publish`: 27.2%. `prepare` is 16.2%, of which dead numbers
  are 7.0% and the chunk index editor 3.9%. Page checksums are 4.4%.
- `entity::apply` of the replay: 23.4%. `Write::apply` is 12.6%, of
  which reading the record of each prune from the file is 8.9%.
- Compaction: 19.9%. `DeadShare::steps` is 16.3%, nearly all of it
  building chunk readers on each call after a commit. Reading and
  rewriting chunks is about 3.4%.
- The sync: 3.2%, with `fdatasync` 2.2%.

On the 400-day log with the same code, a write of 10 blocks with a
sync took 857 s without compaction (file 3.54 GB, 0.74 TB written) and
1,120 s with it (file 3.14 GB). The code before the page buffer took
1,773 s and 1,607 s. SQLite `FULL` at 10 blocks a transaction took
1,579 s. The commit-per-block runs on the 400-day log were stopped
before they finished.

### Measurements still needed

- Make the compaction check cheap when no chunk qualifies, then repeat
  the commit-per-block runs. Proposed by the assistant, not confirmed.
- Tune SQLite before quoting a ratio: a larger checkpoint interval, and
  the keyed table at 4 KiB. Not measured.

- Repeat the retention workloads with the current engine. Compare
  compaction settings, write volume, allocator cost and history reads.
- Isolate cold opens, memory pressure and page-cache effects. One
  `large` open took 3.28 s and the repeat took 0.37 s. One lookup
  workload averaged 58.9 µs against 6.6–9.7 µs in other runs.
- Measure whether extending the file increases the next sync cost.
  See [page buffer measurements](../engineering/state-file-page-buffer.md#further-measurements).

## Future work

- Payloads in the encodings of the generated types. They need the union and
  map encodings of the codec.
- State roots in the heads.
- Real signatures, and signatures of events.
- A node that batches its statuses into one write.
- Rescheduling the instances of a failed node, eviction, placement that
  changes.
- Space moves, clones, node profiles of more than one, network policies,
  domain policies, ACME, vault and asset directories, grant templates, user
  recovery, node access policies, nix store resets.
- Run the event loop against the clock with a live consumer of blocks.
- Operators of other kinds of entity: long histories of secrets, assets
  or users.
