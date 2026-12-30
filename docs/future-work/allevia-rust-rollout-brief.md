# Allevia: brief for the move to the Rust implementation

Written 18 December 2026, after flippingcopilot moved to Rust the same
day. It runs v0.0.665. Nothing in this brief has been done on allevia. Every step that
copies or reads an allevia database needs a confirmation for that
occasion.

**The rollout needs the conversion to the control model first**, which
is planned and not built. The steps below move a cluster to Rust
v0.0.665, which is of the earlier form, and the tools of a build of
`main` stop on such a cluster with `the conversion of an earlier cluster
to the control model is not built yet`. See
[what the conversion has to do](../../rust/crates/history-rewrite/README.md).

The procedure itself is in [the migration of a Go primary](../engineering/go-primary-migration.md#the-switch)
and [the worker migration](../engineering/go-worker-migration.md#the-switch).
This brief orders the work and lists what is specific to allevia.

## Short answers

- **Release path.** Go v0.0.657, then Rust v0.0.665. No other release is
  a step. See [the two releases](#the-two-releases).
- **Transition release.** None beyond Go v0.0.657, which is the
  [preparation release](../engineering/go-migration-preparation.md) and
  is the same for every cluster.
- **Tailoring.** None is expected. The migration tool is generic, but it
  has only met the flippingcopilot store, and it needed one fix there. A
  rehearsal on a copy of the allevia store decides. A fix it calls for
  ships as the next Rust release, not as a special version.
- **System secrets first.** Worth doing, and optional. See
  [secrets of settings](#secrets-of-settings).

## The two releases

**Go v0.0.657** is the one published on 18 December 2026 at 01:39 UTC,
from commit `a477d0fe`. An earlier build held the same tag and lacks the
fix for the node profile. A node that took v0.0.657 before that time
installs it again. The published files identify the build:

| File | SHA-256 |
| --- | --- |
| `opendeploy-linux-amd64` | `5b0b56147f97f1056f0c04e2c57b90709d32e18cbc637d004369cd5a59cb9228` |
| `opendeploy-linux-arm64` | `d80d33dfba05dedfb3a5e2c23c657d9cb5c6151f3e62cbd28bf973729a4f51c8` |

**Rust v0.0.665** is commit `921bc44a`. Every node installs the bundle
`opendeploy-v0.0.665-linux-<architecture>.tar.gz`, which holds the
migration tool. A node installs the Rust release of the bundle it is
given, whatever came before, so no Rust release is visited on the way.
Ignore the earlier ones:

| Rust release | Why it is not used |
| --- | --- |
| v0.0.658 | Its installer does not switch a Go node |
| v0.0.659 | Refuses a worker whose certificate is named by its hostname |
| v0.0.660 to v0.0.664 | Cannot read the asset content of a Go primary, so a deployment with an asset mount does not start again |

A later Rust release replaces v0.0.665 here only when a rehearsal on
allevia calls for a fix.

## What flippingcopilot showed

| Finding | Consequence for allevia |
| --- | --- |
| A Go worker removed the SSH keys and the sudo file of its node profile when the Go primary stopped | Fixed in the Go v0.0.657 published on 18 December. Every worker must run it before the switch |
| A node enrolled before node invites has a certificate named by its hostname, which Rust v0.0.659 refused | Rust exchanges it at the first start since v0.0.660. Allevia's older nodes are likely of this kind |
| After the switch every asset download failed, and an instance with an asset mount did not start. The Rust primary looked for the content of a Go primary under another object key | Fixed in Rust v0.0.665. Content that the Go primary holds on its disk alone is still not carried, see [asset content](#asset-content) |
| The tool failed on the first block of the real store, and passed after a fix | Rehearse with the real store and the real machine key before the day |
| Workloads kept their process ids on every node. The proxy of each node restarted | Expect a short interruption of ingress on each node, and none of the workloads |
| The Rust primary has no JSON API | Whatever uses `/v1/...` requests stops, see the gaps below |

## Decide before starting

These are limits of the Rust implementation that allevia may depend on.
The [list of gaps](rust-primary-remaining-work.md) has the detail.

- **JSON API.** There is none. Whatever uses `/v1/...` requests against
  the primary stops at the switch. An agent gets a session from an agent
  link and speaks the protocol of the tunnel, as
  `/agent-instructions.txt` on the primary describes.
- **Sources.** Only `https://github.com/` remotes are accepted. Check the
  repository of every Nix build and image source.
- **The certificate of the web UI.** A certificate secret in the settings
  carries over. An ACME certificate is carried over as a file and is not
  renewed, so note its expiry.
- **Backup.** Allevia backs up to its own S3 over plain HTTP. The Rust
  backup has not been run against such an endpoint. Run it on a test VM
  first.
- **Listen addresses.** Rust binds a bare `:port` to IPv4 alone. Read the
  web and cluster addresses of the settings before the day.

## Sequence

### 1. Go v0.0.657 on every node

1. Upgrade the workers first, then the primary, to
   [the build of 18 December](#the-two-releases). Workers on the old code
   lose their profile files once more when the primary restarts, and get
   them back when it returns.
2. A cluster still on v0.0.654 or v0.0.655 moves from cluster protocol 21
   to 22 in this step.
3. Check the fix: restart the primary once more and confirm that
   `/etc/sudoers.d/zz-opendeploy` on a worker keeps its modification
   time. This check has not been run on any machine yet.

### 2. Prepare

In **Settings**, section **Storage migration**:

1. Prepare the root key. Keep that root key: it is the root key of the
   cluster after the switch.
2. Wait for every worker to state a signing key.
3. Clear each blocker: a passkey that is not ES256, the web UI on both
   HTTP and HTTPS, a listen address that names a host, an ingress that
   listens on any node.
4. Move the settings to system secrets, if wanted.
5. Read the storage of large assets. See [asset content](#asset-content).

### 3. Rehearse (needs confirmation)

On the primary, with the Go primary running:

```bash
sqlite3 /var/lib/opendeploy/primary.db ".backup /var/tmp/rehearsal/copy.db"
./opendeploy-primary-migration --data /var/lib/opendeploy \
  --db /var/tmp/rehearsal/copy.db --out /var/tmp/rehearsal/out
```

The tool reads the machine key where it is and changes nothing. Read its
counts, the hostnames more than one deployment claims, and what it says
about the secrets of settings. Count the asset content that is not in
the bucket, which must be none:

```bash
sqlite3 /var/tmp/rehearsal/copy.db \
  "SELECT count(*) FROM asset_store WHERE sha256 != '' AND remote_status != 1"
```

On each node, read the name of the node certificate, the variables of
`/etc/opendeploy/env` and the free disk space. Stage the v0.0.665 bundle
on every node.

### 4. Switch

Freeze deployments. Hold an SSH connection to every node before the
first step, and keep them until the last node is done.

1. The primary: stop Go, run the tool, write `node.env`, split the
   certificate if it is an ACME one, install.
2. Stop and check: sign in, the deployments shown, the certificate
   served. Download one asset in the web UI before anything that mounts
   an asset is restarted.
3. Each worker in turn: keep the metric manifests, write `node.env`,
   install with the cluster address and the release URL. Check that the
   unit is active with no restarts, that the containers kept their
   process ids and that the profile files are in place.

Until the first worker is switched, the return to Go loses nothing but
what was written on Rust.

### 5. Afterwards

- Rotate the root key when the web UI asks.
- Delete the Go stores, the Go units and `/etc/opendeploy/env` once the
  cluster is trusted on Rust. No return to Go is possible after that.

## Secrets of settings

A Rust primary opens the secret of a setting only when it is a system
secret. The tool therefore [treats a secret the settings name](../engineering/go-primary-migration.md#secrets-of-settings)
in one of two ways. A secret only the settings name becomes a system
secret. A secret a deployment names too stays in its space, and the tool
copies its value to a new system secret, so the value then lives in two
places and a rotation must change both.

The backup key of allevia is probably of the second kind, since the S3
deployment uses the same password. Pointing the settings at secrets of
the system space before the switch avoids the copy. The tool leaves a
secret of the system space as it is.

One rule when doing this: give each new system secret a name that no
secret the settings ever named has held. The tool looks at every version
of the settings, not only the last, and refuses a store where such a
name is taken twice. A name that starts with `internal.` is refused too.
The rehearsal shows either refusal.

## Asset content

The Rust primary reads the asset content of a Go primary from the bucket
alone. Content that the Go primary holds only on its disk, under
`/var/lib/opendeploy/large-assets`, is not carried over, and a deployment
that mounts it does not start again after the switch. A node keeps no
copy either: a new start of an instance downloads its assets again.

The Go primary uploads every content when the storage of large assets
in the settings is the bucket, or both the disk and the bucket. With the
disk alone nothing is in the bucket. Allevia is expected to pass. Two
checks confirm it:

- Before the switch, the count of the rehearsal is zero. If it is not,
  set the storage to the bucket and wait for the Go primary to upload.
- After the switch of the primary, one asset downloads.

On flippingcopilot the disk directory was empty and every content was in
the bucket.

## Not known yet

- The version each allevia node runs today.
- Which nodes hold a certificate named by a hostname.
- Whether the tool converts the allevia store without a change.
- Whether the Rust backup works against the plain HTTP endpoint.
- What on allevia depends on `/v1/...` requests.
- Whether every asset content of allevia is in the bucket. It is expected
  to be.
