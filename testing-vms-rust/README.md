# Rust self-hosted end-to-end tests

Run from `testing-vms-rust/`. This fork has its own Rust client tests, Playwright
sources, VM orchestrator, fixture mirror, reports, test CA and VM names. The
original Go tests remain under `testing-vms/`.

Run `./run.sh all` for the native, Chromium, Linux service and remote worker
profiles in sequence. The two Linux runs share a fresh build and each uses its
own temporary guest. The extended four-VM matrix remains a separate command.

## Native and browser checks

```sh
(cd e2e && npm ci && npx playwright install chromium)
./run.sh
```

Install the Rust toolchain specified by `rust/rust-toolchain.toml`, OpenSSL, the
WASM target and matching wasm-bindgen CLI, Node, pnpm and npm. The
agent browser fixture also uses Python 3.9+ with the `cryptography`
package (version 40 or later). The default run
builds the Rust node executable with its install and restore subcommands, runs the native cases,
builds `frontend-rust/dist` including its Rust WASM client, then runs Chromium.
Choose `./run.sh native` or `./run.sh browser` to run one part. With
`OPD_PREBUILT=true` the native binaries and the browser distribution must
already match the checkout. Set `OPD_BIN_DIR` to select another binary directory.

With the node and browser already built, `node browser.mjs --signed`
pins the local worker to the genesis digest from initialization and
enables verification of invitation proofs. A standalone worker
enrols from a fresh signed link, checks the control sequence on approval
and replays the signed history. Chromium virtual
authenticators cover administrator creation, signing activation, workload
secret creation and reveal, a second browser cancelling the first passkey
prompt and retrying both invitation and recovery, both approvals,
rejection of the old passkey and spent recovery
link, login with the replacement, rename, passkey registration and
revocation, logout and refusal of the old bearer. The test checks that the worker stored
both the registration and revocation of the new key and advanced after
logout. Use `OPD_TEST_CUSTODY=tdh2a` to exercise the threshold option.

Run `./run.sh custody` for the complete custody matrix. It builds once and
runs the native tests followed by Chromium for `standard` and
`tdh2a`. For one browser configuration, run
`OPD_TEST_CUSTODY=tdh2a ./run.sh browser`. The default browser run uses
`standard`. The native suite exercises both modes, including reconnect,
refusal of a suite change, eviction and historical reads. A member holds
no custodial key from its admission: the native suite and the browser flow
entitle the key of the worker with a decision of the root
(`root propose entitlement` in the browser flow) before they wait for its
custody. A node is evicted only once its principal holds no entitlement,
so the native suite deletes the entitlement with a second decision first.
In both custody suites it restores a physical backup on a fresh host,
checks that replacement requires explicit head acceptance and opens an
earlier secret after restart. TDH2a also requires a fresh pair.

Each test starts fresh processes and uses temporary local storage and loopback
ports. The native client verifies login and live state, enrollment approval,
mTLS and reconnection, rejection of reused upload tickets, and secret and
asset recovery after a hard stop. It admits the first administrator with the
root phrase that the installer prints. The browser exercises real WebAuthn
using a virtual
authenticator, the WASM client, invite approval, recovery, live permissions,
agent links, service-account edits, secrets, a 17 MiB browser upload,
deployment history and an upgrade request for an offline member. It
publishes HTTPS for a stopped deployment, switches the hostname to TLS
passthrough, then withdraws it and checks the deployment is still at v1.
The worker in observation mode follows the cluster stream without launching a Linux child.
The host release list contains fixture files for UI discovery only.

## Large transfer check

The optional native TLS test streams 3 GiB plus 31 bytes from the client
to the primary, reads the file back, checks every byte and tries to reuse
the download ticket. Allow space for two copies during the transfer.

```sh
(cd ../rust && OPS_TEST_LARGE_TRANSFER=1 cargo test --locked --all-features -p runtime --test runtime tls_websocket)
```

