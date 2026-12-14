# Deployment engine

## Overview

The engine package (`backend/lib/engine/`) orchestrates deployments through an operator-per-deployment model. Each deployment gets a `DeploymentOperator` reconciliation loop that reacts to config/status changes, starts a preparer, and then starts or replaces a runner when the prepared image is ready.

Key files:

- `backend/lib/engine/operator.go` — `DeploymentOperator` reconciliation loop and preparer dispatch.
- `backend/app/primary/runtime.go` — primary dependency graph and operator startup.
- `backend/lib/engine/prepare/preparer.go` — in-flight handle lifecycle and shared preparation helpers.
- `backend/lib/engine/prepare/nixdocker/` — runs a Nix flake build in a one-shot build container and imports the nix2container image it describes into containerd. `prepare/nixstore/` owns the per-repository Nix stores, the build container specification and store maintenance; `prepare/nix2container/` parses the image description and ingests its layers.
- `backend/lib/engine/prepare/containerimage/` — pulls an ordinary registry image into containerd.
- `backend/lib/engine/prepare/opendeployrelease/` — the binary of a release of OpenDeploy, checked against the hash the node states, for the upgrade of the agent and for the `opendeploy-net` image it builds.
- `backend/lib/nodesoftware/` — the fixed spec and instance of the proxy of a node, and the ids the agent and the proxy are stored under.
- `backend/lib/repo/git/` — Git repo/branch/commit and checkout service used by validation, version discovery, and Nix image builds.
- `backend/lib/repo/github/` — authenticated GitHub release and asset download client.
- `backend/lib/engine/ctrd/` — containerd client wrapper.
- `backend/lib/engine/runner/runner.go` — `Runner` interface and factories.
- `backend/lib/engine/runner/container.go` — public containerd runner.
- `backend/app/secondary/reconciler/software.go` — the upgrade of the agent and the running software the node reports.
- `backend/lib/network/` — virtual networking: network namespaces, host routes, the WireGuard node transport, nftables egress NAT, host-port DNAT, and the policy filter.

## Data Model

A deployment's `spec.workload` is a union with one alternative, `container`
(`ContainerSpec`): the artifact source in `source` (`nix_image_build{repo,
flake, target}` or `remote_image{image}`), process and mount settings in
`runtime`, the desired `version` on the workload, and `running` under
`scheduling` beside the placement.

