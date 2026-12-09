# Deployments

## Overview

OpenDeploy manages deployment configurations and deployment lifecycles. Users
create each deployment individually through typed protobuf API messages. The
system fetches available versions (git commits for Nix Docker builds or image
tags for container images) when the user asks, prepares images in containerd,
and supervises running containers with automatic crash recovery.

## Deployment config

Each deployment has exactly one workload, the `spec.workload` oneof. Its
only alternative today is `container`, a `ContainerSpec` with one artifact
`source` (the `nixImageBuild` or `remoteImage` oneof), its `runtime`
configuration, the workload-local desired `version`, the `upgradeStrategy`,
and the `readinessSignal` a rollover waits for. Where and whether the
deployment runs is `scheduling`: `running` applies to every placement
variant, `placement` is a oneof whose only alternative, `dedicatedNodes`,
hand-picks the nodes it runs on (exactly one today), and `restartGeneration`
counts forced restarts. An auto-scheduled variant will sit beside
`dedicatedNodes` later.

The API hands a version of a deployment out as a
`DeploymentWrapper {metadata, deployment}`: `deployment` is the document
above with its `id`, `name`, and `spaceId`, and `metadata` is the
`WriteMetadata` of the write that made the version (`acceptance.block_seq`,
`acceptance.time`, the author as `authorship.author_kind`,
`authorship.author` and `authorship.session`, `authorship.version` and
`created_time`). The version that deletes a deployment holds no
`deployment`. The state stream, the history, and the deleted list all carry
wrappers; a wrapper holds nothing else. The Web UI reads a
wrapper as a record `{deployment, meta}` with `version`, `blockSeq`,
`updatedTime`, `author`, `createdTime` and `deleted`. Zero-valued numerics are absent on the wire, so an omitted
`hostPort`, `devShmSizeKb`, or `flushIntervalMs` means the default, and
every enum must be set to a defined non-zero value.

