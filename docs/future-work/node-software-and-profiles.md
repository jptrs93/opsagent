# Node software and node profiles

Proposal and implementation plan from 2026-12-07. The user stated the
direction and agreed with the recommendation that day. The assistant
investigated the code and wrote the design and the plan.

Parts 1 to 8 are built, and the node profile is built too, with the SSH
section as its one section. The work was released in v0.0.644 on
2026-12-07, with everything built since v0.0.643. The built form is
in
[api.md](../engineering/api.md#the-software-of-a-node) (and its
[Storage format 7](../engineering/api.md#storage-format-7)),
[engine.md](../engineering/engine.md#the-software-of-a-node) (and its
[Node profiles](../engineering/engine.md#node-profiles)), api.md's
[Node profiles](../engineering/api.md#node-profiles),
[networking.md](../engineering/networking.md),
[frontend.md](../engineering/frontend.md),
[deployments.md](../product/deployments.md) and `upgrade_log.md`. The
sections below keep the design as it was written, with what each part
built and where it differs.

v0.0.644 is a required release (stated by the user on 2026-12-07). The
release after it removed the conversion to storage format 7, the worker
conversion to format 5, `seedLocalNode` and the sweep of the proxy
container of an earlier release, which the sections below still describe
([Required release v0.0.644](../engineering/api.md#required-release-v00644)).

The node profile was reworked on 2026-12-08, after its first use on a
cluster: groups in its SSH section, a sudo section, and the profile edited
as code ([The rework of 2026-12-08](#the-rework-of-2026-12-08), released in
v0.0.648). Where an earlier section names `SshAccount`, `accounts` or
`ssh_missing_accounts`, the built form is that section.

The statuses of a node were reworked after a review, the same day
([The statuses of a node](#the-statuses-of-a-node), built and not
released). Where an earlier section names `reported.software`,
`reported.profile` or `profile-applied.bin`, the built form is that
section and
[api.md](../engineering/api.md#the-statuses-of-a-node).

## Decisions

| Decision | Standing |
|---|---|
| The system deployments `opendeploy` and `opendeploy-net` are deleted as deployments. Each is a special case with a path of its own | Stated by the user |
| The node states the wanted version of each with its hash. Later it states containerd, runc and the log compactor | Stated by the user |
| A node profile entity holds the configuration of the machine that a reconciler applies. The first version holds one small part | Stated by the user |
| A node enrolment creates no deployment | Stated by the user |
| The migration rewrites the whole history, so that the system deployments and their instances never existed. Losing the logs and the metrics from before is acceptable | Stated by the user as the preference |
| The logs of the two are written as deployment 0 and deployment 1, and the UI selects them by the name of the node | Stated by the user |
| The work ships with everything built since v0.0.643, and what that work built is reworked where the two overlap | Stated by the user |
| The software is stated on the node, for the agent and for the proxy, and not in a profile | Recommended by the assistant, agreed by the user |
| The rewrite keeps every block and write number, as storage format 7 | Recommended by the assistant, agreed by the user |
| A profile is an optional reference from the node, with no policy entity and no built-in default. It is a second step with no format change | Recommended by the assistant, agreed by the user |
| Node groups are not part of this change | Recommended by the assistant, agreed by the user |
| At a rollout of the release, the highest deployment id of a cluster is not the id of a system deployment. So no id of a removed deployment is given again | Stated by the user, as a guarantee |
| The id of a removed instance is given again, and a worker deletes the statuses it holds of the removed instances | Chosen by the assistant |
| An upgrade needs `update` on the node, with no permission of its own | Chosen by the assistant. Asked, not answered |
| The ids of deployments and of instances start at 2. Deployment 1 and instance 1 are the proxy on every node and are no entity | Chosen by the assistant |
| The cluster protocol stays 21 and the worker database stays format 5 | Chosen by the assistant. Neither was released |
| The conversion of a worker drops its stored projection | Chosen by the assistant |
| The conversion also removes the node fields and the node status that only releases up to v0.0.643 wrote | Chosen by the assistant |
| The conversion removes a network policy that names a system deployment whole, and drops the field of `SystemConfig` that held the address of the enrolment listener | Chosen by the assistant while building |
| The conversion refuses a grant that names system deployments alone, and a member node with no system deployment | Chosen by the assistant while building |
| `POST /v1/releases` needs no permission beyond the session | Chosen by the assistant while building |
| After the conversion a node states its software with no hash, so the node installs no release it does not hold | Chosen by the assistant while building |
| A profile is written with the verbs of the `cluster` kind and seen with `cluster:view`. A change of `Node.profile` needs `update` on the cluster beside `update` on the node | Chosen by the assistant while building |
| The keys of a profile are listed for each account, and a mode says whether they are added to the account's own keys (`ADDED`) or are the only keys sshd accepts (`EXACT`); a new profile starts on `ADDED`; the node never edits a file in a home; the profile creates no account and the node states a listed account the machine does not have | Recommended and agreed |
| `ADDED` reads the profile's file of the account, then `.ssh/authorized_keys .ssh/authorized_keys2`; `EXACT` reads that file alone and sets `AuthorizedKeysCommand none`, which `sshd -T` must show | Recommended and agreed |
| A missing account is stated as `ssh_missing_accounts` beside `ssh_failure` and is no failure; the node looks it up with `os/user`, so an account from LDAP is reported as missing | Chosen by the assistant while building |
| The value laws: no account twice (`accounts_unique`), a POSIX account name of at most 32 characters (`user_is_an_account_name`), an account lists a key (`has_a_key`), no key twice in an account (`keys_unique`), no control character (`keys_one_line`), and an `EXACT` section that refuses passwords lists an account (`exact_needs_a_way_in`); an `ADDED` section may list none | Chosen by the assistant while building |
| A section, a profile or a reference that is removed, and an eviction, remove the files the node wrote, so sshd returns to the machine's own configuration | Chosen by the assistant while building |
| The drop-in `00-opendeploy.conf` and a keys file for each account in `/etc/ssh/opendeploy_authorized_keys/`, the file of an account the profile drops removed; `sshd -t`, then `sshd -T` must show the values; a failure puts the files back; the node rewrites a file changed by hand within 30 seconds and tries a failed version again after 5 minutes | Chosen by the assistant while building |
| Every desired state carries the profile, and the node keeps what it applied in its data directory | Chosen by the assistant while building |
| The delete of a profile a node references is refused | Chosen by the assistant while building |
| A profile is edited as code, in HCL, and a literal syntax of the data model language is deferred | Stated by the user on 2026-12-08 |
| The profile has a sudo section for passwordless sudo | Asked for by the user on 2026-12-08; the assistant recommended a section of its own |
| The SSH section lists groups, each a list of users and of keys | The user proposed pairs of users and keys and left the choice to the assistant, who recommended them; the user did not object |
| `users` is a list in the field number `user` had, so no stored profile is converted; a key stays `{key, comment}` in the entity and is one line in the code | Chosen by the assistant while building |
| An account may be in several groups and takes the keys of each; the law that no account is listed twice is retired | Chosen by the assistant while building |
| The sudo section adds a rule and removes none; the file is `/etc/sudoers.d/zz-opendeploy`, checked by `visudo -c -f` before it is in place; an empty list is a section that grants nothing | Chosen by the assistant while building |
| One list of missing accounts for both sections (`missing_accounts`), and a failure part of its own for sudo (`PROFILE_SUDO`) | Chosen by the assistant while building |
| The code always prints `password_authentication` and `mode`, and the editor wraps long lines so the comment of a key is seen | Chosen by the assistant while building |

## What the code held before the change

### A system deployment is an identity

- No field marks a system deployment. It is a deployment in space 0 named
  `opendeploy` or `opendeploy-net` (`lib/engine/internaldeploy`).
- Its spec is a container spec in shape only. The image name `opendeploy`
  is a sentinel that selects the release preparer and the systemd runner.
- About 33 backend files outside tests branch on the identity, with 11
  frontend files and 4 files of the VM suite.

| Area | What branches on the identity |
|---|---|
| Creation | `EnsureSystem` and `EnsureNetproxy` at every start of the primary, `Engine.systemDeployments` in the block of an accept |
| Laws | The reserved image, protected host paths, a self deployment that cannot stop, a spec that may change its version alone, host port 53 |
| Delete, move, evict | A delete only while the node has no connection, no move, the delete in `Engine.nodeEvicted`, the exposure of a node |
| Access | No create in space 0, the built-in node access policy `SYSTEM`, space 0 hidden from the spaces a node runs |
| Network | The address of the proxy is derived from the id of its deployment (`Prefix.InboundAddr(0, id, 0)`), and the fold scopes its routes to every node |
| Engine | The choice of preparer and runner, the reattach of the agent, no rollover, no `resolv.conf` for the proxy |
| Logs | The log of the agent is authorised by `view_logs` on the self deployment of the node |
| Browser | The merged rows of the Status page, the group upgrade overlay, the version of the install command of an invite |

### The upgrade

- A user changes the version of a system deployment, one node at a time. The
  browser runs the rollout: workers first, the primary last.
- The node downloads `opendeploy-linux-<arch>` of the release from GitHub.
  **It checks no hash.** `docs/product/todo.md` lists this.
- The agent points a symlink at the new binary and restarts its unit. A
  binary that fails to start is not rolled back.
- The image of the proxy is built on the node from the same binary.
- containerd and runc are pinned in `lib/runtimebin` with their hashes, and
  follow the binary of the agent, not a deployment.

### Logs and metrics

- Every record of the WAL and every parquet row holds a node id. The file
  name holds it (`_n<node>_`) and so does `log_files.node`.
- **The log of the agent holds node 0.** Its writer sets no node
  (`lib/log/system.go`).
- The deployment id is the directory of a file and not a column of a row.
- The agent already writes its log as deployment 0. The log manager skips
  the self deployment.
- The proxy writes its log under the id of its deployment, which differs on
  each node.
- A log query names a deployment, and a node when the deployment is 0. The
  primary sends the query to one node, and that node answers from its files
  by the deployment id.
- Deployment 1 and instance 1 exist in every cluster: the first start of a
  primary creates its `opendeploy` deployment first. Deployment 1 holds no
  log and no metrics, because the agent logs as 0 and is not sampled.

## The design

### The node

```
type Node {
    ...
    software@8: ?type NodeSoftware {
        agent@1: type Release {
            version@1: NonEmptyString
            // of the release binary of the architecture of the node
            sha256@2: ?Hash
        }
        net@2: Release
    }
}

type NodeReported {
    ...
    software@8: ?type RunningSoftware {
        agent@1: type Running {
            version@1: NonEmptyString
            sha256@2: Hash
            // the last wanted release the node failed to run
            failed@3: ?type { version@1: NonEmptyString, reason@2: string }
        }
        net@2: ?Running
    }
}
```

- `software` is stated by a user, as `operator` is.
- A member states it. A node that waits for an accept states none.
- A write that changes a version states its hash. A hash is absent only on
  a node the conversion wrote.
- The agent and the proxy are two versions. A restart of the proxy
  interrupts ingress and a restart of the agent does not.
- containerd, runc and the log compactor are further fields later. Each is
  additive.
- No deployment is in space 0. A value law of a deployment states it and
  replaces every rule of the identity.

### The writes

| Write | Form |
|---|---|
| Upgrade | An update of the `Node` in the group of entity writes that changes `software`. `laws.nodeChange` allows it for a member |
| Accept | The update that makes the node a member states `software`. The browser states what the node of the primary states |
| The first node | `pq.CreateCluster` writes the node of the primary with the release and the hash of the binary the installer installed |
| Report | The node states `reported.software` in its report (group 15) |

The versions a user may choose come from `POST /v1/releases`, which lists
the releases with the hash of each architecture from `sha256sums.txt`. It
replaces `POST /v1/deployments/versions` and is a check beside a write.

### The node side

- The projection of a node holds its `Node` whole in the leaf
  `[3, node, 8]`. The core reads `software` there, also from the tree it
  stored. No leaf is added.
- `DesiredState` holds `software` in place of two instances.
- **The agent** is upgraded outside the instance engine. When the wanted
  version differs from the running one, the reconciler downloads the
  release, checks the hash, moves the symlink and restarts the unit. The
  running version is the version of the binary. A failure is reported.
- **The proxy** runs through the runner of containers. The reconciler
  builds its instance from `software.net` and the fixed spec of
  `internaldeploy.NetproxySpec`, as deployment 1 and instance 1. The core
  states no status of instance 1 and reports it as `reported.software.net`.
- A node whose state holds no `software` leaves what runs.
- The address of the proxy is `Prefix.InboundAddr(0, node id, 0)`. Space 0
  holds no deployment, so the slot is free. The fold derives the routes of
  the proxies from the members.
- A running container holds a `resolv.conf` that names the old address. The
  file is on the host and is mounted read-only into the container, so the
  reconciler rewrites each file in place when the address changes.

### Logs and metrics

| Component | Stored as | Change |
|---|---|---|
| Agent | Deployment 0 | Its writer states the id of the node |
| Proxy | Deployment 1 | Follows from its instance |

- A log query states a deployment, or a node with one of two components.
  The numbers 0 and 1 stay inside the storage.
- The permission is `view_logs` on the node.
- The Logs page lists the nodes by name beside the deployments.
- The proxy is sampled as deployment 1 and shown on the tab of its node on
  the Metrics page.
- Deployment 0 means every deployment in a query of the metrics store. The
  agent is not sampled, so nothing collides.

### What is lost

- The version list of a deployment as the record of who upgraded what.
- The statuses of an instance for the agent (preparing, running, crashed
  with a pid).
- The logs and the metrics of the proxy from before the change.

## What the work since v0.0.643 built, and its rework

Nothing built since v0.0.643 runs on a cluster. So it is changed in place,
with no step from its form to the new one.

| Built since v0.0.643 | Rework |
|---|---|
| Cluster protocol 21 | Kept. The messages change inside 21 |
| Worker database format 5 and `convertFormat4` | Kept as format 5. The one conversion from format 4 takes the new steps ([The worker database](#the-worker-database)) |
| `migrations.sql` of the primary: `nodes.invite`, the dropped request times, `host_addresses_unknown`, `architecture`, `capacity` | Removed. The conversion to format 7 creates every entity table in its final form |
| `Engine.systemDeployments` in the block of an accept | Removed. The accept states `software` |
| `Engine.nodeEvicted` | Deletes no deployment. The rest stays |
| Rule 10, a node that holds deployments of a user | Reads every deployment placed on the node |
| Rule 8, the delete of a deployment whose node has no connection | Loses its case for a system deployment |
| `GROUP_RULE_MOVE_SYSTEM_DEPLOYMENT` (25), the laws `LawDeploymentSelfStaysRunning` and `LawDeploymentSelfNotRestarted` | Removed |
| The report of a node (group 15) and `NodeFacts` | `reported.software` is one more fact. `NodeStatus.opendeploy_version` is removed |
| The node contract (`DesiredState`) | Holds `software` |
| The reconciler that waits for its first snapshot | Unchanged. It is what keeps the old proxy container running until the primary follows |
| `seedLocalNode`, the seed of the primary's `secondary.db` | Unchanged. It runs after the conversion, so it seeds no status of a removed instance |
| The install command of a node invite, which reads the version of the primary's self deployment | Reads `software.agent` of the node of the primary |
| The architecture a node reports | Selects the hash the browser states for the node |
| `NodeLifecycleStatus.EnrollmentRequestExpired`, the reserved tags 3 and 6 of `Node` and 5 of `NodeReported` | The conversion removes them from every payload, and restates an expired request as cancelled. The status value is retired |
| The agent manual and its rollout recipe | Restated as a write of the node |
| `upgrade_log.md`, the entry of the next release | Restated ([The rollout](#the-rollout)) |

## The conversion to storage format 7

### Precedent

| Conversion | What it did |
|---|---|
| Format 3 and 4 (v0.0.638) | Rewrote every historical payload to its final form, and restated every entity of a retired type as another type |
| Format 5 (v0.0.639) | Dropped entities with every write to them, numbered the blocks again, computed every hash |
| Format 6 (v0.0.641) | Deleted mutation rows in place, left events with no mutation, rebuilt the tables, sealed again |

Each made a copy of the database, ran in one transaction, and ended with a
check that left the database at the old format when a table differed. Each
was removed in the next release.

### The steps

`pq/convert_format7.go`, called by `pq.Open` for a database of format 6.

1. Copy the database to `<db>.pre-format-7`.
2. Verify every seal. Since 2026-12-07 the conversion first moves the time
   of the events of each block to the block and verifies with the hash of
   format 6 ([api.md](../engineering/api.md#storage-format-7),
   [event-log-storage.md](event-log-storage.md#the-time-of-a-block)).
3. Find the system deployments by identity, and with them their instances,
   the statuses of those instances and their chunk records.
4. Stop when deployment 1 or instance 1 is not among them.
5. Stop and name the entity when a deployment of a user references a
   removed deployment.
6. Delete every mutation of the found entities, in both streams.
7. Remove the built-in node access policy `SYSTEM` with every write to it.
8. Remove every reference to a removed deployment from the grants and the
   network policies.
9. Rewrite every payload of a `Node`:
   - a member states `software` with the last version of its two
     deployments and no hash;
   - tags 3 and 6, and tag 5 of `reported`, are left out;
   - an expired request is cancelled.
10. Rewrite every payload of a `NodeStatus` without `opendeploy_version`.
11. Keep every `block_seq`, every `write_seq` and every event. An event
    that lost every mutation stays as an event with no mutation.
12. Drop every entity table and create it from the schema. Rebuild the
    tables from the log. Seal every block again.
13. Remove the row of `log_size`, so the open measures the log.
14. Check: every table equals its form before, less the removed rows and
    the removed columns, and plus the `software` of the nodes. Stamp
    format 7.

The numbers are kept because `block_seq` is in the metadata of every entity
and in the payloads that state an applied block. Numbering again would
rewrite all of them.

### Tests

- A fixture `pq/testdata/format6.sql` of a log that v0.0.643 wrote: two
  nodes with their system deployments, an upgrade of each, an evicted node,
  an expired request, a grant that names a system deployment.
- The log holds no mutation of a removed entity, and `pq.VerifyLog` passes.
- The tables equal a rebuild from the log
  (`statetest.AssertRebuildReproducesSnapshot`).
- A table that differs leaves the database at format 6.
- A block whose events are of different times is refused.
- A payload that the validation of this release refuses is stated again
  as it is. Found on 2026-12-07 with a copy of the flippingcopilot
  database, whose first settings are from before `auth.require_passkey`:
  the conversion validated each payload it restated and stopped there.
- A database whose deployment 1 is a deployment of a user is refused.
- A second open converts nothing.

### What it costs

- **A required release.** The release after removes the conversion and
  refuses a database below format 7.
- **A new directory in the backup bucket.** The seals change, so the
  replicator writes `format7/` from block 1 and removes `format6/` once it
  is covered. A backup of format 6 is restored with v0.0.643.
- **The id counter of instances.** A counter is the highest id in the log
  plus one. The newest instances at the conversion are the instances of the
  upgrade that brought the nodes to the release. So the ids of those
  instances are given again. A node holds a status by the id of its
  instance, which is why a worker deletes the statuses of the removed
  instances.
- **The id counter of deployments** does not fall back: the highest
  deployment id is not the id of a system deployment, as the user
  guarantees. The conversion does not check it.
- **The logs and the metrics of the old proxy** stay on each node under the
  id of its removed deployment, which no deployment is given again. No page
  reaches them, and retention removes them.
- **The archive bucket.** The objects of the removed deployments stay, with
  no chunk record that names them.
- **The upgrade history** of the agents is lost from the log.

### The other form, set aside

One ordinary block deletes the system deployments and states the software
of each node, with no format change. The deleted deployments, their
instances and their statuses then stay in the tables for good, and the
history of every cluster holds deployments in space 0. Signatures on events
will end the ability to rewrite, and two clusters exist today.

## The worker database

`convertFormat4` in `storage/secondarydb/sq` takes a database of v0.0.643
to format 5 in one transaction. It gains two steps:

1. It reads the system instances from the cached instances, by identity,
   and deletes their statuses.
2. It deletes the stored projection. The tree of v0.0.643 holds the system
   instances and no `Node` leaf.

After step 2 a worker has no stored state until its first session. It
touches nothing on the machine until then: the containers and the old proxy
container keep running, and a container that stops is not started again.

The node of the primary has no `secondary.db` on v0.0.643. `seedLocalNode`
creates it after the conversion of the primary, from tables that hold no
removed instance.

## The plan

Each part was a commit on `main`, in an order that kept the tree building,
until everything since v0.0.643 was squashed into one commit.

Built: Parts 1 to 8. Where the code differs from the plan:

- Step 8 of the conversion removes a network policy that names a system
  deployment whole, and does not take the reference out of it. A grant left
  with no deployment is refused.
- The conversion also drops the field of `SystemConfig` that held the
  address of the enrolment listener.
- `POST /v1/deployments/versions` stays for the deployments of users. Its
  releases of a system deployment (field 3) are reserved.
- Part 7 removed the group upgrade overlay and the merged rows of the
  Deployments page in place of changing them. The upgrade is
  `components/nodeSoftwareOverlay.js` on the Nodes page.
- Part 8: `testing-vms/test-orchestrator` is unchanged; the mock releases
  already publish `sha256sums.txt`.
- Verification: the conversion was not run on copies of the flippingcopilot
  databases. The SSH agent refused to sign.

### Part 1: the model

- `api-contract/model/nodes.proto`: `Node.software`, `NodeReported.software`,
  the removal of `opendeploy_version` and of the expired status.
- `api-contract/model_node_contract.proto`: `software` in `DesiredState`,
  the running software in `NodeFacts`.
- `datamodel/entities/core/node.dm`, `deployment.dm`, `reconciliator_contract/contract.dm`,
  `wire/write.dm`.
- `apigen`: the value laws of `NodeSoftware`, the law that no deployment is
  in space 0, the removal of the laws of the identity
  (`value_laws_deployment_ext.go`, `law_table_ext.go`).
- `lib/laws/local.go`: `nodeChange` allows a change of `software` for a
  member, requires it of a member, and requires a hash where a version
  changes.

### Part 2: the primary

- `pq.CreateCluster` and the installer: the software of the first node.
- Remove `deployments.EnsureSystem`, `EnsureNetproxy` and their calls in
  `app/primary/runtime.go`.
- Remove `Engine.systemDeployments` and the deployment part of
  `Engine.nodeEvicted`. Rule 10 reads every deployment.
- Remove the identity from `lib/deployrules`, `state/deployment_rules.go`,
  `state/move_deployment.go`, `state/deployment_ingress.go`,
  `state/write_policies.go`, `domain/nodes`.
- Remove the built-in node access policy `SYSTEM` and the space 0 case of
  `lib/nodeaccess`, `viewscope` and `lib/authz`.
- `pq/materialise.go`: the ids of deployments and of instances start at 2.
- `POST /v1/releases` in place of `POST /v1/deployments/versions`.
- Tests: the engine tests of an upgrade, an accept with and without
  `software`, an eviction; `statetest` helpers.

### Part 3: the projection and the network

- `lib/projection/fold.go`: the routes of the proxies from the members, no
  `netproxy` flag on an instance route.
- `lib/network`: the address of the proxy from the id of the node
  (`manager.go`, `filter.go`, `hostports.go`, `audit_state.go`,
  `nft_linux.go`).
- Tests: the fold tests of a member that joins and leaves, the address
  tests.

### Part 4: the node

- `app/secondary/core`: `software` from the `Node` leaf into
  `DesiredState`, `reported.software` in the report, the status of
  instance 1 kept out of the instance statuses.
- `app/secondary/reconciler`: the upgrade of the agent with the hash check
  (from `runner/opendeploy.go` and `prepare/opendeployrelease`), the
  instance of the proxy built from `software.net`, the rewrite of
  `resolv.conf`.
- `lib/engine`: remove the self runner and its reattach from the operator.
  The runner of containers keeps its branch for the proxy.
- The sweep removes the proxy container of the old form at the first
  snapshot, as it removes any container with no instance.
- Tests: the reconciler tests of an upgrade, a hash that differs, a state
  with no `software`.

### Part 5: logs and metrics

- `lib/log/system.go`: the id of the node in the log of the agent.
- The log query: a node with a component, `view_logs` on a node
  (`model_logs_operations.proto`, `webuihandler/deployments.go`).
- `webuihandler/metrics.go`: the proxy on the node.

### Part 6: the conversions

- `pq/convert_format7.go` with its tests and fixture, and the removal of the
  statements of `migrations.sql`.
- `convertFormat4` of the worker with its test.
- The format refusal of a database above 7 and below 6.

### Part 7: the browser

- `pages/status.js`: the two merged rows read the nodes.
- `components/openDeployGroupUpdateOverlay.js`: an upgrade is a write of
  each node, and a node is done when `reported.software` states the
  version.
- `pages/cluster.js`: the accept states `software`, the install command
  reads the node of the primary.
- `pages/logs.js` and `pages/metrics.js`: the node components.
- `state/write.js`, `lib/deployment.js`, `lib/nodeSpaces.js`,
  `lib/nodeAccessPolicies.js`, `components/evictNodeOverlay.js`,
  `lib/writeRefusal.js`, `lib/lawTable.js`.
- `fixtures/app`: nodes with `software`, no system deployment.

### Part 8: the harness and the docs

- `testing-vms/e2e`: the upgrade case and its helpers over nodes, the wait
  for the proxy by the report of the node.
- `testing-vms/test-orchestrator`: the releases read.
- Docs: `engine.md`, `deployments.md`, `api.md`, `networking.md`,
  `log-storage.md`, `metrics.md`, `frontend.md`, `auth.md`, the agent
  manual, `todo.md`, `upgrade_log.md`, `CLAUDE.md`.

### Verification

- For each part: `gofmt -l .`, `go build ./...` for both targets,
  `go vet ./...`, `go test ./...`, `pnpm test`, `pnpm run build`,
  `e2e check datamodel`.
- After part 6: the conversion on copies of the flippingcopilot databases,
  with the counts of what was removed.
- After part 7: the changed flows in a headless browser against the fixture
  server.
- After part 8: the VM suite.

## The rollout

1. The rollout to the release uses the system deployments, for the last
   time. Workers first, the primary last.
2. The overlay of v0.0.643 waits for a version a worker cannot report,
   because the protocol differs. The rollout is one write for each node, as
   for earlier releases that changed the protocol.
3. A worker on the new release converts its database and waits. Its
   containers and its proxy keep running.
4. The primary starts on the new release and converts its database.
5. Each worker connects and receives `software`. It replaces the proxy
   container and rewrites the `resolv.conf` files. DNS and ingress on that
   node are interrupted once.
6. A worker that was left on v0.0.643 is upgraded on the machine with
   `opendeploy upgrade`.

Upgrade the primary promptly after the workers. Until it follows, a worker
starts no container again.

## The node profile

Built, with no format step. The built form is in
[api.md](../engineering/api.md#node-profiles),
[engine.md](../engineering/engine.md#node-profiles) and
[frontend.md](../engineering/frontend.md). The entity below is the built
one; the proposal listed the keys of the section with no account and no
mode, as the only keys of every user. The plan below says what each step
built.

### The entity

```
type NodeProfile {
    id@1: u64 [key]
    name@2: Label
    ssh@3: ?type SshServer {
        password_authentication@1: bool
        mode@2: enum SshKeysMode { Added@1 Exact@2 }
        accounts@3: []type SshAccount {
            user@1: NonEmptyString
            authorized_keys@2: []type AuthorizedKey {
                key@1: NonEmptyString
                comment@2: string
            }
        }
    }
}

type Node {
    ...
    profile@9: ?NodeProfile.id
}
```

- A node references one profile or none. With none, the node configures
  nothing on the machine beyond itself.
- A profile is in no space. A cluster admin writes it.
- A section that is absent is not managed. A section that is present is
  owned whole by the node.

### The plan

1. The entity: the proto and the data model, the table and the reducer in
   `pq`, its `state.Type`, its leaf and count leaf in the state tree, its
   scope, `Node.profile` with its reference.
2. The profile of a node in its projection and in `DesiredState`.
3. The SSH reconciler:
   - a drop-in under `/etc/ssh/sshd_config.d/` and the keys of each
     account in a file the node owns, named by `AuthorizedKeysFile` with
     `%u`, alone in `EXACT` mode and before the account's own files in
     `ADDED` mode;
   - `sshd -t` before a reload, and a reload, so open sessions stay;
   - a main configuration with no `Include` of the directory is a failure.
4. The report: for each section, the version of the profile the node
   applied or the reason it failed.
5. The Nodes page: the profiles, the profile of a node, what each node
   applied.
6. A VM case that applies a profile and signs in with a key.

Steps 1 to 5 are built as written. The report states one failure, of the
SSH section, and the accounts the machine does not have, beside the id and
the version the node applied (`AppliedProfile`). Step 6 is a case of the VM suite that sets a profile
on a worker, waits for the inspector to show it applied, and removes it.

### The rework of 2026-12-08

The first profile on a cluster listed three keys twice, once for each of two
accounts, and the form of the Profiles tab was disliked. The rework:

```
type NodeProfile {
    id@1: u64 [key]
    name@2: Label
    ssh@3: ?type SshServer {
        password_authentication@1: bool
        mode@2: enum SshKeysMode { Added@1 Exact@2 }
        access@3: []type SshAccess {
            users@1: []NonEmptyString
            authorized_keys@2: []type AuthorizedKey { key@1, comment@2 }
        }
    }
    sudo@4: ?type Sudo {
        passwordless_users@1: []NonEmptyString
    }
}
```

- **Groups.** An item of the SSH section is a list of users and a list of
  keys. The field of the users has the number the one user had, so a profile
  of v0.0.647 reads as one group for each account, and no conversion and no
  storage format step is needed.
- **sudo.** A second section, the accounts with passwordless sudo, as one
  file in `/etc/sudoers.d/`.
- **Code.** The Profiles tab edits a profile as HCL through
  `frontend/src/dsl`, the first editor on that package.

What is not done:

- **A check that the rule of sudo takes effect.** The SSH section reads
  `sshd -T` to see that no other file sets a value first. The sudo section
  checks the syntax of its file alone. A file that sorts after
  `zz-opendeploy` and asks the same account for a password would win, and
  the node would state no failure.
- **The rollout hazard.** An agent of v0.0.647 reads the last user of a
  group alone and removes the keys file of the others. Nothing refuses a
  profile with a group of two users while a node runs that release: the
  rollout order (every node before a profile is edited) is what prevents it.
- **What was seen on machines.** The VM suite passed on 2026-12-08 with the
  rework (commit `11df2c2d`, 32m23s): a profile written as code with two
  groups and a sudo section, the keys files of the union on worker-1, a
  sign-in with a key of the profile, and the sudo file with mode `0440`
  that `visudo -c` takes. On the flippingcopilot cluster the same day, on
  v0.0.648, the profile of the three nodes went from one group for each of
  two accounts to one group of both, and the keys files stayed the same
  bytes. Its sudo section gave the account `cillian` of a desktop machine
  passwordless sudo, which it did not have before. The `EXACT` mode ran on
  a VM alone.
- **A literal syntax** for values of the data model language, as a form
  between JSON and a Go struct literal, which the user proposed as the later
  replacement of HCL for every entity. Its open questions are references by
  name, unions and functions, which a deployment has and a profile has not.

### Later sections

| Section | Notes |
|---|---|
| Kernel settings, systemd units on or off | Small and reversible. Good second sections |
| The firewall of the host | The node owns the nft table `opendeploy` already. A default that drops inbound must allow SSH, WireGuard, the cluster and web listeners, published ingress, and the ports of a deployment on the host network. A mistake locks the machine |
| Shared C libraries, packages | Depend on the distribution and its package manager |
| CUDA drivers | Need a kernel module build, a pinned kernel and often a restart of the machine |

The last two make OpenDeploy a manager of host packages. Each is its own
decision.

### Security

- A user that writes a profile holds root on every node that references it.
- The primary holds that already: it delivers the binary of the agent.
- A hash and a profile that are stated in the log are what a later
  signature of a cluster admin covers
  ([user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md)).

## Node groups

Not part of this change.

- A profile is applied by a reference, so it needs no group.
- The places a group would enter are oneofs already: `NodeSelector` of a
  node access policy, and `Placement` of a deployment.
- A sketch, not agreed: a `NodeGroup` entity with a name, the groups of a
  node stated on the node, a `groups` arm of `NodeSelector`, and later a
  group arm of `Placement`.
- All of it is additive, with no format step.

## The statuses of a node

Agreed on 2026-12-07, after a review of what Parts 1 to 8 and the profile
built, and built the same day. The built form is in
[api.md](../engineering/api.md#the-statuses-of-a-node) and
[engine.md](../engineering/engine.md#the-status-of-a-node). That work put the release the proxy runs, the failure of an agent
upgrade and the profile a node applied in `Node.reported`. The review found:

- A restart of the proxy wrote the `Node` twice, in the core stream.
- A report of the node and an edit of a user raced for the next version of
  the `Node`, and a report now followed every change of software or profile.
- A failure of the proxy was stated nowhere.
- The failure of an agent upgrade stayed until the agent restarted.

What the rework does for each:

- The status of the proxy is in `NodeReportedStatus`, in the reported
  stream. A restart of the proxy writes no `Node`.
- A report of the node changes with the facts of the machine and the
  release of the agent alone, so it follows an upgrade of the agent and
  nothing else a user writes. The race is still possible and is rare.
- A proxy that crashed, or whose image could not be prepared, is a `PROXY`
  failure.
- A failure of the agent is listed while the release it failed for is the
  wanted one.

### Decisions

| Decision | Standing |
|---|---|
| `Node` holds what a user wants and the lifecycle status, which change at a low frequency, with the facts of the machine in `Node.reported` | Stated by the user |
| `NodeObservedStatus` is what the primary observes of a node: its connection | Stated by the user |
| `NodeReportedStatus` is what the node states of its reconciliation | Stated by the user |
| The connection is on `NodeObservedStatus` and not on `Node`: a connect would move the version of the `Node`, give it a third author and break its low frequency | Recommended by the assistant and agreed |
| `Node.reported` holds what a law, the projection or a write of another author reads. A status holds what only a person or a reaction of the primary reads | Recommended by the assistant and agreed |
| The node acknowledges the version of its `Node` and of its profile, and a failure has one shape for every part | Recommended by the assistant and agreed |
| `MemberMissing`, a verdict the primary writes after a grace period, is not part of this change | Recommended by the assistant and agreed |
| The conversion to storage format 7 restates the history. A history of node statuses that is wiped is acceptable too, whichever is simpler | Stated by the user |
| A first `NodeObservedStatus` in the block of the enrolment is wanted only if it makes the logic cleaner | Stated by the user |
| `NodeObservedStatus` keeps entity type 17 and the fields of `NodeStatus` without the runtime versions, so the conversion drops one more field from each payload and no status is removed | Chosen by the assistant |
| `NodeReportedStatus` is entity type 32 with no history before the release | Chosen by the assistant |
| No first `NodeObservedStatus` is written with the enrolment: a node of an earlier release has none, so every reader handles its absence anyway | Chosen by the assistant |
| A node states a status only once every part has an outcome, applied or failed | Chosen by the assistant |
| The node states its status as a write of a group of its own, at the version after the one a snapshot of its projection states, and the primary refuses a status that changes nothing | Chosen by the assistant |
| `Node.reported` is not renamed | Chosen by the assistant. The rename to `facts` was offered and not asked for |
| The group is 16 with the rules 160 (shape) and 161 (normal form) | Chosen by the assistant while building |
| The status of a node names the profile and its version beside the version of the node, and a failure of the SSH section is read beside the profile, since a write of a profile leaves the version of the node | Chosen by the assistant while building |
| The status states the last status of the instance of the proxy (the release, the preparer, the runner) and no hash of its binary | Chosen by the assistant while building |
| An eviction writes no closing reported status. The last status stays, and a later status of an evicted node is refused since it is no member | Chosen by the assistant while building. The earlier plan closed it |
| A node keeps no record of the profile it applied (`profile-applied.bin` is removed). After a restart the files on the machine say whether the wanted profile is applied | Chosen by the assistant while building |
| A node keeps none of its earlier statuses on disk. A snapshot of its projection states the version the primary holds. At first the node stated its current status once for each session and the primary refused the one it held as unchanged, which the assistant chose while building. Since the release after v0.0.645 the node stores the status the primary holds with its version and states nothing when the snapshot states that version and its status is the same, as the statuses of an instance do | The stored form was asked for by the user on 2026-12-07, after a primary restart logged a refused write for each worker |
| The primary writes the remote address with the connect of a session (`nodes.Connected`), and the hello of a session states the version and the protocol alone | Chosen by the assistant while building |
| The versions of the runtimes are part of the reported status | Chosen by the assistant while building |
| Cluster protocol 21, storage format 7 and worker format 5 keep their numbers, since none is released | Chosen by the assistant while building |
| The browser reads a failure of the agent or of the proxy from a status of the version of the node it holds alone, so a failure of an earlier write is not shown against a later one | Chosen by the assistant while building |

### The entities

```
type Node {
    ...
    reported: type NodeReported {
        ...
        // the release of the agent the node runs
        agent@8: ?type RunningRelease { version@1, sha256@2 }
    }
}

// reported stream, written by the primary
type NodeObservedStatus@R17 {
    node_id@1, updated_at@2, is_connected@3, last_connected_at@4, remote_address@5
}

// reported stream, written by the node
type NodeReportedStatus@R32 {
    node_id@1
    // the version of its Node the node finished reconciling
    node_version@2
    profile@3: ?type AppliedProfile { profile_id@1, version@2, ssh_missing_accounts@3 }
    failures@4: []type ReconcileFailure { part@1: Agent | Proxy | ProfileSsh, reason@2 }
    proxy@5: ?type ProxyStatus { version@1, preparer@2, runner@3 }
    runtime_versions@6
}
```

### The flow

1. A user writes the `Node`, which is then at version V.
2. The projection carries the node at V and its profile at version P.
3. The reconciler works. A part has an outcome when it is applied or has
   failed: the agent runs the wanted release or failed to install it, the
   proxy runs the wanted release or crashed or failed to build, the profile
   is applied or a section failed.
4. Once every part has an outcome the node states a `NodeReportedStatus`
   with `node_version` V. It states none while a part is still in progress.
5. A change is applied when the status names the version of the `Node` and
   lists no failure.

The facts report of a node is a write of its `Node`, so the node
acknowledges that version too.

## Open points

- **The ids of instances after the rewrite.** The plan accepts an instance
  id that is given again. The other candidate is a counter floor the
  conversion writes outside the log, which a rebuild from the log does not
  give.
- **The permission of an upgrade.** `update` on a node allows a rename
  today. An upgrade is the delivery of a binary that runs as root.
- **A node that is missing.** `MemberMissing` and `MemberUnhealthy` are
  values of the lifecycle status that nothing writes. A verdict the primary
  derives from `NodeObservedStatus` after a grace period is a later step,
  wanted once something reschedules off a dead node or a verifier checks a
  rule from the core stream alone. A draining node that goes missing is
  both, so the verdict is probably a field of its own.
- **The rules that read the connection.** The delete rule of a deployment
  and the ACME attempts read `is_connected` from the reported stream.
- **A facts report and an edit of a user** still race for the next version
  of a `Node`. A facts report is rare.
- **A status between two outcomes.** While a node works on a write, the
  latest status is of the version before, and the browser shows the node as
  waiting. Nothing states that a node works on a version, and nothing bounds
  how long it may: the upgrade dialog gives up after 10 minutes.
- **A crash loop of the proxy** alternates between a status with a `PROXY`
  failure and one without, a write of the reported stream for each. Nothing
  limits the rate.
- **The status of an evicted node** stays as the node last stated it.
- **A rollback of an agent that fails to start.** There is none today. This
  change adds none.
- **The window of a rollout.** A worker with no stored projection starts no
  container again until the primary follows. The other form keeps the
  stored tree and adds code that reads a tree of v0.0.643.
- **The size of the removed history.** Not measured. The check on a copy of
  a flippingcopilot database gives it.
- **allevia.** Its release and its deployment 1 are not known here. It
  passes through each required release in order.
- **A profile that locks everyone out.** The value law refuses an `EXACT`
  section with no account and no passwords, and the editor asks for a key
  the user can sign in with. Nothing checks that a key of the profile
  works, or that a listed account is one a person signs in as.
- **Accounts the profile does not create.** A listed account the machine
  does not have is stated and its keys sign in to nothing. Creating an
  account (a uid, a shell, sudo) would be a section of its own.
- **Accounts from a directory service.** The agent is built without cgo, so
  its lookup reads `/etc/passwd`, and an account from LDAP or SSSD is
  stated as missing although sshd lets it in.
- **A user with `update` on a node** can no longer change its profile
  without `update` on the cluster. The other form is a permission of its
  own.
- **The enrolment request** states no applied profile and the primary
  checks none: a reinstalled machine with files of an earlier profile
  states none until it is given a profile.
- **The genesis of an existing cluster** is authored by node 0. A rewrite
  could restate it. Not proposed here.
