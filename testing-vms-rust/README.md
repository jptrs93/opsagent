# Rust self-hosted end-to-end tests

Run from `testing-vms-rust/`. This fork has its own Rust client tests, Playwright
sources, VM orchestrator, fixture mirror, reports, test CA and VM names. The
original Go tests remain under `testing-vms/`.

## Native and browser checks

```sh
(cd e2e && npm ci && npx playwright install chromium)
./run.sh
```

Install the Rust toolchain specified by `rust/rust-toolchain.toml`, OpenSSL, the
WASM target and matching wasm-bindgen CLI, Node, pnpm and npm. The default run
builds the primary, worker and offline restore executable, runs the native cases,
builds `frontend-rust/dist` including its Rust WASM client, then runs Chromium.
Choose `./run.sh native` or `./run.sh browser` to run one part. With
`OPD_PREBUILT=true` the native binaries and the browser distribution must
already match the checkout. Set `OPD_BIN_DIR` to select another binary directory.

Each test starts fresh processes and uses temporary local storage and loopback
ports. The native client verifies login and live state, enrollment approval,
mTLS and reconnection, rejection of reused upload tickets, secret and asset
recovery after a hard stop, and a separate restore of a physical backup with
only the root proof. The browser exercises real WebAuthn using a virtual
authenticator, the WASM client, invite approval, recovery, live permissions,
agent links, service-account edits, secrets, a 17 MiB browser upload,
deployment history and an upgrade request for an offline member.
The worker in observation mode follows the cluster stream without launching a Linux child.
The host release list contains fixture files for UI discovery only.

## Linux services and running workloads

```sh
./run.sh systemd
```

This also requires Go, Docker, Python 3, OpenSSH, Lima and space for one
temporary Ubuntu guest. `build-linux.sh` stages arm64 or amd64 Linux binaries,
the matching Go reconciler, Web UI, systemd installers, two worker releases and
their checksums. A randomly named 2 GiB guest with no shared directories is
created for the run. The script removes this guest on exit. Only a local SSH
forward reaches the guest's HTTP listener. The worker connects over mTLS.

The private loopback registry serves a static build of `testexamples/loadgen`
as a real OCI image. Tests create a deployment, wait for reported status,
read its logs and metrics, stop it, then launch a new instance using a secret,
plain value and mounted asset. Guest assertions verify its HTTP response,
environment and actual asset contents. A probe inside the container requests
a session from its mounted socket. The native client uses that session to read
state and attempt a write before and after a targeted grant. The session must
be refused after the instance ends. An invalid checksum must leave the
worker untouched. The desired software update must replace both binaries,
restart the service and reconnect without restarting containerd or loadgen.
The same container requests another session after the upgrade.

## Remote worker

```sh
./run.sh remote
```

A separate throwaway guest downloads the pair from a primary running on the
host, enrolls and waits for approval. This case checks service startup,
workload availability and reconnect with the original identity after removing
the invite. Local SSH forwarding carries the HTTP and mTLS connections. The
installer receives the primary's real install script and releases.


For a cached run set `OPD_LIMA_IMAGE` to the path of the matching Ubuntu 24.04
cloud image, `OPD_RUNTIME_DIR` to a directory holding the pinned containerd
tarball and runc binary, and `OPD_BUILD_WEB=false` to reuse the existing dist.
For example, the arm64 runtime files are
`containerd-2.3.7-linux-arm64.tar.gz` and `runc.arm64`. Cargo caches for Linux
builds use Docker volumes named `opd-rust-vm-*`. `CARGO_NET_OFFLINE=true`
requires a populated cache. For the systemd suite, `OPD_PREBUILT=true` reuses the entire
`.tmp/stage.tar.gz`, which must include releases 0.1.0 and 0.1.1.

## Extended multi-VM suite

The larger fork retains the scenarios for Nix builds, networking and ingress,
service accounts, node profiles, access enforcement, PostgreSQL, archives and
other integration points. It is still being ported. The older service-account
fixture calls the Go HTTP API. Several cases depend on Go-specific validation
messages, secondary software upgrade flows or infrastructure assumptions.
The complete matrix has not been verified against Rust. Workload certificate
issuance is excluded.

```sh
./prepare_mock_artifacts.sh
go run ./test-orchestrator repo-mirror-up
./run.sh vm
```

The extended run uses the Rust primary bundle and the paired worker download
endpoint, a local Git and OCI mirror, Docker Chromium, test HTTPS and the
Lima user-v2 network. It requires space for four Ubuntu VMs with 6 GiB of RAM
each. By default the run recreates `opendeploy-rust-primary`,
`opendeploy-rust-secondary` and `opendeploy-rust-secondary-2`. The long-lived
mirror is `opendeploy-rust-repo-mirror`. Check any `OPD_VM_*` overrides before
running, especially when keeping an existing cluster. Only locally built
OpenDeploy releases are supported. Set `FLOWS=global-state-stream` to put the
value and asset scenarios earlier. The default is
`FLOWS=bootstrap-enroll-nixdocker`. `OPD_BACKUP_RESTORE=true` exercises the
replacement primary path with S3 when the storage scenarios are available.

Run `./cleanup.sh` for the dedicated cluster and
`go run ./test-orchestrator repo-mirror-down` for the mirror. Keep the
ignored local reports, traces, credentials and test CA private.