A deployment is created by a create mutation of the one write
(`POST /v1/write`, [api.md](../engineering/api.md#the-one-write)). The body
of the mutation is the `Deployment`:

```json
{
  "name": "coflip_server",
  "spaceId": 1,
  "scheduling": {"running": true, "placement": {"dedicatedNodes": {"nodes": [1]}}},
  "spec": {
    "networking": {"mode": 1},
    "workload": {
      "container": {
        "source": {
          "nixImageBuild": {
            "repo": "github.com/org/repo",
            "flake": "nix/server/flake.nix"
          }
        },
        "runtime": {
          "user": "1000",
          "envVars": {
            "LOG_LEVEL": {"literal": {"value": "info"}},
            "DATABASE_URL": {"plainValue": {"plainValue": {"plainValueId": 12, "version": 3}}},
            "DB_PASSWORD": {"secret": {"secret": {"secretId": 7, "version": 2}}},
            "CONFIG_FILE": {"asset": {"key": "server/config.toml", "asset": {"assetId": 3, "version": 1}}},
            "DB_ADDR": {"address": {"deploymentId": 4, "spaceId": 1}}
          },
          "devShmSizeKb": 65536,
          "mounts": [{"hostPath": "/home/ubuntu/coflip-server/data", "containerPath": "/data", "permission": 1}]
        },
        "version": "0123456789abcdef0123456789abcdef01234567",
        "upgradeStrategy": 1
      }
    }
  }
}
```

(The example writes each oneof as its alternative's name; the generated JS
client reads and writes them as `{value: {alternative}}`, so the workload is
`spec.workload.value.container` and an env var is `envVar.value.literal`.)

An existing deployment is changed by an update mutation of the one write
that states the deployment whole. Its name, space and node placement are
fixed at creation. Its spec, its running state (`scheduling.running`) and its
version change by stating them, and a forced restart is
`scheduling.restartGeneration` plus one (see Config versioning). There is no
partial update. A move to another space is a separate operation that makes a
new deployment (see [Space moves](#space-moves)). The mutation states the
version it makes, the one after the version the caller read, and is refused
when the deployment was written since. A write states a spec in normal form,
and the primary refuses one that is not and rewrites nothing.

`scheduling.placement.dedicatedNodes.nodes` is the required canonical placement and
references the node's entity id; validation accepts exactly one positive node id
until multi-node deployments land. Deployment history entries carry the
deployment's current identity and node placement as display metadata.

### Source variants

| Variant | Fields | Description |
|---|---|---|
| `nixImageBuild` | `repo`, `flake`, optional `target` | Uses a full commit hash as the desired version. `flake` must be a safe repository-relative path whose basename is `flake.nix` and whose entry at that exact commit is a regular Git file. Before a running config is saved, the primary contacts the remote and verifies the exact repository-wide commit and flake entry. The preparer checks out the commit, rechecks the file, and runs `nix build` without updating the lock file inside a one-shot build container on the node, with a Nix store private to the repository. The selected output must be a `nix2container.buildImage` image description (the flake's `nix2container` input, typically with `inputs.nixpkgs.follows = "nixpkgs"`); executable image streams such as `pkgs.dockerTools.streamLayeredImage` are rejected as "output is not a nix2container image". An empty target builds the default output; a local selector such as `.#radkitRpaClientImage` selects a named flake output. The build receives no credentials, so flake inputs must be vendored or publicly fetchable. The described layers are generated by the agent from the repository store, imported into OpenDeploy's bundled containerd and returned as a local image ref. Nodes need no Nix install; the build image is pulled on first use. Must be paired with the `container` runner. The build flow and the store poisoning stance are in [engine.md](../engineering/engine.md). |
| `remoteImage` | `image` | Pulls `image:version` (version is the workload's desired tag/digest) into containerd's content store and unpacks it. GHCR images (`ghcr.io/owner/image`) use the configured GitHub token for validation, tag discovery, and pulls on primary and secondary nodes. Other registries use anonymous access. |

For private GHCR images, configure the GitHub token in Settings with a classic personal access token that has `read:packages` and access to the package (authorize organization SSO where required). No separate registry credential is needed. Without a configured token, GHCR requests are anonymous. Token changes apply to the next validation or pull. See [GitHub’s container registry authentication documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry#authenticating-to-the-container-registry).

### Container runtime

| Variant | Fields | Description |
|---|---|---|
| `runtime` | `user`, `envVars`, `overrideCommand`, `overrideWorkingDir`, `defaultVolume`, `crossDeploymentMounts`, `mounts`, `assetMounts`, `devShmSizeKb`, `fileDescriptorLimit`, `resources` | Runs the selected source as a container via containerd with OpenDeploy-supervised crash/backoff. Networking is controlled by `spec.networking`. `envVars` maps a name to an `EnvVar` whose `value` oneof is `literal {value}`, `secret {secret: SecretRef{secretId, version}}`, `plainValue {plainValue: PlainValueRef{plainValueId, version}}`, `asset {key, asset: AssetRef{assetId, version}}`, or `address {deploymentId, spaceId}`. A deployment may reference secrets only from its own space or the global space; creates, updates, and space moves reject other pins with `secret_reference_outside_space`, and the editor's HCL references are fully qualified as `secret("space", "folder/name"[, version])`, `plain_value(...)`, and `asset("space", "folder/key"[, version])`, where the space must be one of those two (the server enforces own-or-global locality for secret, plain value, and asset pins). `defaultVolume` controls the per-deployment data volume. `crossDeploymentMounts` references another same-node deployment by ID; `mounts` is the raw host-path escape hatch (`HostMount {hostPath, containerPath, permission}`). Mount permissions are explicit `READ_WRITE`, `READ_ONLY`, or, where supported, `READ_EXECUTE`. `user` is a numeric `uid[:gid]` or a name from the image's `/etc/passwd`, and empty means the image's own `USER`; it never refers to an account on the node. The default volume and the issued TLS files are owned by the uid and gid the container resolves it to. `upgradeStrategy` (`RECREATE` or `ROLLOVER`, never unspecified) and `readinessSignal` (`{timeoutSeconds}`, or empty for the default wait; required by ROLLOVER) are fields on `ContainerSpec`. Linux only. |

`issuedTlsMount` (HCL `mount(issued_tls({ extra_names = [...] }), path)`)
places a certificate issued by the cluster's workload CA at `path`. The
certificate always names the deployment's own `<name>.space-<id>.internal`
DNS name and, under virtual networking, its inbound address. `extra_names`
can add external host names or addresses. A `.internal` name must lie in the
deployment's own space zone and a cluster-prefix address must be the
deployment's own; creates, updates, space moves, and issuance reject anything
else, so a workload cannot obtain a certificate for another space's identity.
A node fetches a certificate for each deployment version it runs, so every
version, a restart included, starts its container with a new certificate and
key under the same CA.

#### Resources

`resources` states what each instance of the deployment reserves and is
limited to. Every field is optional, and a deployment that states none
leaves `resources` out.

| Field | HCL | Meaning |
|---|---|---|
| `memory_bytes` | `memory_bytes` | The memory an instance reserves, which is also its limit. The file cache of the container counts. An instance that passes it is killed. At least 4 MiB |
| `cpu_millis` | `cpu_millis` | The CPU an instance reserves, in thousandths of a CPU. It is a share: the instance uses more while CPUs are idle, and under contention it receives 90 to 100% of the amount |
| `cpu_limit_millis` | `cpu_limit_millis` | A hard limit on CPU, held even while CPUs are idle. It can be stated without `cpu_millis`, and is no less than it |
| `devices` | `nvidia_gpus` | Whole devices of a kind, as a count. The one kind is an NVIDIA GPU. A deployment with a device states the `RECREATE` strategy |

```hcl
resources {
  memory_bytes     = 8589934592
  cpu_millis       = 2000
  cpu_limit_millis = 4000
  nvidia_gpus      = 1
}
```

The UI form states memory in MiB or GiB and CPU in CPUs. The HCL block also
holds `dev_shm_size_kb` and `file_descriptor_limit`, which are fields of
`runtime`.

- **A write is refused only against the whole node.** A create, or an
  update that changes the resources, is refused when the deployment states
  more memory, CPU or devices than its node has in total. What is free on
  the node at that moment is not read. A node that states no capacity takes
  no deployment that states resources.
- **An instance that does not fit waits.** When the scheduler makes an
  instance and the node has no room for what it reserves, the instance is
  created with the target `PENDING`
  ([Instance target state](#instance-target-state)).
- **What can be reserved on a node** is all its CPUs, all its devices, and
  its memory less the memory reserve: 5% of the memory, no less than
  500 MiB and no more than 8 GiB. The inspector of a node shows what is
  reserved.
- **An instance that states no memory** reserves none and has no limit. It
  uses what is free, and it is the first thing killed when the node runs
  short. An instance that states no CPU shares about 5% of the node with the
  other such instances when every CPU is reserved and busy.
- **A rollover reserves twice.** The standby of a `ROLLOVER` counts beside
  the instance it replaces. A deployment that reserves more than half of
  what its node can give waits at every rollover until the node has room
  for both.
- **A GPU needs the host prepared**: the NVIDIA driver and the NVIDIA
  Container Toolkit 1.20.1 or later on the node. The node chooses which GPU
  an instance is given.
- A node of a release up to v0.0.646 applies none of this: the primary
  counts the reservations, and the node sets no limit and gives no device.

How a node applies them is in
[engine.md](../engineering/engine.md#container-resources).

No deployment is in space 0. The agent and the proxy (`opendeploy-net`)
that run on every node are not deployments: they are the software a node
states, and a user upgrades them with a write of the node from the Nodes
page ([api.md](../engineering/api.md#the-software-of-a-node),
[engine.md](../engineering/engine.md#the-software-of-a-node)).

### Networking

`spec.networking` controls container network mode and published ports.

- An unspecified networking mode is rejected on create and update. The editor and the HCL form default to `VIRTUAL`.
- `HOST` joins the host network namespace and requires `use_host_network` when creating or updating the deployment.
- `VIRTUAL` creates a per-run network namespace with stable inbound IPv6 address `I`, run-scoped preferred outbound IPv6 address `O`, and a machine-local IPv4 egress address. Both IPv6 addresses are preassigned; `I` is non-preferred and routed only to the current run, while `O` remains preferred and routed for that run's full lifetime.
- `portForwarding` publishes host-interface TCP or UDP ports to container ports through nftables DNAT and requires `VIRTUAL`, e.g. `{protocol: TCP, hostPort: 8443, containerPort: 443}`. A `hostPort` below 1024 requires `use_privileged_ports`. A save is refused when another deployment on the node already forwards the same protocol and port, or when the platform listens there (the Web UI and cluster listeners on the primary, the WireGuard port on every node). Its `ipFilter` is a list of `{mode: ALLOW | DENY, prefix: IpPrefix}` entries; a bare address is a host prefix. The HCL form writes them as `allow = [...]` and `deny = [...]` lists, and the UI form edits the allow list and carries deny entries through unchanged. A `DENY` entry is rejected on write: deny filters are not implemented.
- `ingress` accepts passthrough and HTTPS routes in virtual mode; the route's `config` oneof is `tlsPassthrough {hostPort, containerPort}` (an absent `hostPort` means `443`) or `https {containerPort, pathPrefix, stripPrefix, backendProtocol, maxRequestBodyBytes, flushIntervalMs, certSource}`. Netproxy selects a passthrough route by TLS SNI and relays the original TCP stream to a READY backend without termination; an HTTPS route is terminated by netproxy and routed by hostname and path prefix, with `certSource` either `acme {challenge: HTTP_01 | TLS_ALPN_01}` or `secret {secret: SecretRef}`. An absent `certSource` is `acme` with HTTP-01. With `acme`, a node that publishes the hostname obtains the certificate from the ACME CA, and every route of a hostname states the same challenge method across the cluster. The deployment's networking pane shows, for each such hostname, the expiry of its certificate and what the last attempt is doing or why it failed ([ACME certificates](../engineering/networking.md#acme-certificates)). Every route carries `listen` entries `{node: any | specific {nodeId}, addresses: IpPrefix[]}` choosing which node addresses it is published on; no entries means every address of the node the deployment is scheduled on, an empty `addresses` list means every address of the selected node, and the whole-family prefixes `0.0.0.0/0` and `::/0` (HCL `ipv4()` and `ipv6()`) select one family. `any_node()` opts into every node that can reach the backend. The primary Web UI's listener is a reserved claim: routes that would land on it are excluded (wildcard selectors) or rejected (literal selectors).
- Virtual-mode deployments are discoverable by `.internal` DNS names, which the proxy of each machine answers from endpoints derived from instance assignments.
- An environment variable of type `Address` selects a virtual deployment in the deployment's own space or the global space and stores its deployment and space IDs. The consuming container receives that target's stable inbound IPv6 address `I` when it starts; run-scoped `O` is never exposed through Address refs. A target cannot be deleted or changed out of virtual networking while Address references remain (see Config versioning). A move of the target to another space rewrites the references to the clone (see [Space moves](#space-moves)).
- Every node, the primary included, reconciles its WireGuard peers and remote workload routes from its projection and enforces the network policies (see [networking.md](../engineering/networking.md)).

### Host access permissions

Custom host mounts (`spec.workload.container.runtime.mounts`) require `use_host_mounts`.
Host networking requires `use_host_network`. A host port below 1024 requires
`use_privileged_ports`: any port forward on such a port, or a TLS passthrough
route on one other than 443. These permissions are additional to normal
deployment create/update permissions. A deployment using several of these
features requires each permission. Managed default volumes, cross-deployment
volume mounts, and asset mounts do not require the custom host-mount permission.

Every update checks the existing and proposed configuration. Changing a version,
command, environment, or running state requires the relevant permission even
when the host settings are unchanged. Removing host access also requires it.
Moving a deployment to another space creates a clone there, so it requires the
destination create permission and the relevant host permissions in the
destination, as a create does. A grant scoped to the old deployment does not
reach the clone, which has a new id. Forks, including
forks from deleted deployments, follow the same checks as any other create.

Human cluster admins have all three permissions across all spaces. Space admins and
agent sessions do not inherit them from the built-in grant templates. Cluster admins can
grant them for selected spaces or existing deployments through Users & access.
Agent access requires an explicitly delegable grant. Existing workloads keep
running when a built-in grant template changes; subsequent create/update requests
use the new permissions.

Custom paths are a privileged escape hatch. Validation requires clean absolute
paths, trims surrounding whitespace, and rejects protected host directories,
their descendants, and their ancestors. For example, protecting
`/var/lib/opendeploy` also prohibits mounting `/var/lib`, `/var`, or `/`.
The denylist applies to read-only and writable mounts alike.

The denylist checks path strings on the primary. It does not resolve symlinks
or inspect the filesystem on the scheduled node. Cluster administrators are
responsible for ensuring that allowed paths cannot expose protected material
through symlinks, bind-mount aliases, or other alternate filesystem paths.
They must also control the code and configuration consumed by workloads with
host access. A grant scoped to one space still conveys trust involving the
underlying node; it does not confine host access to that space.

### Running as a service account

A deployment can run as a service account (`spec.service_account`). Its
containers then act on the cluster with the grants of that account, through
the API of the primary. A cluster admin makes the accounts and their grants
on Users & access › Service accounts.

- The editor has the field *Runs as* in its Runtime section. In code it is
  `service_account = service_account("name")` in the `deployment` block.
- Saving a deployment that runs as an account requires `run_as` on that
  account, for every change of the deployment. This is additional to the
  normal deployment permissions. A user who holds `update` on a deployment
  and no `run_as` on its account cannot change it.
- A container holds no key of the account. It finds a Unix socket at
  `OPENDEPLOY_SESSION_SOCK_PATH`, sends the SHA-256 of a secret it made, and
  receives a session id, the origin of the API and the CA to trust. Its
  token is `s_<session id>.<secret>`, sent as a bearer token
  ([engine.md](../engineering/engine.md#the-session-socket-of-an-instance)).
- A session lasts 12 hours, and ends earlier when its instance stops being
  an instance of a deployment version that names the account. The container
  asks for another after 6 hours, and when the API answers 401.
- The container must reach the Web UI listener of the primary by the
  hostname the session states. Outbound connections of a container are open
  by default. The hostname must resolve from the node.
- What the account may do is its grants alone. The space of the deployment
  does not bound it, so `run_as` on an account conveys the authority of
  that account. A node that runs such a deployment can act as its account.

### Config versioning

A deployment has one version, `version` on the record's `meta`. It is a
per-deployment integer that starts at 1 and goes up by one on every write
of any kind: a spec change (a pin rewritten by a value update or a space
move included), a stop, a start, a forced restart. Nothing counts spec changes
apart from it.

An instance pins one version and runs that version for its whole life, and
every new version gets a new instance. The status of an instance therefore
names no version: it is the status of the version its instance pins. The
version together with node, instance and run names one container lifetime,
even though run numbers restart at 1 for every instance. Log records,
metrics samples, prepare output, the run report and the log and metrics
queries all use this version.

Whether a version changed the spec is read by comparing its spec with the
spec of the version before it. The history tab words a row that way: a
version whose spec is equal to the one before it and whose restart
generation moved is a restart.

Storage is the write log plus two tables built from it: `deployments`
holds the current row of every deployment that is not deleted (`version`,
`space_id`, `name`, and the `metadata` of its last write) and `deployment_versions` holds every
version with its full `Deployment` snapshot, keyed by
`(deployment_id, version)`. No version is pruned. The stream sends a browser
the current version and each version a shown instance pins, with a count of
the versions the deployment has. Every change is one logged mutation
carrying the whole document, and the UI reconstructs the sequence of
changes from the versions `/v1/deployments/history` returns.

Deleting is a delete mutation of the one write (`POST /v1/write`), which
states the version after the one the caller observed. The delete is the next version of the
deployment: a delete mutation in the log, and a wrapper with no document
in the stream, the history and the deleted list. The Web UI shows it as a
last record at that version with `meta.deleted` set, over the document of
the version before it. Delete is
terminal: the current row goes, the versions a live instance still pins
stay until that instance is finalized, and any further write attempt finds
no current row.

Deleting a deployment removes its volumes from its node, permanently; see
[Volume removal](../engineering/engine.md#volume-removal). Stopping a
deployment keeps them. The delete is refused with `reference_in_use` while
another deployment mounts the volume through `crossDeploymentMounts`, as it
is while an Address reference remains.

A forced restart is an update that increments
`scheduling.restartGeneration` and leaves everything else as
it was, so the version advances and the spec is the spec of the version
before. The scheduler keys placements on the
version, so the running placement is superseded exactly as it would be by a
spec change and replaced under the deployment's upgrade strategy: RECREATE
stops it and starts a replacement, ROLLOVER warms a replacement and promotes
it on readiness. The replacement prepares again, which for a Nix build is an
image-cache hit and for a remote image is a fresh pull of the same reference.
Nothing else marks the write: an update that moved the restart generation
and nothing else is a restart by definition, and the history view labels it
`restarted` on that basis. The request is rejected while the workload is
stopped. The Web UI exposes it as the
Restart action in a running deployment's inspector and as a Restart button in
the update editor's footer, enabled only while the editor holds no changes:
with edits pending, an update is the intended action and replaces the
placement anyway.

The selected workload's `version` inside the persisted `DeploymentSpec` and
`scheduling.running` beside it are the only authoritative desired state.

### Space moves

A deployment keeps one space for life. The space is part of the workload's
inbound address, DNS name and issued TLS identity, and no update kind changes
it: no update request carries a space, and the update check refuses a record
in another space with `deployment_space_fixed`. An instance pins one deployment version and every
version of a deployment has the same space, so the scheduler compares no
spaces.

A move to another space is a write of the deployment move group
(`POST /v1/write`). One block writes a
clone of the deployment in the destination, rewrites every reference to the
old deployment, and deletes the old deployment.

- The clone has a new id, version 1, the current definition, and the
  destination space. Its DNS name, inbound address and TLS identity are those
  of the new id and space.
- The clone holds the old deployment's volume. `volumeId` names it, the node
  keeps the directory, and a later move copies the same `volumeId`. No create
  or update may set `volumeId`.
- The deployment must be stopped, and every instance it still has must have
  reported `STOPPED`. Two deployments never run on one volume.
- Address env vars and cross-deployment mounts of other deployments, and
  network policy peers that name the deployment, are rewritten to the clone
  in the same block. A rewritten deployment gets a new version, so a running
  one restarts through its upgrade strategy. The request lists every
  referrer with the block of its last write as the caller saw it.
- The move is refused when a referencing deployment could not reference the
  clone: it must be in the destination space, or the destination must be the
  global space.
- The clone is validated as a create in the destination. The node must be
  allowed to run the space, the (node, space, name) identity must be free,
  and its own references must be in the destination or the global space.
- History, logs, metrics and grants stay with the old id. The old deployment
  is a deleted deployment, and the Web UI opens the clone.
- The `_system` space is excluded in both directions.

The request and response shapes, the permissions, every refusal code and the
preview endpoint are in [api.md](../engineering/api.md#space-moves).

In the Web UI a move is a dialog, and it is the same dialog for a deployment,
a secret, a plain value and an asset.

- A deployment is moved with **Move** in the actions of its inspector on the
  Overview tab, beside Delete. The dialog asks for the destination space. The
  button is offered for a running deployment too, and the dialog then says
  that the deployment must be stopped first.
- The edit form shows the space of an existing deployment as a fixed field.
  The space select is offered on a create and on a fork. In Code mode a
  changed `space = space("…")` is a diagnostic, like a changed name or node.
- A secret, a plain value or an asset is moved from the Move dialog of the
  Vault and Assets pages, or by a drag onto a folder or a space. A destination
  inside the item's own space is the directory move and keeps the id. A
  destination in another space opens the move dialog.
- On open the dialog asks the preview endpoint what the move would do and
  shows it: a new object under a new id in the destination, the old one
  deleted, and for a deployment the volume that moves with it and the history,
  logs and metrics that stay with the deleted deployment.
- It lists by name every deployment and network policy the move rewrites, and
  says that a rewritten deployment gets a new version and that a running one
  restarts.
- It lists the grants that name the old object by id, which are not carried,
  and ends the list with "and N more you cannot see" when the preview counts
  grants the user may not view.
- Every reason the move would be refused is a sentence that names the
  deployments or policies concerned. An id the user cannot resolve is shown as
  the id. **Move** is disabled while one reason is listed.
- **Move** sends the referrer lists of the preview. When the server answers
  that the referrers changed, the dialog loads the preview again, says that
  the lists changed, and waits for a second confirmation.
- After a move the page shows the clone: the inspector and an open editor tab
  of a deployment switch to it, and the explorer selects the new secret, plain
  value or asset.

## Deployment state

Each deployment's runtime state is structured into sections owned by different components:

### Workload desired state

Set by user actions (deploy or stop). The `ContainerSpec` contains the
target `version`; `scheduling.running` is the desired running state.
The time and the author of a write and the version it made are in the
`WriteMetadata` beside the document.

Nix desired versions, when set, are full immutable commit hashes. Branch selection and the 25 most recent commits are discovery aids and are not persisted as source authority. Creating a running Nix deployment, starting one, changing its target commit, or changing its Nix source while it remains running performs synchronous remote commit and flake verification before persistence. Stopped Nix deployments still require structurally valid source fields but may omit the desired version and do not require remote accessibility until they transition to running; a stopped deployment may also retarget its version for its next start.

### Instance target state

Set by the primary scheduler. It describes what a placement should be doing, and
nothing else: `PENDING`, `RUN_SERVING`, `RUN_STANDBY`, `RUN_DRAINING`,
`TERMINATE`, and `FINALIZED`. A placement whose runner has stopped is finalized unconditionally —
whether a replacement exists, and whether anyone still wants to look at how it
ended, are not questions about its schedule.

A standby superseded by a newer config is terminated immediately rather than
drained. Only `RUN_SERVING` owns the instance's inbound address, so a standby has
nothing in flight to wait for; draining it would keep a placement the config has
moved past alive until some later version happened to succeed. This is what keeps
a rollout that fails repeatedly — a prepare that errors, a container that never
reports ready — from leaving one live placement per pushed version.

A `PENDING` instance is one its node has no room for. It names the node of
its deployment and states the first resource the node is short of in
`pending_resource` (`MEMORY`, `CPU` or `NVIDIA_GPU`).

- The node is not sent it: a pending instance is in no projection, the node
  fetches none of its secrets and reports no status for it. The Deployments
  page reads *Waiting for memory*, *Waiting for CPU* or *Waiting for a GPU*.
- The scheduler places it, as `RUN_SERVING` or as `RUN_STANDBY` beside a
  serving instance, in the block that gives the node room: an instance on
  the node is finalized, or the node is written.
- Which of several pending instances is placed first is not defined.
- A pending instance whose deployment stops, is deleted or moves to another
  version is finalized. It never ran.

Finalized instances are therefore not display state. Storage keeps every
instance. The Web UI state stream carries no finalized instance (the view
state, see [api.md](../engineering/api.md#state-trees)), so the row of a
stopped deployment reads *Stopped* with no instance. The history of a
deployment lists every instance it had, and the inspector of a stopped
deployment reads the last instance of each ordinal from it and shows them
under **Last instances**. Reconciliation and routing snapshots never
include a finalized placement, which owns no address.

A finalized instance states how it ended (`ending`):

- `CONFIRMED`: its node reported that the runner stopped.
- `NEVER_PLACED`: it was `PENDING` and never ran.
- `NODE_EVICTED`: its node was evicted before it reported a stop.

An instance at `TERMINATE` whose node has no connection stays at
`TERMINATE` until the node reports or is evicted.

### PreparerStatus

Driven by the preparer. Reported as two stages: `inputs` (resolving assets,
secrets, and plain values) and `image` (producing the artifact). The runner-gating
rollup (`PREPARING`, `DOWNLOADING`, `PULLING`, `READY`, `FAILED`) is derived
from the pair, never stored or sent — see [engine.md](../engineering/engine.md).
On success, contains the resolved `artifact` (local image ref). It carries
no version: it is the preparer status of the version its instance pins.

### RunnerStatus

Driven by the runner. Tracks the running container task with `running_pid`,
`running_artifact`, `status` (`NO_DEPLOYMENT`, `RUNNING`, `STOPPED`, `STARTING`,
`CRASHED`), `number_of_restarts`, and `last_restart_at`. It carries no
version: the runner of an instance runs the version the instance pins.
`devices` is the ids of the devices the run holds (the UUID of each GPU), and
it is empty once the instance has stopped.

A status that ends a run says how it ended. `exit_code` is the container's
exit code when the runner saw it exit. `crash_reason` is set on a `CRASHED`
status when the agent ended the container itself, could not start it, or the
kernel killed it for memory:

| `crash_reason` | The agent ended the container, or gave up on the start, because |
|---|---|
| `NETWORK_RECOVERY_FAILED` | its network could not be recovered after an agent restart |
| `NETWORK_PUBLISH_FAILED` | it started but its address could not be published |
| `READINESS_LISTENER_FAILED` | the readiness listener of a rollover candidate failed, or could not be resumed after an agent restart |
| `READINESS_TIMED_OUT` | a rollover candidate did not report ready before the readiness timeout |
| `START_FAILED` | the container could not be created or started, for example because `user` names a user the image does not have. The start is retried with the backoff |
| `OOM_KILLED` | the container passed the memory its deployment states, and the kernel killed it |
| `NODE_OUT_OF_MEMORY` | the node ran short of memory and the kernel killed the container, which passed no limit of its own |
| `DEVICE_UNAVAILABLE` | the node could not give the container a device it reserves: none of the kind is free, the device is gone, or the injection failed. The start is retried with the backoff |

A container that exits on its own for any other cause has no `crash_reason`. When the agent ends
a container and waits for it, the status carries both: the reason, and the
exit code of the signal the agent sent (143 for `SIGTERM`, 137 for `SIGKILL`).
The reason belongs to that one status. The next status the runner publishes
has none.

## Deployment identification

Each deployment has an integer `id` (primary key) assigned when it is created. Human-readable metadata lives directly on `Deployment` (`name`, `spaceId`), and application identity is `{scheduling.placement.dedicatedNodes.nodes[0], spaceId, name}`. Active-identity uniqueness is a Go-level check under the store mutex on create and on the clone of a space move (the identity lives inside the event snapshots, so it cannot be a SQL constraint). All API requests, storage keys, and log file paths use the integer `id`.

Deleting a deployment releases its human-readable identity tuple and removes its volumes from its node. It retains the ID, configuration history, status history, logs, and other ID-owned records. Creating a deployment later with the same space, node, and name creates a completely new and independent deployment with a fresh ID and version history. It does not restore, continue, or otherwise inherit the deleted deployment.

### Node access policies

Which node may run which space's deployments is decided by the cluster's node access policies (`NodeAccessPolicy`, core entity 23, added on 2026-11-25). A node is an identity, like a user, and a policy gives the nodes it selects one rule. The rule has the shape of an access rule: an effect (`allow` or `deny`) and a selector with a `permissions` position and a `spaces` position. Each position, and the policy's `nodes`, is either an exact list or an all-excluding list; an empty all-excluding list covers everything.

```
NodeAccessPolicy { id, name, disabled, builtin, nodes: NodeSelector, rule: NodeAccessRule }
NodeAccessRule   { effect: allow | deny, selector: { permissions, spaces } }
```

There is one node permission, `run_deployments`. The permissions position exists so that a node can later be given other things to do without a new entity. The evaluator is `lib/nodeaccess`, separate from the user access evaluator: `Decide(policies, node, permission, space)` checks the enabled denies first, then the enabled allows, and refuses what no allow covers. A disabled policy takes no part.

A deployment cannot be placed on a node that may not run its space. `validateNodeAllowsSpace` enforces it in the only two places a node and space pair can arise: `PostV1DeploymentsCreate` and the clone that `PostV1DeploymentsMove` creates in the destination space. No update kind carries a node or a space field, so a deployment never changes node or space after creation. The refusal is `409 node_space_not_allowed` and its message names the node, the space, and the deny that refused it, or says that no policy allows it.

A policy write cannot contradict what is placed. Creating, updating, enabling, disabling, or deleting a policy runs under the write lock and is refused with `409 node_access_policy_placements_in_use` when the resulting policies would leave a live deployment, stopped ones included, on a node that may no longer run it. The message lists the deployments. To take a space off a node, move or delete its deployments there first, then change the policy. A write is also refused when it names a space or a node that does not exist, or reuses a name. Deleting a space is refused while a policy names it.

Every cluster holds one built-in policy. It cannot be edited or deleted.

| Name | Says | Can be disabled |
| --- | --- | --- |
| `all_spaces_everywhere` | every node may run every space | yes |

`all_spaces_everywhere` keeps a cluster open by default: a new node runs every space, and a new space runs on every node. Narrow a node by adding a deny, for example "node `edge-1` may not run all spaces except `edge`", or disable the built-in and add the allows the cluster needs.

The `_system` space holds no deployment, so no node runs it: the spaces a node runs leave it out (`nodeaccess.RunSpaces`). Up to v0.0.643 a second built-in, `system_everywhere` (`NODE_ACCESS_BUILTIN_SYSTEM`, 1), let every node run the system deployments. The conversion to storage format 7 removed it from the log, and the value 1 of `NodeAccessBuiltin` is reserved.

The built-in is in the genesis block of a cluster, and no start writes it. Up to v0.0.643 every start of the primary restored it when its stored definition differed; a release that changes the definition now brings a migration.

The policies are gated by the `access` entity kind in space 0. A user without `access:view` receives no policies, so the server derives what each viewer needs: the `node_access` sidecar of the event stream lists, for every node the viewer may see, the visible spaces the node may run. The Nodes page's Spaces column, the node inspector, and the deployment form's node list read it. See [api.md](../engineering/api.md).

Node access policies replace the per-node `allowed_spaces` list. The lists were not converted; see the 2026-11-25 entry in `upgrade_log.md`.

### Deleted deployments

A deleted deployment stays readable. The **Deleted deployments** button on the
Deployments page toolbar opens a dialog that lists them, newest deletion first,
fetched from `POST /v1/deployments/recently-deleted`. A user sees the deleted
deployments of the spaces it may view deployments in.

- The list shows 25 deployments a page, with **Newer** and **Older** to move
  between pages and a count such as "1–25 of 112".
- The space picker keeps the deployments of one space. "All spaces" is the
  default.
- Each row shows the name, source, space, node, the time of the delete and the
  user who deleted it.
- Each row offers **Open** and **Fork**.

**Open** shows the deployment in the inspector of the Deployments page, marked
with a **Deleted** tag and the line "This deployment was deleted \<time\> by
\<user\>. It cannot be changed or started."

- **Details** shows the facts of the last record and the last instance of each
  ordinal, with its node, final status, version, prepare state and restart
  count. The restart count opens the run report of that instance.
- **History** shows the full history, ending in the delete. It offers no
  revert.
- **Logs** opens the Logs page with the deleted deployment as its scope.
  **Metrics** opens a tab for it on the Metrics page. Both pages mark the
  deployment as deleted and state when and by whom.
- **View config** shows the last record. **Fork** opens the create form
  seeded with its spec.

The view has no Update, Restart, Stop or Delete control, and no write endpoint
accepts a deleted deployment.

What can be read is what a delete keeps:

- The versions, the instances and their statuses stay in the tables. No rule
  prunes them.
- Logs and metrics come from the nodes the deployment ran on, for as long as
  those nodes retain them (30 days of logs). A log search reads the node of
  the deployment's last instance. A metrics query reads every node an instance
  ran on.
- Prepare output is not available for a deleted deployment.
- The Logs page keeps its default range of the last 12 hours and the Metrics
  page the last hour. A deployment deleted earlier shows no data until the
  range is widened.
- The deployment picker of the Logs page lists a deleted deployment, marked
  "deleted", only after its Logs or Metrics link was followed in the same
  browser session.

#### Recovering a deleted deployment

There is deliberately no restore. A deployment's ID owns its logs, run history,
and network address; deletion is defined above as releasing the identity while
keeping those attached to the ID, and it removes the volumes. Reviving the ID
would silently re-attach logs an operator has already discarded to a deployment
whose data is gone, and could fail outright once another deployment has claimed
the released identity tuple. A fork
is an ordinary create, so it passes the same validation as any new deployment —
identity uniqueness, node registration, host-port and ingress conflicts, address
references, and source verification.

Because the identity tuple was released, a fork of a deleted deployment keeps its
name, space, and node prefilled; forking a live deployment clears them, since
reusing that tuple would collide. If another deployment claimed the tuple in the
meantime, create rejects it with the usual duplicate-identity error.

## Deployment status display

The status page shows one table row per deployment, sorted by space, name,
node, and id. Deployments can also be grouped by space. The agent and the
proxy of each node are not deployments and have no row: the Nodes page shows
the release each node runs and upgrades them
([frontend.md](../engineering/frontend.md#nodes-pagesclusterjs)). The toolbar above the table holds the deployment search box,
the space and state filters and "Deleted deployments" on the left, and
"Export" and "Add deployment" on the right. Each row displays:

- Deployment name, space, and node
- Status and version columns with one vertically stacked subcell per live instance, oldest first. During rollover, this shows the old and replacement instances together. An instance ordinal with no live instance — a stopped or deleted deployment — instead shows the last instance it ran, so the row still reports how that run ended. Versions use the pinned target until the runner reports its version; runner status badges are clickable to view run output.
- Restart count and last restart time for the newest instance
- Prepare status with link to prepare output (build/import/pull log)
- Deployment audit metadata plus History, Update, config, fork, and delete actions

The table is the "Overview" tab of the Deployments page. Update, Add
deployment, Fork, and forking a deleted deployment each open an
editor as a further full-page tab beside it, so several edits can be open at
once; a tab closes on save or Cancel, and asks before discarding unsaved
edits. The editor has a UI form and an HCL Code surface over the same
document; Code is the default and the last choice is remembered per browser.
In HCL, `name` and `space` sit directly in the `deployment` block; the
`scheduling` block mirrors the API (`running = true` and
`dedicated_nodes { nodes = [node("name")] }`), and the version sits in
the source block, `nix_image_build { repo, flake, version }` or
`remote_image { image = "repository:tag" }`: a Nix commit beside its
repository, or the tag or digest of the container image reference itself.
The older `nix_docker_build` and `container_image` block names are rejected
with a rename hint. Port forwards write their filters as `allow` and `deny`
prefix lists, and ingress routes write `listen` entries with `ipv4()`,
`ipv6()`, or literal prefixes (`any_address()` is the empty list).

## Source validation and versions

Source checks run only when the user asks. The editor footer shows the
source state as the union of its layers (repository, flake path, and flake
target for Nix; image for images): not validated, validating, valid,
invalid, or unchanged for an existing deployment whose source fields are
untouched. Validate checks the repository and lists its branches and the
selected branch's commits (or checks the image and lists its tags); picking a
commit checks the flake file at that commit. Editing any source field drops
the state back to not validated and clears the loaded versions. The version
picker beside it is disabled until the source is valid or unchanged, lists
the newest 25 commits of a branch (or the image's tags) with the deployed
version marked, and has its own refresh. Saving a running deployment
requires a valid or unchanged source and a selected version; saving it
stopped requires only well-formed fields.

## Deploy workflow

1. The user clicks "Update" on a table row. An unchanged source is trusted
   without any request; opening the version picker lists versions with one
   `POST /v1/deployments/versions` request (25 most recent commits for the
   branch carrying the deployed commit, or available image tags). Editing the
   repository or flake path requires Validate before the deployment can be
   saved running.
2. The user picks a version (and optionally edits the deployment spec) and submits.
3. The frontend sends an update of the deployment through the write: the
   target version with the deployment marked running, or the new typed
   `spec` (which carries the workload version inside it) if the spec was
   edited. A spec update never
   changes the running state; when the toggle moved as well, an update of
   the running state follows as a second request.
4. For an effective running Nix transition, the backend verifies the exact remote commit and regular `flake.nix` tree entry, then writes the spec with the selected workload's version and `scheduling.running=true`, which advances the deployment's version (`authorship.version`). Verification failure writes nothing.
5. The operator's reconciliation loop picks up the change and starts a
   preparer.
6. The preparer resolves runtime inputs, then clones/fetches, pulls, or
   imports the image, and publishes a preparer status whose rollup is `READY`.
7. The operator creates a runner, which writes `RunnerStatus.Status =
   STARTING` then `RUNNING` with the PID.

For container deployments with `upgradeStrategy = ROLLOVER`, step 7 starts a candidate container before stopping the old one. The candidate receives `OPENDEPLOY_READINESS_SOCK_PATH=/run/opendeploy/readiness.sock`; once warmup is complete it writes `ready\n` to that Unix socket. A candidate that cannot send the signal should exit: nothing listens while the node's agent restarts, and an exited candidate is started again. With virtual networking, the candidate can bind the same container port immediately in its own network namespace. It already has preferred, routed `O` and non-preferred `I`; OpenDeploy promotes it by flipping the `I` host route and any `portForwarding` rules, then stops the old container. Promotion does not change its addresses or source preference, so it keeps using `O` for outbound traffic until that run ends. With host networking, rollover is cooperative: the candidate shares the host network namespace with the old container, so it must not bind conflicting host ports before signaling readiness. After readiness, it should wait until OpenDeploy stops the old container and the port becomes free, then bind and serve.

## Crash recovery

The container runner owns crash recovery directly: on task exit it writes
`RunnerStatus.Status = CRASHED`, sleeps for an exponentially increasing delay
(1 second to 1 hour, doubling per consecutive crash), and respawns the same image.
`number_of_restarts` increments on each respawn and resets on new deployments.
If the container runs stably for 15+ seconds before crashing, the local crash
counter is reset.

The agent can also end a container itself, for example when it cannot recover
the container's network after its own restart. It writes the same `CRASHED`
status, with a `crash_reason` (see RunnerStatus), and respawns the same way. A
rollover candidate that runs out its readiness timeout is the exception: it is
not respawned.

The Deployments page shows the reason under the instance table of the
inspector and as the tooltip of the Crashed status. The run report shows it
under the facts of the run, and the history shows it on the status line.

## Deployment history

The history sidebar shows a chronological log of all deployment config and status changes. Config entries show the version number and what changed (version deployed, running toggled, restarted, deleted). A space move is not an entry of its own: the history of the old deployment ends in its delete, and the history of the clone starts at "created". Status entries show preparer and runner state transitions (diff-rendered against the previous entry so unchanged sections aren't repeated). All entries are fetched via `POST /v1/deployments/history` with the integer deployment ID. History is read from the tables, which keep all of it: the versions of the deployment (one full-snapshot document per change: spec updates and the delete; a space move is the delete of the old deployment and the first record of the clone) and every status of every instance the deployment ever had. A deleted deployment keeps its history; it is shown read-only, without revert links ([Deleted deployments](#deleted-deployments)).

## Empty state

When no deployments exist, the status page displays "No deployments configured. Create a deployment config first." Clicking "Add deployment" opens the typed deployment form.