No deployment is in space 0 (the value law `Deployment.not_in_space_zero`).
The agent and the proxy of a node are not deployments: they are the
software the node states ([The software of a node](#the-software-of-a-node)).

`PreparerStatus.Artifact` is the resolved runtime artifact: a local containerd image ref.

Preparation is reported as two stages. `PreparerStatus.Inputs` tracks resolving assets, secrets, and plain values; `PreparerStatus.Image` tracks producing the artifact (nix build, remote image pull, or GitHub release download). Those two are the only stored and transmitted preparer state.

The single status that gates runner start, that retention reads, and that holds a prepare-log stream open is `PreparerStatus.Rollup()`, derived from the pair. It is neither persisted nor sent, so the stages can never disagree with it.

The rollup ranks a ready image above a resolving inputs stage. That is what lets an input retry on an already-prepared instance publish its stage without demoting the rollup that keeps the runner running.

## Operator

`DeploymentOperator` owns concrete references to the stateful artifact preparers and the runtime-input service, along with the runner reconciliation loop. It passes the runtime-input instance to every container runner it creates or reattaches. Ordinary container-image preparation is a stateless package operation; image preparation and runners use the process-wide lazy `ctrd.Default` client directly. A single private switch selects the preparer: the proxy of the node (deployment 1 in space 0, `isNetproxy` in `lib/engine/operator.go`, the release image built from the binary), a `nix_image_build` source, or any other `remote_image`. Every node, the primary's included, runs its operator in its reconciler (`app/secondary/reconciler/reconciler.go`), over the instances the reconciler holds in memory.

The reconciler does nothing on the machine until its core hands it a first snapshot: the primary's, or, when none arrived within 15 seconds (`bootSyncTimeout` in `app/secondary/core`), the one the core reads from the projection tree it stored. Assignments from a stored tree can be arbitrarily stale, and acting on them seconds before a fresh snapshot arrives has caused real damage — a runner of the agent of an earlier release reverting a just-installed binary to the stored version, and container network namespaces derived from configs that had lost their space identity. The operator, the sweep of foreign containers and every other loop of the reconciler start with that first snapshot, and `RunAll` snapshots and subscribes atomically, so every instance applied before it starts is in its initial view. See [The first step](../future-work/node-core-and-reconciler-split.md#the-first-step) of the node split.

`prepare.Handle` is the concrete cancellation/completion handle for the complete preparation operation. The operator owns its goroutine and all status transitions: it first ensures all runtime inputs are available, then calls the selected artifact preparer synchronously, and publishes the terminal status only after both stages complete. Concrete artifact preparers only perform strategy-specific artifact work and report an `ImageStatus`.

Inputs run before the image stage so a cheap and commonly transient failure — a secret the primary has not distributed yet — fails before committing to a build that can take minutes. The inputs stage also reads each secret an ingress route names as its certificate (`checkCertificates` in `lib/engine/operator.go`, over `deployrules.CheckCertificate`). A value that is not a certificate and its key, and a certificate that does not cover the hostname of its route, fail the stage, and the prepare log names the route and the secret. No write makes this check ([api.md](api.md#checks-beside-a-write)), so the preparation is where the cluster finds such a value. A version of a secret holds one value for good, so the failure is final for that version of the deployment, and an instance that is already prepared is not checked again. An expired certificate does not fail the stage: the node serves it as it is. The two stages are otherwise independent. `prepare.StatusUpdate` is the only way to publish a transition. Nix builds are serialized per repository, because each repository store has one writer, and capped node-wide at two concurrent build containers by the network manager's build attachment limit; image pulls and the preparation of the proxy image are allowed to run independently.

One operator loop serves one instance, and an instance pins one deployment version for its whole life. The config of the loop never changes, and a new version reaches the node as a new instance with its own loop. A preparer status or a runner status therefore carries no version: it is the status of the instance, and so of the version the instance pins. The loop holds one preparation and one runner and never compares versions.

The proxy of the node is the one exception: instance 1 keeps its id across releases, and its config version follows the release ([The software of a node](#the-software-of-a-node)). When an update brings it another config version, or when the newest container of the placement was made under another config version at the start of the loop (`runner.PlacementVersion`), the loop stops its runner and prepares the image of the release again (`releaseChanged` in `lib/engine/operator.go`).

Decision flow:

- At the start of the loop — reattach the preparer. A status that is absent or not `READY` starts a preparation. A `READY` status is kept after its runtime inputs and its image are checked.
- Target `FINALIZED` — cancel the preparation, stop the runner, end the loop.
- Target `TERMINATE` — stop the runner and write the terminal `STOPPED` status.
- A target that wants the workload running, a `READY` preparer status and no runner — create the runner. With `ROLLOVER` the runner is created as a candidate.
- A persisted `READY` container image that is absent or not unpacked locally — prepare the same version again without changing desired-state history.
- A container spawn that reports a locally unavailable image — stop retrying that image, signal the operator, and prepare the same version again.

`Stop()` is synchronous. The operator waits until the runner has stopped and written terminal status before moving on. Same-version artifact repair waits until the replacement preparation has published a non-`READY` transition before accepting its terminal `READY`, so a queued runner update carrying the stale preparer status cannot restart the missing image.

Container deployments can opt into `ContainerSpec.upgrade_strategy = ROLLOVER`. The operator starts a candidate runner for the prepared instance, waits for its readiness signal, promotes it, and stops the old runner. `RECREATE` preserves the stop-then-start behavior above; the strategy is never unspecified (the schema rejects it). Virtual networking can promote without host-port bind contention; host networking requires the workload to defer binding conflicting host ports until after readiness.

A candidate publishes status to its instance throughout, the same as any other runner. It has no incumbent to clobber: an instance's config is pinned to its version, so a candidate is only ever created when nothing is running for that instance. It publishes `STARTING` until the readiness signal arrives and `RUNNING` only after, because `RUNNING` is what tells the scheduler it may hand the placement the instance address. A candidate that crashes before signalling is recorded as `CRASHED` and respawned with the usual backoff; the readiness timeout is a deadline across every attempt, and expiring it stops the candidate and releases the operator, which keeps the old runner active. Suppressing these writes previously made a candidate that crashed during startup invisible and, because no status change was published, left the operator with nothing to react to and the rollout stalled.

A candidate is still a candidate after an agent restart. The operator reattaches a placement as a candidate, not as its current runner, when the strategy is `ROLLOVER` and the last published runner status of the instance is `STARTING`, or `CRASHED` while the target is still `RUN_STANDBY`; nothing else records that a placement has not reported ready, and a serving placement that crashed restarts as an ordinary runner. An adopted candidate keeps `STARTING` and listens again on the same readiness socket path: the run's readiness directory is the container's bind mount, so it is reused and only the dead socket file in it is replaced. If the directory is gone the container is replaced by a fresh candidate run. The readiness deadline is held in memory, so the timeout starts again from the restart. A signal sent while no agent was listening is lost, so a workload should treat a failed send as fatal and exit; it is then respawned and warms up again. Reattached as an ordinary runner, a warming candidate used to publish `RUNNING` at once, and the scheduler promoted it and stopped the placement that was serving.

A `CRASHED` status says why when the agent ended the container itself or could not start it. Every such path publishes through `containerRunner.crashed(reason)`, which sets `RunnerStatus.crash_reason`; `updateStatus` clears it, so the reason is on that one status and never on a later one. The reasons are `NETWORK_RECOVERY_FAILED` (reattach could not rebuild the network of an adopted container), `NETWORK_PUBLISH_FAILED` (the inbound address of a started container could not be claimed), `READINESS_LISTENER_FAILED` (the readiness listener of a candidate failed, or could not be resumed on reattach), `READINESS_TIMED_OUT` and `START_FAILED` (`ctrd.RunTask` returned an error other than a missing image, so no container ran). A container that exits on its own has no reason and carries its `exit_code`; that includes a candidate that exits before it signals. `stopAdoptedTask` returns the exit code it waited for, so a container the agent stops after a reattach carries both the reason and the code of the signal (143 or 137). The reason is an enum and not a string: the set is closed, the Web UI owns the wording, and the error text stays in the agent log. The field has no `defined_only` rule, because a secondary upgraded first may send a value the primary does not know yet.

## Preparers

`nixdocker.Preparer` derives a node-local image ref from a cache schema version, the Nix repository/flake/target, the node platform, and `ContainerSpec.Version`. The ref is `opendeploy.local/nix-docker-build/v2/{sourceHash}:{commit}` and is intentionally independent of deployment ID and runtime-only config. The preparer reuses that image when it is already present and unpacked in containerd. Bumping the cache schema version creates a new image namespace and lazily invalidates images produced under older preparer semantics; `v2` is the nix2container contract.

A cache miss takes the repository's build slot (`nixstore.Manager.Acquire`, one build at a time per repository key, the hex SHA-256 of the trimmed repository URL that the Git manager also uses), asks `repo/git.Manager` to prepare a local checkout at the desired commit, and verifies the configured repository-relative `flake.nix` path is still a regular file in that checkout. `nixstore.Manager.Ensure` then makes sure the build image is present (the pinned `nixos/nix` digest, overridable with `OPENDEPLOY_NIX_BUILD_IMAGE`), seeds a template for that image digest once per node by copying the image's `/nix` out of a maintenance container, and creates the repository store from the template with `cp -al` for `store/` and a plain copy of `var/`. A store seeded from an older image digest, or one with an outstanding operator reset, is deleted and reseeded before the build. The store layout is `/var/lib/opendeploy-nix/{template/<digest>/nix, stores/<key>/{nix, tmp/<build>, store.json, verified-layers.json}, etc/nix.conf}`.

The build runs through `ctrd.Client.RunBuild`: the pinned image as container root, the store read-write at `/nix`, the checkout read-only at `/build/src` with its `.git` entry masked, the node's generated `nix.conf`, a per-build scratch directory at `/build/tmp` backing `TMPDIR` and `HOME`, and, when `OPENDEPLOY_NIX_BUILD_CA_BUNDLE` is set, that bundle mounted with `SSL_CERT_FILE`, `NIX_SSL_CERT_FILE` and `GIT_SSL_CAINFO` pointing at it. Nothing else from the agent environment is forwarded and the container receives no credentials. The command is `nix build --no-update-lock-file --no-link --print-out-paths -L path:/build/src?dir=<flake dir>[#<target>]`; a `path:` reference keeps `nix` from running Git against the checkout. The container joins a build network attachment created by the network manager under the reserved deployment identity in space 0: DNS through netproxy, egress to public addresses, and no reachability of the cluster prefix, peer node underlay addresses, link-local or loopback ranges, with at most two attachments per node. It runs under the runtime default seccomp profile and capability set with a memory limit, CPU quota and pids limit from `OPENDEPLOY_NIX_BUILD_MEMORY_MB`, `OPENDEPLOY_NIX_BUILD_CPUS` and `OPENDEPLOY_NIX_BUILD_PIDS` (defaults: three quarters of the node's memory with a 512 MiB floor, every CPU, 4096 pids), and an open-file limit (`RLIMIT_NOFILE`) from `OPENDEPLOY_NIX_BUILD_FILE_DESCRIPTORS` (default 4096) in place of `ctrd`'s 2048 default, which builders inherit as children of the container process. Stdout and stderr stream to the prepare log; an OOM kill recorded in the container cgroup is reported as a memory limit failure, and a `nix` failure whose log mentions an authentication prompt is reported as a flake input that needs credentials.

The last stdout line is the store path of the flake output, which must be a `nix2container.buildImage` image description: JSON naming the OCI config and every layer with its digest, size, diff id and store paths. `nix2container.Ingest` reads the description from the repository store, regenerates each layer tar from the store paths under that root with entry names rewritten to `/nix/store`, hashes it while writing it to the containerd content store, writes the config and manifest, tags the local ref and unpacks it. A layer is written from an existing blob only when its digest appears in the agent's own verified record for that store (`verified-layers.json`, keyed by the sorted path set); a digest claimed by the description that the agent has not computed is regenerated, and a mismatch fails the import. No file produced by a build is ever executed on the host.

After a build that made an image the store is measured and, above `OPENDEPLOY_NIX_STORE_SIZE_CAP_MB` (default 15 GiB), `nix store gc` runs in a maintenance container. The measurement walks every file of the store, so it runs in the background after the preparer has reported the image ready (`Manager.AfterBuild` in `prepare/nixstore/lifecycle.go`) and a deployment does not wait for it. It keeps the build slot of the repository until it is done, so the next build of the repository waits for it. The size, the number of store paths, the time the walk took and what a collection freed are lines of the agent's log under the `NixStore` tag, and are not in the build output. A background loop on every node deletes and reseeds stores older than `OPENDEPLOY_NIX_STORE_RESET_HOURS` (default 7 days) and stores with an operator reset outstanding, always under the repository's build slot. Operator resets are requested through `POST /v1/nix-store/reset` (cluster update authority), persisted on the primary in `nix_store_resets`, applied to the primary's own stores, and sent to every secondary at the head of its cluster session and on change; each node reseeds a store before its next build when the request is newer than the store's seed time. The store is a cache: the containerd image is the durable artifact and `--no-link` leaves no garbage-collection roots. Poisoning a store is accepted rather than prevented: the build container runs `nix` as the store owner, so any code executing inside a build of a repository can write that repository's store. The bounds are containment (a store is private to one repository, and whoever can put code into its build already controls everything it deploys), the builder split (derivation builders run as `nixbld` users and cannot write the store or persist once removed from the lockfile), and the scheduled and operator resets, which return a store to its seeded state. Layer digests in the image JSON do not detect poisoning, since they are computed inside the build from the store as it is; they exist for the layer-reuse verification above.

The primary validates every effective transition to a running Nix source before persisting it. The desired version must be a full commit hash; validation contacts the remote, fetches that exact repository-wide commit, verifies its identity, and checks the Git tree entry for the flake path is a regular file rather than a directory, symlink, submodule, or missing path. Branches and 25-entry commit lists are discovery data only. Stopped deployments retain structural validation but may save sources that are currently inaccessible. Checkout validation remains defense in depth on the machine that prepares the deployment. Validation, version discovery, and preparation share the Git manager and its bare partial metadata cache under the data directory.

Clone URLs are credential-free. The GitHub token is supplied per invocation through `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_0`/`GIT_CONFIG_VALUE_0` as an `http.extraHeader` scoped to `https://github.com/`, so it is never written to `.git/config` by clone or `remote set-url` and never appears in `/proc/<pid>/cmdline`. `GIT_TERMINAL_PROMPT=0` makes a missing or rejected token fail rather than block. Checkouts holding a token in `.git/config` from an earlier version are rewritten on their next use, because `EnsureCheckout` and `ensureMetadataRepo` set the remote URL on every call. This requires git 2.31 or newer.

`containerimage.Prepare` pulls `workload.container.source.remote_image.image` plus the workload version tag/digest into containerd and unpacks it. GHCR (`ghcr.io`) discovery and pulls share `registryauth.Client`, which loads the configured GitHub credential for each operation. The PAT is sent only to `https://ghcr.io/token`; image requests use the exchanged registry bearer token, and authorization is stripped from requests to other hosts or insecure URLs, including redirects and pagination. Other registries remain anonymous and never load the GitHub credential. The operator supplies the primary secret provider or the secondary’s existing primary-backed credential provider; workers assigned GHCR images are authorized to fetch the credential, as are workers assigned Nix builds.

`opendeployrelease.Preparer` serves the software of the node alone. `FetchBinary` returns the binary of a release for the architecture of the node whose SHA-256 is the hash the node states: a binary the node holds with that hash, or one it downloads (`opendeploy-linux-<arch>` of the GitHub release), stages, hashes and renames into place only when the hash matches. With no hash, which only a node the conversion to format 7 wrote can state, it returns a binary the node already holds and downloads none. `PrepareImage` fetches the binary of the release of the proxy instance with the hash `Want` recorded from `software.net` and packages it into the `opendeploy-net:<release>` OCI image. Both download through `repo/github.Client`, which is unauthenticated: the OpenDeploy release repository is public, so releases do not require distributing the GitHub token to workers.

Asset, secret, and plain value preparation dependencies are grouped in one instance-owned `runtimeinputs.RuntimeInputs`. It owns the validated in-memory secret and plain value caches as well as the providers that populate them. The operator uses this service before artifact preparation and explicitly passes the same instance to container runners for typed env-ref expansion at spawn and respawn. Every deployment strategy passes through this common stage before artifact preparation. On process-start reattachment, the operator rechecks runtime inputs and verifies that a persisted container image is locally present and unpacked before reusing it.

When reattachment finds a prepared instance whose inputs are unavailable, the operator retries the inputs in the background rather than re-preparing: re-preparing fetches the same inputs from the same place and would publish a terminal failure nothing retries out of. The retry publishes the inputs stage so the stuck instance is visible, while the recorded artifact and the `READY` rollup both survive it.

Primary backup restore preserves desired config and append-only status history, but runtime observations belong to the machine that produced the backup. The installer clears the mutable current preparer and runner fields for the deployments assigned to the replacement primary (`nodes.InvalidateNodeRuntimeState`). Their unchanged versions are then prepared normally on first startup. Secondary statuses are retained because surviving secondaries reconcile their own local runtime state.

Prepare output is written to `{PrepareOutputDir}/{deploymentID}/v{version}.log`, where `version` is the deployment version of the instance that prepares. Every version prepares, so a stop, a start and a forced restart each write a file of their own. Releases up to v0.0.635 wrote `{specVersion}.log`; those files stay on disk and are not served, because nothing maps a deployment version to the removed number.
OpenDeploy-generated entries use `==> message` and failures use `==> ERROR: message`; subprocess output is streamed unchanged between those entries.

## Host privileges

The agent runs as root. The installed unit sets `User=root`, `Group=root` and `NoNewPrivileges=yes`, and grants no ambient capabilities. No `opendeploy` account, sudoers drop-in, or socket group exists on a node installed by a release that runs as root.

- **Trust boundary.** The agent is the node's control plane: it starts containers, creates network namespaces, writes nftables rules, and restarts its own unit and the containerd unit. Compromise of the agent is compromise of the node. [security-severity.md](security-severity.md) states how findings treat this.
- **Ownership.** Every runtime root and everything the agent writes below it is `root:root`. Two things are given to a workload instead: the default data volume directory and the issued TLS files of a deployment are owned by the uid and gid the container's process runs as, and the contents of a volume are whatever the container wrote. The agent takes that uid and gid from the container's OCI spec, after containerd has created the container and before the task starts (`ContainerSpec.BeforeStart` in `lib/engine/ctrd`, `prepareMountSources` in the runner). containerd has resolved the user by then, whether it came from `runtime.user` as a number, from `runtime.user` as a name in the image's `/etc/passwd`, or from the image's own `USER`. No account on the node is looked up, and a container never depends on one. A numeric `user` with no entry in the image's `/etc/passwd` gets gid 0. A failed owner change fails the start. A numeric uid inside a volume is the container's, including when it equals a host account's uid. Access a container needs to other agent-owned paths is granted by mode (the readiness socket is `0666` in a `0777` run directory), not by ownership.
- **Root modes.** The volume, asset cache and Nix store roots are `0700`, set by `ainit` at every agent start and by the installer. A container reaches a bind mount through its own mount namespace and never walks the host directories above the mount source, so those directories need no access for other users, and containerd resolves a mount source as root. A local account on a node cannot list the asset cache or enter a volume by path, including an account whose uid equals a container's. The directories below a root keep their modes: a volume directory is `0755` and owned by its container's user, so that another deployment mounting it read-only under a different uid can read it, and asset files are `0644` because a file mount is checked against the file's own mode. Without a user namespace a host account with the uid and gid of a container's process can still reach that container's files through `/proc/<pid>/root`. The kernel does not honour a setuid bit reached that way, because it treats a mount of another mount namespace as `nosuid`, but a device node a root workload created there can be opened. Nodes are meant to be dedicated machines with no other local users. The releases root stays `0755`: it holds the public release binaries, only root writes there, and the release preparer keeps every directory on the way to a binary traversable.
- **Host-side children.** `git` (`lib/repo/git`) and the backup child (`app/primary/backup`) run as root. `git` receives the agent's environment with `GIT_CONFIG_*` and `HOME` replaced; `HOME` is the Git cache directory, so root's own `~/.gitconfig` on the host has no effect. `ssh`, started by `git` for `git@` repositories, reads keys from root's home directory.
- **containerd.** The bundled daemon also runs as root. Its socket is `root:root 0660`; `config.toml` sets no `gid`.
- **Unit restarts.** The upgrade of the agent restarts it with `systemd-run --no-block systemctl restart opendeploy.service`, so the restart command is not a member of the cgroup being restarted. The runtime reconcile restarts `opendeploy-containerd.service` with `systemctl`.
- **Unit hardening.** Options that give the service a private mount namespace (`PrivateTmp`, `ProtectSystem`, `ProtectHome`, `ProtectKernelLogs`) are not set. The agent bind-mounts named network namespaces under `/run/netns`, and containerd, which runs in the host mount namespace, must see them.
- **Installer.** `install`, `upgrade` and `uninstall` require root. The installer creates directories with a mode and does not change the ownership of existing files. `install` and `upgrade` refuse a node whose data directory exists and is not owned by root, so a node is never left with a root agent over files of the old account.

Nodes installed before the agent ran as root keep the old unit (`User=opendeploy` with ambient capabilities) until `opendeploy upgrade` runs on them as root, because an agent cannot rewrite its own unit from the unprivileged account. On such a node the agent logs a warning at start and prefixes the two `systemctl` restarts with `sudo -n`, which the old sudoers drop-in allows. This fallback exists for the transition only. [upgrade_log.md](../../upgrade_log.md) lists the per-node commands that move a node to the root layout.

## Filesystem layout

`ainit` derives and creates the fixed primary/secondary runtime roots before opening databases or starting engine components, and sets the mode of each on every start (see [Host privileges](#host-privileges) for the modes). These include the asset cache, local large-asset store, Git cache parents, netproxy state directory, readiness and resolver roots, the root of the session directories of the instances, worker TLS directory, ACME cache, releases, volumes, and build/run log roots. Dataplane only derives these paths because its netproxy directory is mounted read-only.

Operations continue to create dynamic descendants whose names or ownership are runtime-specific: deployment log directories, release versions, Git repositories and worktrees, deployment volumes, readiness run directories, and generated resolver directories. Code using a fixed root assumes `ainit` has already created it.

## Runners

`Runner` remains a small interface so internal and future runner variants can coexist:

```go
type Runner interface {
    Stop()
    ArtifactMissing() <-chan struct{}
    // Serve claims the instance's stable inbound address for this placement
    // (host route plus published host ports); idempotent, called by the
    // operator whenever the placement's target state is RUN_SERVING.
    Serve() error
}
```

Public deployments run through `containerRunner`. It creates one containerd container per run, named `opendeploy-{deploymentID}-{version}-{instanceID}-{run}` (the prefix without the run is the placement's container family), wires stdout/stderr through a dedicated binary log consumer, waits for task exit, and respawns with exponential backoff on crashes. The consumer appends to the deployment's 30-minute UTC bucket files, `{LogWALDir}/{deploymentID}/{YYYYMMDD_HHMM}.wal`, which every run of the deployment on the node shares (see [log-storage.md](log-storage.md)). Each record carries its timestamp, version, run number, and stdout/stderr stream. `version` is the deployment version of the placement's pinned config, the same number as in the container name: a placement runs exactly one deployment version and every new version (spec change, stop and start, restart) creates a new placement, so `(node, version, instance, run)` names one container lifetime even though each placement's runs restart at `1`. `run` starts at `1` and increments for each respawn within the placement. A rollover candidate has a newer deployment version, so its records stay distinct from the old runner's while the two overlap. Host-network deployments join the host network namespace. Virtual-network deployments get a pre-created Linux netns from `backend/lib/network`, and the containerd OCI spec joins that namespace.

Run-log reads go through `lib/log/logmanager`, which queries the WAL buckets and the sealed parquet files of a deployment (see [log-storage.md](log-storage.md)).

Container runner behavior:

- Environment variables are `EnvVar` entries whose `value` is a union: `literal{value}`, `secret{secret: SecretRef}`, `plain_value{plain_value: PlainValueRef}`, `asset{key, asset: AssetRef}` (each ref the stable entity id and value version; `key` is the asset key copied at write time for display), or `address{deployment_id, space_id}`. An asset env ref resolves to the read-only implicit mount path `/opendeploy-env-assets/<asset_id>_<version>`. An address ref, at spawn, derives the target's stable inbound virtual IPv6 address `I` from the local cluster ULA prefix without fetching target deployment state. Address refs never expose `O`. A target must be virtual-networked and live in the referencing deployment's space or the global space (space 1). Target deletion and removal of virtual networking are rejected while references exist; a space move of the target rewrites the references to its clone (see [Space moves](api.md#space-moves)).
- Default data volume is created under `{dataDir}-volumes/{volumeID}/default` and mounted at `/data`, unless `runtime.default_volume.disabled` is set or `runtime.default_volume.container_path` overrides the destination. `{volumeID}` is the resolved volume of the deployment's config, `Deployment.ResolvedVolumeID()`; see [The volume id](#the-volume-id). Before each start the directory is given to the uid and gid the container runs as; the owner change is not recursive, so files written under an earlier `user` keep their owner. The directory is removed when no deployment holds the volume; see [Volume removal](#volume-removal).
- A cross-deployment mount names its source by deployment id and binds `{dataDir}-volumes/{volumeID}/default` of the source's volume. The node resolves the source through `runner.VolumeSweeper.VolumeOf`; see [The volume id](#the-volume-id). The source directory is not created by the mounting deployment. A source directory that does not exist fails the start.
- A container that cannot be created or started publishes `CRASHED` with the reason `START_FAILED` and is retried with the backoff. This covers a `user` name the image does not have, a mount source that cannot be prepared, and a task that containerd refuses to create. A missing image is not given the reason: it has its own handling and is not retried.
- Additional host mounts and OpenDeploy-managed asset mounts are translated to containerd bind mounts.
- `dev_shm_size_kb` (optional, at least 1) resizes the container's default `/dev/shm` tmpfs from containerd's default 64 MiB using a KiB value.
- `file_descriptor_limit` (optional, at least 1) overrides the OCI `RLIMIT_NOFILE`; when absent, OpenDeploy sets both soft and hard limits to `2048`.
- Every virtual container run gets a netns/veth pair, stable inbound IPv6 address `I`, run-scoped preferred outbound IPv6 address `O`, machine-local IPv4 egress address, and a host `/128` route for `O`. Both IPv6 addresses are assigned before process start; `I` has `preferred_lft=0`. Activation routes `I` to the current run, and optional nftables `port_forwarding` rules target that run.
- Rollover candidates get a per-run Unix socket directory mounted at `/run/opendeploy` and `OPENDEPLOY_READINESS_SOCK_PATH=/run/opendeploy/readiness.sock`. The app signals readiness by writing `ready\n` to that socket after warmup. In virtual mode, OpenDeploy promotes the candidate by replacing the `I` route and `port_forwarding` rules, then stops the old runner. The promoted run continues to use `O` as its preferred outbound source for its full lifetime. In host mode, rollover is cooperative: the candidate shares the host network namespace, so it must defer binding conflicting host ports until after readiness and then wait for the old runner to stop.
- Each run has its own cgroup: the runner states the `cgroupsPath` of the container, `/opendeploy/{container id}` or `/opendeploy/best_effort/{container id}`, and the id is unique per run. See [Container resources](#container-resources). The runner registers the run with `lib/metrics` (node-level resource sampler) once the task is up and deregisters it in `deleteTask`; see `docs/engineering/metrics.md`.
- Before every start the runner removes any other container in its family, since a crash between a task delete and the next create can leave one behind.
- At agent start, once the node's placements are known and before the operator creates runners, `runner.SweepForeignContainers` (`runner/sweep.go`) deletes containers in the namespace that belong to no instance on the node: ids outside the naming scheme and ids whose deployment and instance are unknown. Placement, not version, is the key, so a rollover's previous version is never touched. A foreign container with a running task is logged and left alone.
- The reattach paths also sweep the deployment's leftover network state (stale named namespaces and slot veths). The sweep runs while runners are still reattaching, so it skips every container of the deployment that containerd still holds for another placement: during a rollover the serving placement and the candidate reattach at once, and neither network is tracked by the new process until its own runner has recovered it. A runner clears only its own family's earlier runs and state no container exists for.
- Reattach lists the deployment's containers and takes those of its placement, matched by deployment id and instance id, rather than an exact id: the restart counter is only persisted after the task is created, so a crash in between leaves the running container one run ahead of the status. The newest run is adopted, its number is written back to the status, and older leftovers are removed. If nothing is running the runner starts fresh.
- A reattach settles what the previous agent process left before a `Stop()` acts. The runner holds no task until the adoption has found one, so `Stop()` waits for it: for the adopted task of a runner reattached to keep its container running, and for the whole run of a runner reattached to stop it, which signals and deletes the container itself. The lookup does not follow the cancellation of the runner. A listing that fails is asked again every 5 seconds until containerd answers (10 seconds per attempt), and the runner keeps the status it was reattached with meanwhile; a failed listing is never read as a placement with no container. A `Stop()` that went ahead used to cancel the lookup, the runner read that as no container, and `STOPPED` was published over a container that kept running with its network torn down, which the foreign container sweep leaves alone.
- The version in a container id is written and never matched. Releases up to v0.0.635 wrote the spec version there, so a container started by such a release has another number in its id than the deployment version. An upgraded agent adopts it by placement and keeps the number of the adopted id for the placement's later runs, its readiness directory and its resolver directory, because the running container has those paths mounted. A placement with no container to adopt uses the deployment version.
- Stop sends SIGTERM, waits up to 3 seconds, sends SIGKILL if needed, then deletes the task/container/snapshot.
- A lost exit stream is not an exit. containerd is restarted by package upgrades (needrestart after a libc update) and by bundled-binary upgrades, and its unit uses `KillMode=process` so shims and containers survive; only the gRPC wait stream breaks. When the stream yields an error the runner polls the task's status every second for up to a minute: still running means it re-issues the wait on the same handle and the container is never touched; stopped means the exit code is read from the retained task status; not found, or no answer within the window, is treated as an exit with unknown code and takes the normal crash path.

## Container resources

A deployment states what each of its instances reserves and is limited to in
`ContainerRuntime.resources` (`ContainerResources`: `memory_bytes`,
`cpu_millis`, `cpu_limit_millis`, `devices`). The primary decides whether an
instance fits its node ([api.md](api.md#the-resources-of-a-container)). This
section is what a node does with an instance it is given. The numbers are in
`lib/noderesources`.

A node needs cgroup v2: the tree at `/sys/fs/cgroup` is the unified one.
On a machine with cgroup v1 no container starts, since the spec of every
container holds v2 settings. A fresh install refuses such a machine before
it installs anything (`nodecapacity.Reader.UnifiedCgroups`, called by the
installer's `readMachine`). Nothing checks a node that is already
installed when its agent is upgraded.

A worker of a release up to v0.0.646 ignores the resources and runs the
instance with no limit and no device.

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
- A container started by an earlier release keeps the cgroup it was created
  with until its next run.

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
- The uninstall sweep kills and removes the whole tree under `/opendeploy`,
  the nested group included.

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
  (`nodecapacity.Reader.NvidiaSoftware`). The observer reads them with the
  capacity, at the start of the agent and every ten minutes. Nothing decides
  on them: a version does not say whether the CDI specification names a GPU.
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

- `Deployment.volume_id` is optional and fixed. It is at the root of `Deployment`, outside the spec.
- A deployment with no `volume_id` holds the volume named by its own id. Every deployment made by a create is in this state.
- A deployment with a `volume_id` holds the volume named by that number. It is the id of the deployment that first held the volume.
- `Deployment.ResolvedVolumeID()` (`apigen/model_ext.go`) returns the volume in both cases. Every reader uses it. The generated field `VolumeID` is read only where the stored value itself is the subject.

The primary keeps three rules (`domain/deployments`):

| Rule | Where | Error |
|---|---|---|
| A create that carries a `volume_id` is refused | `Service.Create`, before the write operation | `deployment_volume_id_not_allowed` (400) |
| An update keeps the stored `volume_id` | `inLockValidateDeploymentUpdate` refuses a record whose `volume_id` differs from the stored one. `pq.BuildDeploymentUpdate` copies the stored value into every new version, for every writer | `deployment_volume_id_fixed` (400) |
| No two live deployments resolve to one volume | `validateVolumeHolder`, under the write lock, for a create after its id is allocated and before `b.Apply`. An update cannot change the volume and is not checked | `deployment_volume_held` (409) |

No API request sets a `volume_id`. One writer does: a move to another space (`Engine.deploymentMove` in `storage/primarydb/state`, see [Space moves](api.md#space-moves)) creates the clone with `volume_id` set to the volume the source resolves to, so a second move copies the first holder's id. The move deletes the holder and creates the next one in one block, and it passes `validateVolumeHolder` a live state without the deleted deployment. In that block the `live` leaf of the node changes from the pair of the source and the volume to the pair of the clone and the same volume, in one frame, so the node never sees the volume without a holder and the sweep keeps the directory. The move requires a stopped source with no instance that has not reported `STOPPED`, so two deployments never run on one volume.

A node learns the volume of a deployment from two places:

- The pinned config of an instance on the node carries `volume_id`. The runner builds the default volume path of its own deployment from it.
- The `live` leaf of the node's branch of the projection tree pairs every live deployment of the node with its volume. A node holds no config of a deployment with no instance, so the leaf is the only source for a stopped one.

`runner.VolumeSweeper.VolumeOf` resolves a deployment id to a volume for a cross-deployment mount, in this order:

1. The pair of the live list.
2. The pinned config of an instance of that deployment on the node.
3. The deployment's own id.

The third case is what a node assumes before it has a list. It is right for every deployment with no `volume_id`. For a source with one, the directory named by its own id does not exist, and the start fails with `START_FAILED` and is retried. The runner resolves the source again at every start, so the retry that follows the list mounts the right directory.

`runner.DefaultVolumes` is the sweeper of the process. The reconciler sets it when it starts, before the operator runs.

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

A primary restored from a backup taken before a deployment was created does not know that deployment, and its node removes the volume. Deployment ids are never reused, and a volume id is a deployment id, so a volume directory passes to another deployment only through a `volume_id` that names it.

## Networking

Each node runs its containers in local network namespaces and routes to other nodes over WireGuard. See `docs/engineering/networking.md` for details.

The runner only consumes networking primitives. It derives `I` from cluster prefix, space, deployment, and ordinal, and derives `O` from those fields plus normalized nonzero placement and run slots, the placement slot taken from the instance id. Raw instance ids and run numbers remain full-width outside address derivation. The runner asks the network manager to prepare both addresses and the `O` route, activates `I` for the published run, passes the netns path to containerd, and writes a generated `resolv.conf` when netproxy DNS is known. Endpoints are derived from instance assignments, not written by the runner. DNS, endpoint state, ingress, and typed Address refs expose `I`, never `O`.

Cross-node WireGuard routing, ingress, and policy enforcement are outside the runner path: the network manager applies them from the node's projection.

The proxy of a node runs through `containerRunner`, as deployment 1 and instance 1 in space 0. Its addresses are derived from the id of the node in place of a deployment id (`addressDeployment` in `runner/container.go`), so the proxy of each node has an address every node can derive ([The software of a node](#the-software-of-a-node)).

## The software of a node

The agent and the proxy of a node are the software the node states, not deployments (`lib/nodesoftware`). A user states the release of each in `Node.software`, with the SHA-256 of its binary for the architecture of the node, the node states the release of the agent that runs in `NodeReported.agent`, and how it stands against the software it is told in its reported status ([The software of a node](api.md#the-software-of-a-node), [The statuses of a node](api.md#the-statuses-of-a-node)). The core reads `software` from the node's own entity in its projection and hands it to the reconciler in `DesiredState.software`, on a snapshot and on a frame that changed the node. A state with no `software` leaves what runs.

**The agent** is upgraded outside the instance engine (`reconciler.software` in `app/secondary/reconciler/software.go`):

- The running release is the version of the process and the SHA-256 of its own binary (`reconciler.RunningAgent`). The reconciler does not start when it cannot read it.
- When the wanted version differs from the running one, the reconciler fetches the binary of the wanted release with its hash (`opendeployrelease.FetchBinary`, see [Preparers](#preparers)), checks the hash of the file again, points `/var/lib/opendeploy/bin/opendeploy` at it with an atomic rename of a symlink, and restarts `opendeploy.service` with `systemd-run --no-block systemctl restart`. The restarted process runs the release, and its next report states it.
- One install runs at a time. A failure is logged and is the `AGENT` failure of the reported status of the node, with the reason, while the release it failed for is the wanted one. The same release is tried again after 5 minutes (`agentRetry`), and another release is tried at once.
- A binary that installs but fails to start is not rolled back.

**The proxy** runs through the instance engine as deployment 1 and instance 1 of every node, in space 0. Neither is an entity: the ids of deployments and of instances start at 2 ([Storage format 7](api.md#storage-format-7)). The core builds the instance from `software.net` (`nodesoftware.NetproxyInstance`): `opendeploy-net`, dedicated to the node, serving, with the fixed spec of `nodesoftware.NetproxySpec`: the image `opendeploy-net` at the release, the command `/opendeploy dataplane`, no default volume, an open-file limit of 65,536, `/var/lib/opendeploy/netproxy` mounted read-only, `RECREATE` and virtual networking. Its config version is a hash of the release (FNV-32a, 31 bits, never 0), so another release is another config version of the same instance. The core adds the instance to a desired state on a snapshot and when the release of the proxy changes.

- The image is built on the node from the release binary whose hash `software.net` states (`opendeployrelease.Preparer.Want` and `PrepareImage`).
- The core states no instance status of instance 1 to the primary. The reconciler keeps the last status of the instance with the release its config is of (`software.proxyStatus`), and the reported status of the node carries it as `proxy` (`ProxyStatus`). A restart of the proxy therefore writes the reported stream and never the `Node`.
- **The outcome of the software** (`software.outcome`). The agent has an outcome when it runs the wanted release or its install of that release failed. The proxy has one when its instance is of the wanted release and its runner is `RUNNING`, or `CRASHED` (the `PROXY` failure "the proxy crashed"), or its inputs or its image are `FAILED` (the `PROXY` failure "the image of the proxy could not be prepared"). While either has none, the node states no status. A node that is told no software has an outcome.
- The address of the proxy, and the DNS address of every container on the node, is `Prefix.InboundAddr(0, <node id>, 0)` (`network.NetproxyAddr`). Space 0 holds no deployment, so the slot is free, and every node derives the address of every other node's proxy from the members. The runner derives the addresses of the proxy from the node id in place of a deployment id.
- The node stores the log of its agent as deployment 0, stating the id of its node in each record once the core knows it (`log.SetSystemLogNode`), and the log and the metrics of its proxy as deployment 1 ([log-storage.md](log-storage.md), [metrics.md](metrics.md)).

## Node profiles

A node profile is the configuration of the machine that a node applies when the node references the profile (`NodeProfile`, [Node profiles](api.md#node-profiles)). A node that references none leaves the machine as it is. A section of a profile that is absent is not managed, and a section that is present is owned whole by the node. The sections are `ssh`, the OpenSSH server, and `sudo`, the accounts with passwordless sudo.

The core hands the profile to the reconciler as `DesiredState.profile`, whole and with its version, on every desired state, and absent while the node references none. The reconciler applies it on a goroutine of its own (`reconciler.profiles` in `app/secondary/reconciler/profile.go`). Each section is applied and fails on its own, so a failure of one leaves the other applied.

The SSH section:

- **What it writes.** The keys of each account go to a file named by the account in `/etc/ssh/opendeploy_authorized_keys/` (directory `0755`, files `0644`, owned by root), one key a line with its comment. An account takes the keys of every group of the section that lists it, in the order of the groups and a key once (`accountKeys`). A file of an account the section no longer lists is removed. A drop-in, `/etc/ssh/sshd_config.d/00-opendeploy.conf`, sets `PasswordAuthentication` and `ChallengeResponseAuthentication` to the section's choice and `AuthorizedKeysFile` to `/etc/ssh/opendeploy_authorized_keys/%u`, so sshd reads the file of the account a connection signs in to. In `EXACT` mode that is the only file, and the drop-in also sets `AuthorizedKeysCommand none`: the keys of the profile are the only keys sshd accepts, an account the profile does not list accepts none, and no account's own `~/.ssh/authorized_keys` is read. In `ADDED` mode `AuthorizedKeysFile` goes on with `.ssh/authorized_keys .ssh/authorized_keys2`, the files OpenSSH reads by default, so each account keeps its own keys beside those of the profile. The node never writes a file in an account's home. The drop-in sorts before the drop-ins a distribution or cloud-init writes, because sshd takes the first value it reads of a keyword. Every file is written atomically.
- **The checks.** The main configuration, `/etc/ssh/sshd_config`, must hold an `Include` of the drop-in directory. After the files are written, `sshd -t` checks the configuration, and `sshd -T` must print the values of the section for `passwordauthentication` and `authorizedkeysfile`, and `none` for `authorizedkeyscommand` in `EXACT` mode, so a value another file sets first is a failure. A cloud image whose sshd asks a key command first (EC2 Instance Connect, for one) therefore fails in `EXACT` mode and works in `ADDED` mode. The node then reloads sshd with `systemctl try-reload-or-restart` on `ssh.service` or `sshd.service`, whichever unit is loaded. A reload keeps open sessions. A socket-activated sshd that does not run reads the files with its next connection.
- **The accounts.** The profile creates no account. On each attempt and every 30 seconds the reconciler looks up each account either section lists (`os/user`, which reads `/etc/passwd` in a build without cgo, so an account from LDAP is reported as missing) and states the accounts it does not find as `profile.missing_accounts` of the reported status of the node. A missing account is no failure: its file and its rule of sudo are written and give nothing until the account exists.
- **A failure** puts the files back as they were before the attempt, reloads again if the reload was what failed, and is the `PROFILE_SSH` failure of the reported status of the node, with the reason. The machine keeps the configuration it had. The same version of the profile is tried again after 5 minutes (`profileRetry`), and another version at once.
- **No section, no profile, an eviction.** A profile with no `ssh` section, a node that references no profile, and the eviction of the node each remove the drop-in and the directory of keys and reload sshd, which returns the machine to its own configuration.

The sudo section:

- **What it writes.** One file, `/etc/sudoers.d/zz-opendeploy` (mode `0440`, owned by root), with the line `<account> ALL=(ALL:ALL) NOPASSWD: ALL` for each account of `passwordless_users`. sudo takes the last rule that matches, so the name sorts after the files a distribution or cloud-init writes. The section adds a rule and removes none: an account that another file of the machine gives passwordless sudo to keeps it.
- **The checks.** The main configuration, `/etc/sudoers`, must hold an `@includedir` or `#includedir` of `/etc/sudoers.d`. The reconciler writes the file beside its place as `zz-opendeploy.tmp`, which sudo does not read because the name holds a dot, has `visudo -c -f` check it, and renames it into place. A file visudo refuses is removed, so sudo never reads a rule that failed. sudo reads its files on each run, and nothing is reloaded.
- **A failure** is the `PROFILE_SUDO` failure of the reported status of the node, with the reason, and is tried again as a failure of the SSH section is.
- **No section, no profile, an eviction** remove the file.

Both sections:

- **Drift.** Every 30 seconds the reconciler compares the files with the profile, and writes and checks them again when they differ, for example after a hand edit.
- **A restart.** The node keeps no record of what it applied. On the first desired state the reconciler reads the files: when they hold the sections of the wanted profile, that profile is applied, and otherwise it applies it. The reconciler touches no file until the first desired state.

The node states the outcome in its reported status ([The statuses of a node](api.md#the-statuses-of-a-node)): `profile` is the id and the version of the profile the outcome is of, with the missing accounts, and a `PROFILE_SSH` or a `PROFILE_SUDO` failure states the reason of its section. The profile has an outcome once the last attempt was of the wanted profile and version (`profiles.outcome`).

## The status of a node

The reconciler reports one `NodeReportedStatus` for the node (`reconciler.reportNodeStatus` in `app/secondary/reconciler/nodestatus.go`), from the outcome of the software and the outcome of the profile:

- It reports nothing while either has no outcome, and nothing before a desired state gave it the version of the node (`DesiredState.node_version`).
- The status states that version, the failures in the order `AGENT`, `PROXY`, `PROFILE_SSH`, `PROFILE_SUDO`, the status of the proxy, the profile and the versions of the runtimes (`runtimebin.InstalledSummary`).
- It reports a status only when it is another one than the last it reported. The software and the profiles call it on each change, and so does every desired state.
- The core holds the last status and states it to the primary over the session ([The statuses of a node](api.md#the-statuses-of-a-node)).

## The session socket of an instance

An instance of a deployment that runs as a service account asks the core of its node for a session over a Unix socket. What the session is, and when it is valid, is in [auth.md](auth.md#the-session-of-an-instance). This section is what a node does.

| Part | Where |
|---|---|
| The directory of an instance | `<data dir>/instance-sessions/<instance id>`, mode `0755` (`instancesession.HostDir`, the root `StaticConfig.InstanceSessionsDir`) |
| The socket | `session.sock` in that directory, mode `0666` |
| In the container | The directory mounted read-only at `/run/opendeploy-session`, and `OPENDEPLOY_SESSION_SOCK_PATH=/run/opendeploy-session/session.sock` |
| The listeners | `core.instanceSessions` (`app/secondary/core/instance_sessions.go`) |
| The mount and the variable | `containerRunner.run` (`lib/engine/runner/container.go`), for a deployment whose spec names an account |

- The core holds one listener for each instance of its view whose deployment version names an account (`instanceSessions.Align`). It makes the directory and the listener before it hands the reconciler the desired state that holds the instance, so the directory exists when the runner mounts it.
- The listener that takes a connection is the identity of the caller. A request names no instance and no account.
- The directory is mounted, not the socket file. A socket the core makes again after a restart appears in the container. The mount is read-only, so a workload cannot remove the socket, and a connection to it still works.
- The core closes the listener and removes the directory when the instance leaves its view. It listens again when the account of the instance changed.
- A container in host networking is served the same way.

The protocol is one HTTP `POST /v1/instance-session` on a connection, with protobuf bodies as the API has them (`api-contract/model/service_accounts.proto`, `datamodel/wire/instance_session.dm`):

| Message | Fields |
|---|---|
| `InstanceSessionRequest` | `secret_sha256`: the SHA-256 of a secret the container made, 32 bytes |
| `InstanceSessionReply` | A union: `session` or `error` |
| `InstanceSessionGranted` | `session_id`, `renew_after_seconds` (6 hours), `api_origin` (`scheme://host:port` of the Web UI listener), `api_ca_pem` (the CA of that listener when the primary made it itself, and empty otherwise) |
| `InstanceSessionError` | A union of `temporary` (with `retry_after_seconds`) and `refused`, and a `message` for a log |

The container forms its token as `s_<session_id>.<secret>` and sends it as a bearer token to `api_origin`. It asks for another session after `renew_after_seconds`, and when the API answers 401.

What the core does with a request (`instanceSessions.answer`):

| Case | Reply |
|---|---|
| The body is larger than 1 KiB, does not decode, or states no hash of 32 bytes | `refused` |
| The instance asked more than 4 times in a burst (one more each minute), or holds 8 open requests | `temporary`, with the time to wait |
| The node has no session with the primary, or the write got no answer in 20 seconds | `temporary`, 5 seconds |
| The primary refused the write | `refused` |
| The primary made the session | `session` |

- The core states the write through the sender of its cluster session (`SessionWrites.Create`), which answers with the id the primary gave the session (`NodeWriteReply.entity_ids`).
- The primary states the origin of its API at the head of every cluster session (`MsgToSecondary.api`, `primary.apiEndpoint`). The node keeps it in memory and stores nothing.
- The protocol has no state. The core holds nothing for a container between two requests, so a failed request is answered by another request.
- A read deadline of 5 seconds bounds a slow client. A connection carries one request.

## Containerd Runtime

OpenDeploy runs its own bundled containerd provisioned by the installer as `opendeploy-containerd.service`. Runtime binaries/config live under `/var/lib/opendeploy/runtime/`; containerd root state lives under `/var/lib/opendeploy-containerd/`; transient state lives under `/run/opendeploy-containerd/`; the socket is `/run/opendeploy/containerd.sock`, reachable by root only.

**Runtime upgrades.** At agent start, before anything else starts, `lib/runtimebin` (`ReconcileAtStartup`) compares the containerd and runc symlinks under `/var/lib/opendeploy/runtime/bin` with the versions the release pins. When a pin moved it downloads and verifies the component, flips the symlinks, restarts `opendeploy-containerd.service`, waits for the daemon to report the new version, and rolls the symlinks back if it does not. It never downgrades and never blocks boot: a failure is logged and the node continues on the installed runtime. A release that moves the pin therefore reaches a node on its next agent restart, including an agent upgrade from the Nodes page, and `opendeploy upgrade` runs the same code. Nodes report the installed versions in their status (`runtime_versions`), and the Cluster page shows them. The installer uses the same pin table, download, checksum and symlink code. There is no per-node hold-back, no independent rollback of the runtime, and no operator-visible run log for the swap.

The deployment runtime supports Linux only. The `ctrd` client is compiled on all platforms so platform-independent unit tests run on macOS; container operations still require an accessible containerd daemon and Linux runtime. The networking package retains non-Linux stubs.

## Backoff

Container crash backoff is 1 second to 1 hour, doubling per consecutive crash. If a container runs for at least 15 seconds before crashing, the local crash count resets.

## Storage Failure Policy

On a node, the core's calls to its database (`storage/secondarydb`) panic when a write fails, an internal invariant violation. The process is expected to run under a supervisor that restarts it; the reconciler rebuilds its in-memory state from the first snapshot.

The primary's store has no `Must*` variants. Every statement of `pq` passes one SQL seam, and an error there other than no row, an ended context or a busy lock stops the process (see [A storage error stops the process](api.md#a-storage-error-stops-the-process)).

Rules for new code on the worker store:

- Writes use `Must*`.
- Reads where the key is an internal invariant use `Must*`.
- Reads driven by user input where "not found" is expected use non-`Must*` and translate to `ApiErr`.
