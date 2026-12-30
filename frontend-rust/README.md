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

`pnpm build` prepares the files for the [primary that serves them](../rust/crates/edge/README.md):

- It leaves the function names out of the WASM file, which are two fifths
  of it. A stack trace of that build gives function numbers. `pnpm dev`
  and `pnpm build:core` keep the names.
- The page names the WASM file, so the browser fetches it beside the
  script and not after it.
- It writes a Brotli and a gzip form beside each file of `dist/`.
- The stylesheet loads beside the script and does not hold the page back.

The page itself, `index.html`, holds a loading line with its own few
styles and the script that sets the theme, so the browser shows it as
soon as the page arrives. The app takes the line away once the session
is read and the stylesheet is in, and shows the first page then.

Deployment forms and HCL use inline references. The [browser adapter](src/browser/dependencies.js)
assigns typed dependency indexes in canonical order before signing a write.
It expands the same indexes into independent editable references on read.

From the repository root, a fresh local installation can be started with
these commands. The primary prints the root phrase on creation. Open
`http://localhost:8080/root-key` to create the first administrator.

```sh
(cd rust && cargo build --bin opendeploy-node)
data=$(mktemp -d)
rust/target/debug/opendeploy-node init --data "$data" \
  --http 127.0.0.1:8080 --origin http://localhost:8080 \
  --cluster 127.0.0.1:9443 --web frontend-rust/dist
rust/target/debug/opendeploy-node run --data "$data" --observe-only
```

Use `pnpm dev` for the Vite server. It proxies `/tunnel` and `/transfer` to
the primary on port 8080. Initialise a development cluster with
`--origin http://localhost:5173` for Vite's default URL. Later starts
use the committed public origin. Changing it revokes every live passkey.

## Publishing a hostname

Create the virtual-network deployment first. On **Network → Ingress**,
**Publish hostname** opens the editor of a new ingress in a tab of its
own. The editor shows one ingress as code or as a form, like the editor
of a deployment, and switches between the two while the code states an
ingress. The code names the deployment, the node of a listener and the
certificate secret by name:

```hcl
ingress {
  hostname = "api.example.org"

  config {
    https_config {
      cert_source = acme()

      routes {
        path_prefix = "/"

        target {
          deployment_id  = deployment("prod", "api")
          container_port = 8080
        }
      }
    }
  }
}
```

Each save writes the [Ingress record](../datamodel/entities/core/ingress.dm)
independently of the deployment, and the editor names the first law a
document breaks before the write. Retargeting requires deployment view
and ingress management access on both targets. The **Details** tab of a
deployment lists the hostnames published for it and does not edit them.
The deployment code editor keeps direct port forwards under
`network.ingress.port_forward`.

The language of an ingress is `src/dsl/ingress.js`, and
`src/lib/ingressForm.js` converts between its instance and the fields of
the form.

## Responsibilities

* The [grant editor](src/access/live.js) selects a cluster or one
  space and lists the corresponding permission families. Appoint a
  space administrator explicitly, including for the default space.
  The signing client binds the preceding heads of changed sets. If a
  concurrent change invalidates an approval, review the current state
  before approving again.
* [Domain allocations](src/pages/domainPolicies.js) reserve hostnames
  for publication in a space. [Sources](src/pages/sources.js) define
  allowed inputs. See [signing an input](../rust/crates/sources/README.md)
  for generating the digest to sign.

* [Administrator admission and recovery](core/src/signing/admin.rs)
  use the root phrase locally in both trust modes. The browser verifies
  the control sequence from the cluster ID, signs the administrator
  lookup challenge and then signs a separate write for the selected
  account. A root with a threshold above one gets the write as a file
  for the other signers. Sign in separately after admission or recovery.
* [Control](src/pages/control.js) verifies the reported control state
  against signed history from the session's cluster ID. The leader
  reports pending work and recovery coverage. A signer with a root phrase
  opens a decision file or a root write file, shows what a signature on
  it permits and who has signed it, adds the signature of the phrase and
  submits it. The [client](../rust/crates/client/src/root/report.rs)
  states the changes, one line each, as the `root` commands print them. The same core
  functions rotate a wrapping recipient and rewrap
  recovery copies. The core verifies, signs and submits.
  [src/lib/controlState.js](src/lib/controlState.js) makes the rows.
* [Permanent keys](core/src/signing/credentials.rs) let a user sign in
  with a passkey or a 12-word signing phrase. The browser asks the user
  to back up and repeat a new phrase before registering the key. The
  [shared Rust library](../rust/crates/admin-key/src/phrase.rs) derives
  the cluster-specific Ed25519 key locally. Only the public key enters
  cluster state. Sign-in authenticates a fresh challenge. The browser
  keeps no stored copy of the words or private key. A cluster without a
  public origin still supports signing phrases.
