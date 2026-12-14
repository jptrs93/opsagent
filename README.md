# Setup notes

For the Rust implementation, see the [self-hosted build, installation and recovery guide](rust/crates/primary/README.md),
[worker](rust/crates/worker/README.md) and [end-to-end tests](testing-vms-rust/README.md).
It uses a separate browser build and a new data directory.

# Install the Go version

Installs from GitHub releases on Ubuntu (amd64 or arm64). The `opendeploy` binary
is its own installer; the shell wrappers only detect the host architecture,
download and checksum the release binary, then invoke `opendeploy install` /
`opendeploy uninstall`. With no `--version`, the binary installs itself using
its embedded version; an explicit `--version` requests a release download.
`install` is for fresh hosts only and refuses to run where `opendeploy.service`
already exists.

```bash
# Install a primary.
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s --

# Install a secondary. The invite is the link of a node invite, made under Nodes › Enrollments.
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_secondary.sh | bash -s -- \
  --cluster-addr primary.example.com:9443 \
  --invite 'https://primary.example.com/node-invite/n_<id>.<secret>?ca=sha256:<hex>'
```

A secondary asks to join with the invite and waits. It joins when a user
accepts its request under Nodes › Enrollments. One invite serves many
machines.

## Upgrade

Agent versions are normally rolled out from the Deployments page through each
node's `opendeploy` system deployment. `opendeploy upgrade` is the in-place
path for a node you are logged in to: it reads the role from the installed
unit, re-stages the agent binary (the running executable with no `--version`,
otherwise the requested release), rewrites `/etc/opendeploy/env` and the unit
from the current templates, refreshes the bundled containerd and runc, and
restarts `opendeploy.service` only when the binary, env file, or unit actually
changed. The runtime is restarted separately, and only when its version moved.
No connection flags are needed, and a secondary does not re-enroll.

```bash
# Refresh the runtime, unit, and env file for the installed release; no agent restart when nothing changed.
sudo /var/lib/opendeploy/bin/opendeploy upgrade

# Move to a specific release, or the latest one.
sudo /var/lib/opendeploy/bin/opendeploy upgrade --version v0.0.600
sudo /var/lib/opendeploy/bin/opendeploy upgrade --version latest

# Print every action first.
sudo /var/lib/opendeploy/bin/opendeploy upgrade --dry-run
```

`opendeploy upgrade` must run as root. The primary keeps each node's expected agent
release in that node's `opendeploy` deployment, and an agent that restarts on
a different build prepares the expected release and restarts into it, so pick
the version there first when changing releases by hand.

The container runtime follows the agent release on its own. Each release pins
containerd and runc, and every agent start compares the installed versions
with that pin. When the pin moved, the agent downloads and verifies the new
binaries, restarts `opendeploy-containerd.service`, confirms the daemon
reports the new version, and rolls back if it does not. Running containers
keep their shim across the restart. It never downgrades and never blocks
boot; a failed refresh is logged and the node keeps its installed runtime.
So a runtime bump reaches every node through the normal agent upgrade from
the Deployments page. The Nodes page shows the versions each node reports.

Options are passed through to the underlying installer. To pin a specific version:

```bash
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- --version v0.0.1
```

Example primary install bound to a public IPv6 address with ACME TLS:

```bash
VERSION=v0.0.139
IPV6=2001:db8:203:a17e::12
DOMAIN=opendeploy.example.com

curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- \
  --version "$VERSION" \
  --web-listen "[$IPV6]:443" \
  --cluster-listen "[$IPV6]:9443" \
  --web-hosts "$DOMAIN"
```

Use the IPv6 address without the `/128` prefix length in listen addresses, and point the domain's `AAAA` record at that address.

## Local or evaluation install

Single-machine installs for trying OpenDeploy out. The installer prints the **root key** once.
It signs nobody in: on the sign-in page click *Use the root key*, enter it, and create the first
administrator with a username and password. The dashboard then asks that administrator to rotate the
root key. Every user signs in with their own password; passkeys
are optional and registered from *Users & access › You* (they need `http://localhost` or HTTPS with a
trusted certificate), and `--require-passkey true` turns password sign-in off. The user documentation's
Getting started guide walks through each certificate option.

**1. Plain HTTP on loopback.** Open `http://localhost:8080` (tunnel with
`ssh -L 8080:localhost:8080 <vm>` if remote).

```bash
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- \
  --http-only true \
  --web-listen 127.0.0.1:8080 \
  --web-hosts localhost
```

Use `--web-listen :8080` (the default) instead to reach it as `http://<machine-address>:8080` over a
trusted LAN; credentials then cross the network in clear text.

