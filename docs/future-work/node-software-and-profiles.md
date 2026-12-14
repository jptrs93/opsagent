# Node software and node profiles

Proposal and implementation plan from 2026-12-07. The user stated the
direction and agreed with the recommendation that day. The assistant
investigated the code and wrote the design and the plan.

Parts 1 to 7 are built, and the node profile is built too. The built form
is in
[api.md](../engineering/api.md#the-software-of-a-node),
[engine.md](../engineering/engine.md#the-software-of-a-node) (and its
[Node profiles](../engineering/engine.md#node-profiles)), api.md's
[Node profiles](../engineering/api.md#node-profiles),
[networking.md](../engineering/networking.md),
[frontend.md](../engineering/frontend.md) and
[deployments.md](../product/deployments.md). The sections below keep the
design as it was written, with what each part built and where it differs.

The node profile was reworked on 2026-12-08, after its first use on a
cluster: groups in its SSH section, a sudo section, and the profile edited
as code ([The rework of 2026-12-08](#the-rework-of-2026-12-08)). Where an
earlier section names `SshAccount`, `accounts` or `ssh_missing_accounts`,
the built form is that section.

The statuses of a node were reworked after a review, the same day
([The statuses of a node](#the-statuses-of-a-node), built). Where an
earlier section names `reported.software`,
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
| The logs of the two are written as deployment 0 and deployment 1, and the UI selects them by the name of the node | Stated by the user |
| The software is stated on the node, for the agent and for the proxy, and not in a profile | Recommended by the assistant, agreed by the user |
| A profile is an optional reference from the node, with no policy entity and no built-in default. It is a second step with no format change | Recommended by the assistant, agreed by the user |
| Node groups are not part of this change | Recommended by the assistant, agreed by the user |
| An upgrade needs `update` on the node, with no permission of its own | Chosen by the assistant. Asked, not answered |
| The ids of deployments and of instances start at 2. Deployment 1 and instance 1 are the proxy on every node and are no entity | Chosen by the assistant |
| `POST /v1/releases` needs no permission beyond the session | Chosen by the assistant while building |
| A node may state its software with no hash, and then installs no release it does not hold | Chosen by the assistant while building |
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
- A write that changes a version states its hash. A node may state a
  release with no hash until it changes that release.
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

## The plan

Each part was a commit on `main`, in an order that kept the tree building.

Built: Parts 1 to 7. Where the code differs from the plan:

- `POST /v1/deployments/versions` stays for the deployments of users. Its
  releases of a system deployment (field 3) are reserved.
- Part 6 removed the group upgrade overlay and the merged rows of the
  Deployments page in place of changing them. The upgrade is
  `components/nodeSoftwareOverlay.js` on the Nodes page.
- Part 7: `testing-vms/test-orchestrator` is unchanged; the mock releases
  already publish `sha256sums.txt`.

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
  instance of the proxy built from `software.net`.
- `lib/engine`: remove the self runner and its reattach from the operator.
  The runner of containers keeps its branch for the proxy.
- Tests: the reconciler tests of an upgrade, a hash that differs, a state
  with no `software`.

### Part 5: logs and metrics

- `lib/log/system.go`: the id of the node in the log of the agent.
- The log query: a node with a component, `view_logs` on a node
  (`model_logs_operations.proto`, `webuihandler/deployments.go`).
- `webuihandler/metrics.go`: the proxy on the node.

### Part 6: the browser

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

### Part 7: the harness and the docs

- `testing-vms/e2e`: the upgrade case and its helpers over nodes, the wait
  for the proxy by the report of the node.
- `testing-vms/test-orchestrator`: the releases read.
- Docs: `engine.md`, `deployments.md`, `api.md`, `networking.md`,
  `log-storage.md`, `metrics.md`, `frontend.md`, `auth.md`, the agent
  manual, `todo.md`, `CLAUDE.md`.

### Verification

- For each part: `gofmt -l .`, `go build ./...` for both targets,
  `go vet ./...`, `go test ./...`, `pnpm test`, `pnpm run build`,
  `e2e check datamodel`.
- After part 6: the changed flows in a headless browser against the fixture
  server.
- After part 7: the VM suite.

## The node profile

Built. The built form is in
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
  keys. The field of the users has the number the one user had, so a stored
  profile with one user in an item reads as one group for each account.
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
- **What was seen on machines.** The VM suite passed on 2026-12-08 with the
  rework (commit `11df2c2d`, 32m23s): a profile written as code with two
  groups and a sudo section, the keys files of the union on worker-1, a
  sign-in with a key of the profile, and the sudo file with mode `0440`
  that `visudo -c` takes. On the flippingcopilot cluster the same day, the
  profile of the three nodes went from one group for each of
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

Agreed on 2026-12-07, after a review of what Parts 1 to 7 and the profile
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
| A first `NodeObservedStatus` in the block of the enrolment is wanted only if it makes the logic cleaner | Stated by the user |
| `NodeObservedStatus` keeps entity type 17 and the fields of `NodeStatus` without the runtime versions, and no status is removed | Chosen by the assistant |
| `NodeReportedStatus` is entity type 32 | Chosen by the assistant |
| No first `NodeObservedStatus` is written with the enrolment: a cluster holds nodes with none, so every reader handles its absence anyway | Chosen by the assistant |
| A node states a status only once every part has an outcome, applied or failed | Chosen by the assistant |
| The node states its status as a write of a group of its own, at the version after the one a snapshot of its projection states, and the primary refuses a status that changes nothing | Chosen by the assistant |
| `Node.reported` is not renamed | Chosen by the assistant. The rename to `facts` was offered and not asked for |
| The group is 16 with the rules 160 (shape) and 161 (normal form) | Chosen by the assistant while building |
| The status of a node names the profile and its version beside the version of the node, and a failure of the SSH section is read beside the profile, since a write of a profile leaves the version of the node | Chosen by the assistant while building |
| The status states the last status of the instance of the proxy (the release, the preparer, the runner) and no hash of its binary | Chosen by the assistant while building |
| An eviction writes no closing reported status. The last status stays, and a later status of an evicted node is refused since it is no member | Chosen by the assistant while building. The earlier plan closed it |
| A node keeps no record of the profile it applied (`profile-applied.bin` is removed). After a restart the files on the machine say whether the wanted profile is applied | Chosen by the assistant while building |
| A node keeps none of its earlier statuses on disk. A snapshot of its projection states the version the primary holds. The node stores the status the primary holds with its version and states nothing when the snapshot states that version and its status is the same, as the statuses of an instance do | The stored form was asked for by the user on 2026-12-07, after a primary restart logged a refused write for each worker |
| The primary writes the remote address with the connect of a session (`nodes.Connected`), and the hello of a session states the version and the protocol alone | Chosen by the assistant while building |
| The versions of the runtimes are part of the reported status | Chosen by the assistant while building |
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