## Linux services and running workloads

```sh
./run.sh systemd
```

This also requires Go, Docker, Python 3, OpenSSH, Lima and space for one
temporary Ubuntu guest. `build-linux.sh` stages arm64 or amd64 Linux binaries,
the matching Go reconciler, web UI, two node releases and
their checksums. A randomly named 2 GiB guest with no shared directories is
created for the run. The script removes this guest on exit. Only a local SSH
forward reaches the guest's HTTP listener. The test checks a primary-only
installation first. It then installs a combined node in a new data
directory and verifies that one systemd main PID serves both roles and
the worker connects over mTLS.

The private loopback registry serves a static build of `testexamples/loadgen`
as a real OCI image. Tests create a deployment, wait for reported status,
read its logs and metrics, stop it, then launch a new instance using a secret,
plain value and mounted asset. Guest assertions verify its HTTP response,
environment and actual asset contents. A probe inside the container requests
a session from its mounted socket. The native client uses that session to read
state and attempt a write before and after a targeted grant. The session must
be refused after the instance ends. An invalid checksum must leave the
node untouched. A change of the worker release alone must replace both
binaries, restart the service and reconnect without restarting containerd,
loadgen or the proxy. The same container requests another session after
the upgrade. A change of the proxy release alone must then replace the
proxy container with one of the new binary, keep the agent process and
leave one veth of the proxy.
With `./run.sh all` or `OPD_BROWSER_CHECK=true ./run.sh systemd`, Chromium
also loads the installed frontend and verifies a live memory reading and
container logs through the WASM client. Use `OPD_BUILD_PROFILE=release`
to exercise optimized Linux binaries.

## Remote worker

```sh
./run.sh remote
```

A primary-only node serves a separate guest that downloads both binaries via HTTPS, enrolls and
waits for approval. An ephemeral private CA signs the web certificate, while
the cluster has its own CA. This case checks service startup, workload
availability, automatic invite removal and reconnect with the original identity
after downloading an upgrade from the saved HTTPS source. The test then evicts the offline node and checks removal of its local
keys and workload after restart. Local SSH forwarding carries the HTTPS and
cluster mTLS connections.

For a cached run set `OPD_LIMA_IMAGE` to the path of the matching Ubuntu 24.04
cloud image, `OPD_RUNTIME_DIR` to a directory holding the pinned containerd
tarball and runc binary, and `OPD_BUILD_WEB=false` to reuse the existing dist.
For example, the arm64 runtime files are
`containerd-2.3.7-linux-arm64.tar.gz` and `runc.arm64`. Cargo caches for Linux
builds use Docker volumes named `opd-rust-vm-*`. `CARGO_NET_OFFLINE=true`
requires a populated cache. For the systemd suite, `OPD_PREBUILT=true` reuses the entire
`.tmp/stage.tar.gz`, which must include releases 0.1.0 and 0.1.1.

## Extended multi-VM suite

```sh
./prepare_mock_artifacts.sh
go run ./test-orchestrator repo-mirror-up
./run.sh vm
```

The matrix covers Nix builds, networking and ingress, ACME, network
policies, service accounts, node profiles, access enforcement, space moves,
large assets and the archive on S3, PostgreSQL with pgBackRest and three
changes of the software of a worker: the worker release with the proxy,
the proxy alone and the worker release alone. After the browser flows the
orchestrator reads the machines: WireGuard, the kernel state of the
network policies, volume owners, the node profile, container resources,
the archive, the releases each worker runs with the veth of its proxy
and an upgrade by the node command. The service account fixture packages the Rust client
and the same Unix socket probe in a Nix image via the disposable local Git
snapshot.