**2. HTTPS with a local CA.** The installer generates a local CA and a certificate for the listed
hosts. Open `https://localhost:8443`, continue through the browser warning, and create the first user
with the root key. Password sign-in works through the warning; passkeys need the CA trusted
first, using the steps the installer prints (also behind *Trust the CA* on the sign-in page).

```bash
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- \
  --web-tls-self-signed true \
  --web-listen 127.0.0.1:8443 \
  --web-hosts localhost
```

**3. HTTPS with a local CA on a host name.** Same certificate setup on the default port. The host
name must resolve to the machine, for example via `/etc/hosts`. The cluster listener
is only used by worker nodes, but binding it explicitly keeps the layout predictable.

```bash
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- \
  --web-tls-self-signed true \
  --web-listen :443 \
  --web-hosts opendeploy.test.local \
  --cluster-listen :9443
```

CA certificate: `/var/lib/opendeploy/web-ca.crt` on the server, or `https://opendeploy.test.local/v1/tls/ca.crt`.

| Browser machine | Trust command |
|---|---|
| macOS | `sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain opendeploy-ca.crt` |
| Linux system store | `sudo cp opendeploy-ca.crt /usr/local/share/ca-certificates/ && sudo update-ca-certificates` |
| Linux Chrome/Chromium | additionally `certutil -d sql:$HOME/.pki/nssdb -A -t "C,," -n "OpenDeploy Local CA" -i opendeploy-ca.crt` |
| Windows | `certutil -addstore -f ROOT opendeploy-ca.crt` |
| Firefox | `security.enterprise_roots.enabled` = true in `about:config`, or import under Settings › Certificates |

Passkey-only sign-in and the Web UI hostnames can be changed later under **Settings**.

Preview every action without touching the host with:

```bash
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_primary.sh | bash -s -- --dry-run
```

The installer:

- creates the root-owned runtime roots, including `/var/lib/opendeploy/`, `/var/lib/opendeploy-assets/`, releases, volumes, and log directories; agent startup creates the fixed children below the data directory before primary or secondary services run
- downloads and checksum-verifies the release binary into `/var/lib/opendeploy-releases/jptrs93/opsagent/<version>/opendeploy-linux-<arch>` and symlinks `/var/lib/opendeploy/bin/opendeploy` to it
- provisions a bundled, pinned containerd + runc runtime and the `opendeploy-containerd.service` unit
- creates `primary.db`, the secrets machine key, the cluster ULA prefix, and primary cluster mTLS material before the first service start
- generates the root key, stores the secrets master key wrapped under it in `primary.db` and prints the root key once; bootstrap values are not written to `/etc/opendeploy/env`
- installs the `opendeploy.service` systemd unit, which runs the agent as root
- starts `opendeploy.service` and prints the Web UI address plus the current service log directory and file

To remove:

```bash
# Keeps data.
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/uninstall.sh | bash -s --

# Wipes everything.
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/uninstall.sh | bash -s -- --purge
```

Uninstall always stops the services, kills and deletes every container (and its shim) in the bundled containerd, removes the virtual network state (container netns entries, veths, the WireGuard link, routes, and nftables tables), unmounts and removes runtime state under `/run`, and removes the units and binary. Without `--purge` all data directories (`/var/lib/opendeploy` and every `/var/lib/opendeploy-*` sibling: assets, releases, volumes, build logs, run logs, log archive, metrics, containerd images) and `/etc/opendeploy` stay in place so a reinstall resumes. `--purge` deletes them after listing them for confirmation (`--yes` skips the prompt). Add `--dry-run` to print every action first.

## First-run configuration

Fresh primary configuration is persisted by the installer. Later changes use the Settings UI/API; `/etc/opendeploy/env` is reserved for process-level settings such as passkey origins and worker connection addresses.

