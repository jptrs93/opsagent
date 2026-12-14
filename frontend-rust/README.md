# Browser for the self-hosted Rust primary

This is the independent fork of `frontend/`. The Rust primary serves the
production site and its API on the same origin. Build the distribution in
this directory with Node 24, pnpm, rustup and Cargo on the path.

```sh
pnpm install --frozen-lockfile
pnpm build
pnpm test
```

The build uses the toolchain pinned under `../rust`, installs the
`wasm32-unknown-unknown` target and the matching `wasm-bindgen-cli` if
necessary, compiles `core/` and writes the generated bindings to `src/wasm`.
Vite bundles those with the UI into `dist/`. Both directories are generated.
Rebuild the core with `pnpm build:core` after changing Rust sources during
development.

From the repository root, a fresh local installation can be started with
these commands. The primary prints the initial root key on creation. Open
`http://localhost:8080/root-key` to create the first administrator.

```sh
(cd rust && cargo build --bin opendeploy-primary)
rust/target/debug/opendeploy-primary --data "$(mktemp -d)" \
  --http 127.0.0.1:8080 --origin http://localhost:8080 \
  --cluster 127.0.0.1:9443 --web frontend-rust/dist
```

Use `pnpm dev` for the Vite server. It proxies `/tunnel` and `/transfer` to
the primary on port 8080. Run the primary with the browser's actual origin
for passkeys, e.g. `--origin http://localhost:5173` for Vite's default URL.

## Responsibilities

* `core/src/lib.rs` holds the Rust client, session and live viewer. The
  browser opens a WebSocket at `/tunnel`. The shared client in
  `../rust/crates/client` owns exchange IDs, ordered replies, streaming and
  encoding. The browser stores the opaque resume credential in local storage
  under `opendeploy.session`. On a new connection the Rust client resumes
  the session and reads the account again.
* `core/src/view.rs` publishes replacements for affected UI collections.
  A deleted subtree can invalidate multiple collections. The shared Rust
  viewer applies removals, maintains version indexes and retains write
  receipts for edits made before the subscription catches up. Only the
  subscription advances the committed view. A reconnect starts a new one.
* `core/build.rs` derives adapters for the presentation shapes from Rust
  model declarations. The data-model DSL remains the specification.
  `src/browser/` is the JS entry point for the WASM client. It translates
  controls into typed operation inputs and results into chart and editor
  data. The only passkey code in JS is the browser credential interaction.
* `src/state/` keeps VanJS presentation state, including the selected tab,
  account details, form inputs and display rows. Its grouped collections
  are disposable. `frames.js` builds synthetic fixtures for Node tests only.
* `core/src/transfer.rs` uses the tunnel for authorization and completion
  and sends a browser Blob directly by HTTP PUT to `/transfer`. The page
  hashes the file incrementally and checks the identifier's size and digest
  before creating an asset. Downloads use the same single-use ticket scheme.
  The renderer caps previews at 10 MiB. The progress indicator currently
  reports the beginning and end of a transfer.
* Invitations appear once at creation. The server redacts link keys from
  the subscription. A worker installation command uses `/install-worker.sh`
  on the primary's origin, the cluster address and a detected Linux underlay
  address. Check the address on multi-interface hosts. A private web CA
  needs both curl's `--cacert` and the installer's `--web-ca`.
* A worker upgrade requests the Rust worker and Go reconciler together,
  using two architecture-specific SHA-256 checksums for one version. The
  browser waits for each worker to report the selected release before
  continuing to the next one. The primary is upgraded separately.

## Verification and limits

The [Rust test fork](../testing-vms-rust/README.md) includes a disposable
Chromium cluster test. Run `./testing-vms-rust/run.sh browser` from the
repository root. It exercises startup, credentials and recovery, a live
permission grant and revocation, assets and the vault, worker admission,
paired release selection, a stopped container deployment and navigation
to logs and metrics. The host browser test verifies the desired release
on an offline worker. The Linux guest test covers execution of the
installer and restart.

The browser test does not exercise live third-party Git or image discovery,
large multi-gigabyte transfers, all settings variants, or a live workload's
logs and metrics. Local tests cover query conversion and rendering of
representative samples. Workload certificate issuance is unavailable.
Some writes still report a general validation failure because the primary
currently returns the rejection class without individual law paths.