The run uses the Rust primary bundle and the paired worker download
endpoint, a local Git and OCI mirror, Docker Chromium, test HTTPS and the
Lima user-v2 network. It requires space for four Ubuntu VMs with 6 GiB of RAM
each. By default the run recreates `opendeploy-rust-primary`,
`opendeploy-rust-secondary` and `opendeploy-rust-secondary-2`. The long-lived
mirror is `opendeploy-rust-repo-mirror`. Check any `OPD_VM_*` overrides before
running, especially when keeping an existing cluster. Only locally built
OpenDeploy releases are supported. Set `FLOWS=global-state-stream` to put the
value and asset scenarios earlier. The default is
`FLOWS=bootstrap-enroll-nixdocker`. `OPD_BACKUP_RESTORE=true` adds the
replacement of the primary from its bucket. After the flows confirm
replication, this option destroys the source primary VM and restores
onto a fresh machine. The test accepts the isolated backup head and
checks service health and networking.

The orchestrator installs the workers during the flows. The installer takes
a signed node invite and the genesis digest, and both exist once the first
administrator has made the invite. The orchestrator leaves the installer and
`/etc/opendeploy/node.env` on the worker VMs before the flows. It then waits
for the case `node-invite-created` and runs `install worker` with the link and
the digest the browser showed.

The primary takes ten credential attempts at once from an address block, then
one a second. All browsers of the suite share an address, so a case that signs
in or opens a link first waits in `e2e/helpers/credentialRate.js`.

The primary reads a repository from `https://github.com/` and an image from
Docker Hub or ghcr.io alone. The mirror answers for those names inside the
VMs: it serves the GitHub REST calls the primary makes and the registry
calls for the images of the cases, under the test CA.

### Triage

| Setting or command | Effect |
| --- | --- |
| `OPD_KEEP_GOING=true` | A failed case does not end the run. A case whose requirement failed is skipped, each failure leaves a masked screenshot in `test-results/failed-cases/`, and the run still fails at the end. |
| `OPD_TEST_TIMEOUT_MINUTES` | The time the flow may take. |
| `OPD_CASES=a,b* npx playwright test flows/resume.spec.js` | Run directly in `e2e/` with the cluster connection settings and `OPD_TEST_PHRASE` for an existing E2E Operator key. The Go runner does not forward this variable. A regular run keeps its generated phrase in memory only. Cases that need an earlier browser session cannot be resumed. |
| `go run ./test-orchestrator post-checks` | Reruns the machine checks that follow the flows. |

`run-playwright` does not refresh the Git snapshot on the mirror. A changed
fixture flake needs a full run.

### Cases that differ from the Go suite

A refused write states its class and no law, so a case matches the refusal
and not its sentence.

| Area | Rust case | Reason |
| --- | --- | --- |
| Ingress | The cases publish hostnames from the Details pane of a deployment. | An ingress is an entity of its own. It is no part of a deployment version. |
| Ingress | `https-cert-coverage-rejected` and `https-cert-mismatch-rejected` are dropped. | The editor has no coverage warning, and each ingress has one certificate source. |
| Ingress | `https-duplicate-route-rejected` publishes a held hostname from a second deployment. | A hostname has one ingress, and all its routes name one deployment. |
| Listen addresses | `ingress-listen-hostname-held` replaces the overlap case. `ingress-listen-cross-node-rejected` and the host-mode warning are dropped. | A listen selector names addresses of the placement node, and the editor states no node. |
| Network policy | `access-restricted-network-policy-destination` replaces the consent case. | The destination space owns the policy and controls who can view or change it. |
| Space moves | A deployment that pins a value is stopped before the value moves. | A value is not deleted while a version in use pins it, and a move deletes the value it clones. |
| Settings | The backup bucket secret is a system secret made from the settings row. | A setting names a system secret, which no deployment pins. |
| Access | A user without grants sees no space row. | The system space is gone. |

Run `./cleanup.sh` for the dedicated cluster and
`go run ./test-orchestrator repo-mirror-down` for the mirror. Keep the
ignored local reports, traces, credentials and test CA private.