1. **Root key** — fresh primary installs print a high-entropy root key. It signs nobody in. Use it under *Use the root key* on the sign-in page to create the first administrator with a username and password; the dashboard then asks that administrator to rotate it, and the new key is shown once. Keep it: it creates or recovers a cluster admin when nobody can sign in, unlocks the secrets when the primary machine is lost, and restores a backup. Further users join through an invite a cluster admin creates under *Users & access* and are locked until a cluster admin approves them. With the primary stopped, `opendeploy primary new-root-key` on the primary machine replaces a lost root key.
2. **Primary vs. worker node** — install primaries with `opendeploy install primary`; create a node invite under *Nodes › Enrollments* and install workers with the command it shows, or with `opendeploy install secondary --cluster-addr host:9443 --invite '<link>'`. A worker waits under *Pending requests* until a user accepts it.
3. **Cluster mTLS** — the primary cluster listener (`:9443`) starts by default. Set `--cluster-listen` during primary install to bind it to a specific address. There is no enrollment listener: a worker asks to join on the Web UI listener, with the link of a node invite. Primary CA/server key material is generated by the installer and stored encrypted in the primary secrets store. Workers use `OPENDEPLOY_PRIMARY_CLUSTER_ADDR` for mTLS traffic and `OPENDEPLOY_NODE_INVITE` for the link of the invite, which holds the fingerprint of the cluster CA. To enrol, the worker generates its private key locally, sends a certificate request, checks the certificate it is given against that fingerprint, and caches the received `ca.crt` / `node.crt` plus its local `node.key` under `/var/lib/opendeploy/tls/`.
4. **Web UI listeners / TLS** — HTTPS is enabled by default on `:443`. Without a certificate flag the Web UI certificate comes from Let's Encrypt for `--web-hosts`. `--web-tls-cert-pem-file` serves your own bundle; `--web-tls-self-signed true` generates a local CA and a certificate under it, exports the CA to `/var/lib/opendeploy/web-ca.crt`, and prints trust instructions. The two are mutually exclusive, and neither combines with `--http-only`. Use Settings afterward.
5. **Login methods** — every user signs in with their own password; passkeys are an optional addition registered from *Users & access › You*. `--require-passkey true` (or *Settings → Authentication*) turns password sign-in off once everyone has a passkey.

For diagnostics, inspect the printed OpenDeploy service log file first. It is under:

```bash
/var/lib/opendeploy-run-logs/0/YYYYMMDD_HHMM.wal
```

Use `sudo journalctl -u opendeploy -f` as a fallback when the service does not start far enough to create runtime logs.

# Networking

- Every virtual-mode run has two IPv6 addresses derived from the cluster ULA prefix, space ID, deployment ID, and instance ordinal: the stable inbound address `I` and a run-scoped outbound address `O`. `I` remains unchanged across restarts, upgrades, and moves between nodes.
- The layout is `<ULA:48><space:16><deployment:24><ordinal:12><placementSlot:20><runSlot:8>`. `I` sets both slots to zero; `O` sets them from the instance and the run number, so `I` and `O` share the instance `/100`.
- Both addresses are configured before the process starts: `I` as deprecated (`preferred_lft=0`) and `O` as preferred, so outbound traffic uses `O`. DNS, ingress backends, `Address` env refs, and host ports use `I`.
- During a rollover the old container keeps the host route for `I`. The candidate has its own `O`, routed, and `I` configured but not routed to it.
- Promotion replaces the host route for `I` so it points to the candidate, switches host-port forwarding, and then stops the old container. The promoted container keeps both addresses; inbound traffic uses `I` and outbound traffic keeps preferring `O`.
- Virtual-mode IPv4 addresses are machine-local and used only for egress and IPv4 host-port forwarding. They are not stable workload identities.
- Host-network deployments do not use `I`, `O`, a network namespace, or route-flip promotion. Their rollover candidates share the host network and must cooperate around conflicting ports.

See [`docs/engineering/networking.md`](docs/engineering/networking.md) for the address layout, runtime wiring, DNS, ingress, and rollover details.

# Development

Local dev needs Go, Node and pnpm. `backend/go.mod` sets the minimum Go version, and a newer or older Go toolchain downloads that version itself. `frontend/.nvmrc` names the Node version and `packageManager` in `frontend/package.json` the pnpm version; the release workflow reads both files. See `CLAUDE.md` for the full set of dev commands.

## Quint setup (macOS)

Quint is a typed TLA+-family spec language, of interest alongside the FizzBee specs in `fizzbee/`. To set it up on a Mac:

- Install the CLI (needs Node): `npm install -g @informalsystems/quint`
- Verify with `quint --version`; try the REPL with `quint`
- Install a JVM for the model checker backend: `brew install openjdk@21` — `quint verify` downloads and manages Apalache itself but requires Java 17+ (point `JAVA_HOME` at it if it is not the default JDK)
- Editor support: in VS Code install the `informal.quint-vscode` extension; in Cursor the extension is not on Open VSX, so download the `.vsix` from the VS Code Marketplace page and use `Extensions: Install from VSIX...`; for JetBrains IDEs install the community `Quint` plugin from the Marketplace (runs `quint typecheck` for diagnostics, so the CLI must be installed)
- Quick check: `quint run <spec>.qnt` simulates, `quint test` runs spec unit tests, `quint verify` model checks via Apalache