* [Signing](core/src/signing.rs) uses a temporary Ed25519 key per tab for
  ordinary human core writes in both trust modes. The first such write
  asks for a permanent key to authorise the temporary one. Privileged
  changes prompt for a permanent signature directly, including adding
  or revoking a permanent key. A user must retain at least one key.
  A passkey write assertion is [compressed](../rust/crates/datamodel/src/authority/passkey.rs)
  only when its bytes match the versioned template. Login challenges
  and assertions stay out of history. In `TrustedLeader` the leader
  still seals system secret values, which lack client custody parts.
  See [signed core replay](../docs/engineering/signed-core.md).
* [Secret releases](../rust/crates/client/src/secrets.rs) require a
  requester signature in both trust modes. A reveal, space certificate
  check or cross-space move can prompt for a permanent key to authorise
  a temporary key in this tab. With a live key the tab signs a fresh
  release request locally. Releases do not produce log writes. The
  browser verifies control history for the session's cluster and signs
  its head into the request. Before decrypting, it checks each contribution
  against contributor permissions and keys at that head. For threshold
  custody it checks scope entitlement. The session has no pair inventory.
* [Agent approval](core/src/signing/agents.rs) creates a signing key
  for a pending request. The [key list](core/src/signing/keys.rs)
  shows temporary user and agent signing keys independently of read
  sessions. Each expires at its active version's acceptance time plus its
  lifetime. Signing out attempts to revoke the local key before ending the
  read session. Neither signing out nor listing keys creates a key.
  Revoking a read session submits its complete next version, including
  the bearer hash, from the current viewer or a fresh scoped snapshot.
* `core/src/lib.rs` holds the Rust client, session and live viewer. The
  browser opens a WebSocket at `/tunnel`. The shared client in
  `../rust/crates/client` owns exchange IDs, ordered replies, streaming and
  encoding. The browser stores the opaque resume credential in local storage
  under `opendeploy.session`. On a new connection the Rust client resumes
  the session and reads the account again. The primary closes a tunnel
  with no session after a minute [without a message](../docs/engineering/primary-networking.md#admission-limits).
  The browser shows nothing then and opens a new tunnel at its next
  request. The first administrator and a signed link ask nothing of the
  primary while their passkey prompt is open, so `src/browser/index.js`
  sends a request every 30 seconds until the prompt returns.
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
  The renderer caps previews at 10 MiB. The progress indicator reports
  the beginning and end of a transfer.
* `src/access/` supplies the rule and template editors, permission previews
  and breakdowns on Users & access. `scoped.js` resolves template bindings
  within each grant's scope. `live.js` reads the committed viewer
  and submits versioned edits over the tunnel. Invitations and approvals
  use the same grant editor. The Rust primary evaluates permissions.
* Each [link copy](core/src/signing/links.rs) has its own key. The
  browser signs and submits `RegisterLinkKey` before displaying a user
  invite, recovery link, node invite or agent link. The URL fragment
  carries the cluster digest, registered key ID and private seed. Only
  the public key enters cluster state. Each copy shares its parent’s
  expiry and use limit. Revoking the parent disables all copies. Copies
  survive temporary signing key expiry or revocation, subject to the
  issuer’s active account, permanent key and current permissions.
* The invite and recovery routes select the operation for the browser’s
  proof of possession. Before enrolment the browser checks the returned
  key, purpose and cluster against the URL. It also checks a recovery
  profile against the registered key and reuses the existing user handle.
  Recovery via a link requires separate approval. A rename submits the
  whole profile through `EntityWrites`. Both rename and approval preserve
  the user handle.
* In **Sessions**, choose **Copy** beside any open agent link to make
  a fresh prompt or URL. The agent proves possession of that copy’s key
  and waits for the owner to approve its separate signing key. The URL
  points to `/agent-instructions.txt`, the index of the
  [agent pages](../rust/crates/agent-pages/README.md).
* A worker installation command uses `/download/opendeploy-node-<uname -m>`
  on the primary's origin, the cluster address and a detected Linux underlay
  address. Check the address on multi-interface hosts. A private web CA
  needs both curl's `--cacert` and the installer's `--web-ca`.
* A worker upgrade requests the Rust node and Go reconciler together,
  using two architecture-specific SHA-256 checksums for one version. The
  browser waits for each worker to report the selected release before
  continuing to the next one. The primary is upgraded separately.

## Verification and limits

The [Rust test fork](../testing-vms-rust/README.md) includes a disposable
Chromium cluster test. Run `./testing-vms-rust/run.sh browser` from the
repository root. It exercises startup, credentials and recovery, a live
permission grant and revocation, an invitation with a grant, a custom
template bound to a service account, assets and the vault, worker admission,
paired release selection, an ingress published, changed and withdrawn on the Network page for a stopped
container deployment, and navigation
to logs and metrics. The host browser test verifies the desired release
on an offline worker. The Linux guest in `./testing-vms-rust/run.sh all`
installs the pair, upgrades it and checks live container logs and memory
usage in Chromium after the upgrade. The Rust client queries each visible
deployment and proxy separately so the engine can apply its own access
checks to each result.

The browser tests do not exercise live third-party Git or image discovery,
multi-gigabyte transfers or all settings variants.
Local tests cover query conversion and rendering of
representative samples.
Some writes report a general validation failure because the primary
returns the rejection class without individual law paths.
