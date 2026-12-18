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
these commands. The primary prints the initial root key on creation. Open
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
the primary on port 8080. Run the primary with the browser's actual origin
for passkeys, e.g. `--origin http://localhost:5173` for Vite's default URL.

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

## Pages for an agent

An agent that holds an agent link has no source tree. The primary serves
it everything it needs from [`public/`](public/), which the build copies
into `dist/`:

| File | Holds |
| --- | --- |
| [`agent-instructions.txt`](public/agent-instructions.txt) | The index: the rules, a quick start and the list of pages |
| [`agent/opendeploy.py`](public/agent/opendeploy.py) | A client in Python with the standard library alone: the encoding, the tunnel, the session steps, reading and following the state, and writes |
| `agent/session.txt`, `state.txt`, `write.txt`, `deployments.txt`, `nodes.txt`, `logs.txt`, `assets.txt` | One page for each flow: the Python for it, then its messages and types |
| [`agent/encoding.txt`](public/agent/encoding.txt) | The bytes, for an agent that writes its own client |
| `agent/schema.json` | Every type, operation, tree path and law name, which the module reads |
| `agent/types/<Entity>.txt` | One entity and every type it holds, with its law names |

The pages and the module are written by hand. `schema.json` and
`types/` are written by a helper from the data model:

```sh
(cd ../../e2edesign && cargo build)
python3 scripts/agent-schema.py
```

Run it after a change of a type, an operation or a law under
`../datamodel`, and commit what it writes. The module rejects a field
the schema does not name, so a stale schema fails at the first reply
that holds one. The helper covers the forms the data model uses today
and is no general tool.

A primary that is trusted does not record the signing key of an agent
request, so the approval asks for no passkey there. The pages tell an
agent to send none. Signed writes, uploads, secrets and metrics have no
page and no helper in the module.

The host browser test fetches the module from the primary and runs it:
a request with a signing key, the approval without a passkey, the state
decoded and encoded back to the same bytes, a write and a refusal named
by its law.

## Responsibilities

* [Signing](core/src/signing.rs) handles root-signed administrator
  admission, passkey endorsement, per-tab Ed25519 keys, agent decisions
  and explicit revocation. See [signed core replay](../docs/engineering/signed-core.md)
  for setup, coverage and limits. On a primary that is trusted a write
  is not signed and asks for no passkey. The one exception is the
  approval of an agent request that states a signing key. A passkey
  prompt names one passkey: the one this browser last signed in with,
  kept in local storage under `opendeploy.passkey`, or else the first
  passkey of the user.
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
* `src/access/` supplies the rule and template editors, permission previews
  and breakdowns on Users & access. `records.js` maps those forms to the
  Rust model's presentation shapes. `live.js` reads the committed viewer
  and submits versioned edits over the tunnel. Invitations and approvals
  use the same grant editor. The Rust primary evaluates permissions.
* A signed administrator can [copy a user invitation](core/src/signing/links.rs)
  again. Each copy expires with the signing authority or the parent.
  The fragment holds the private key. Recovery requires separate approval.
  Legacy links are shown once. An agent link holds its key in the state,
  and the list of agent links copies it again. A worker installation command uses `/download/opendeploy-node-<uname -m>`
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
Some writes still report a general validation failure because the primary
currently returns the rejection class without individual law paths.
