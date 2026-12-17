# Upgrade log

Notes for operators upgrading a cluster, newest release first. Each entry
covers what changes on disk and on the wire, what to check before upgrading,
and what to expect during and after the rollout.

## v0.0.657 (released 2026-12-17)

This release prepares a cluster for the storage migration of a later
release. The storage formats and the cluster protocol are unchanged. It
starts on a cluster that runs v0.0.656.

### What changes

- **A worker makes a signing key.** At its first start a worker writes
  `/var/lib/opendeploy/member/signing.key` and states the public key when
  it connects. The node keeps this key after the migration. Back the file
  up with the machine key of the node.
- **The primary records the founding material.** The open of the primary
  database adds two empty tables, `migration_founding` and
  `migration_node_keys`. A root key rotation fills the first, in the
  browser and with `opendeploy primary new-root-key`.
- **Settings shows the readiness.** The section **Storage migration**
  lists the root key, each worker and what blocks. A cluster admin
  prepares the current root key there by typing it.
- **`opendeploy primary founding-material`** prints the public founding
  material while the primary is stopped.

### Rollout

Upgrade the nodes in any order. A worker on this release connects to a
v0.0.656 primary, and its key is recorded once the primary runs this
release. No container restarts.

After the rollout, follow [preparing a Go cluster](docs/engineering/go-migration-preparation.md)
until the section reads **Ready for the storage migration**. A rotation
ends the old root key, so store the new one before closing the dialog.

### Rollback

Start v0.0.656 again. It ignores the two tables and the key files.

## v0.0.656 (released 2026-12-15)

The agent now retries container lookups after transient failures during
reattachment. It treats a paused task as live. An agent upgrade can leave
the existing NetProxy release running.

This release changes the primary database from format 7 to 8 and the
cluster protocol from 21 to 22. Secondary databases keep their format.

**Before upgrading**, record the grants, templates and invite offers you
need to recreate. Confirm that an active user has an enabled grant of the
built-in `cluster_admin` template. The migration keeps those grants and the
built-ins. It drops other grants, custom templates and other invite offers.
Removing denies can broaden access. Check that no deployment depends on
issued workload TLS. This release retains the workload CA but stops issuing
and delivering workload certificates.

Use **self-deployment**. Upgrade every secondary through the running
primary. Confirm each has restarted and is waiting for protocol 22 before
upgrading the primary itself. On restart the primary takes a private
format-7 recovery copy, rewrites the log and rebuilds state before serving.
The secondaries reconnect automatically.

Verify the nodes, sign in as an administrator, restore the intended access
and check the first format-8 backup. The log hashes change. See the
[rollout and recovery procedure](docs/go-divergences.md#go-format-7-to-8)
for disk space, policy compatibility and rollback.

## v0.0.655 (released 2026-12-14)

The storage formats of the primary and of a node and the cluster protocol
are unchanged. This release starts on a cluster that runs v0.0.654 and on
no earlier one.

### What changes

- **A locked user does not sign in and holds no session.** A user who
  waits for an approval, after an invite or after a recovery, is refused at
  sign-in with a password and with a passkey, and a session of that user is
  refused on every request. An approval enables a fresh sign-in. In
  v0.0.654 such a user held a session that reached its own account alone.
- **A link sets every credential in one request.** The page of an invite
  or of a recovery asks for the password and registers a passkey before it
  uses the link (`POST /v1/auth/link/passkey/start`), and ends on a notice
  that a cluster admin must approve the account. It opens no session. With
  `auth.require_passkey` the link needs a browser that supports passkeys.
- **A user locked while it works is cut off.** A write of a user that a
  recovery locked after its request was authenticated is refused, and an
  open page of that user loses its event stream.
- **The code for a release before v0.0.654 is removed.** The open of the
  primary database adds no column and removes none. The worker and log
  databases run no migration statements. The primary revokes no link at
  its start. A database of an earlier format is refused with `this
  database is of an earlier format than this release reads`.
- **The installer takes no `--password-login`.** An install command that
  passes the flag fails. Remove it from any script.
- **The installer and the agent assume root.** The installer does not
  check who owns the data directory, an uninstall does not remove an
  `opendeploy` account or `/etc/sudoers.d/opendeploy`, and the agent
  restarts units without `sudo`.

### Before upgrading

- Approve or reject each user who waits for an approval, or tell them:
  their session stops working with the upgrade of the primary, and they
  sign in again once approved.

### Not checked

- The end to end suite on the VMs was not run on this release.
- The sign-in of a locked user and the link pages are covered by unit
  tests of the handlers and of the frontend, not in a browser against a
  cluster.

## v0.0.654 (released 2026-12-14)

The storage formats of the primary and of a node and the cluster protocol
are unchanged.

### What changes

- **A stop that arrives while the agent starts stops the container.** At
  its start the agent looks for the container each instance left running.
  A stop of the instance that arrived before the container was found sent
  no signal, and the agent reported the instance stopped while its
  container kept running without its network. The stop now waits until
  the container is found, and stops it.
- **A container listing that fails at agent start is asked again.** The
  agent asks containerd every 5 seconds until it answers, with a warning
  in its log each time.
- **A Nix build reports its image ready before the store is measured.**
  The walk of the store and the garbage collection above the size cap run
  afterwards, so a deployment starts without waiting for them. The next
  build of the same repository waits for them, as before.
- **The store size is in the agent's log.** The lines for the size of the
  store, its number of paths and a garbage collection are no longer in the
  build output. They are in the log of the agent of the node, under the
  `NixStore` tag, with the time the walk took.

### What to expect

- While containerd does not answer at agent start, an instance of the
  node keeps the status it had and a stop of it waits. Nothing bounds
  that wait.

### Not checked

- The end to end suite on the VMs was not run on this release.
- The stop during agent start is covered by unit tests with a stand-in
  for containerd, not on a node with containerd.
- The measurement after a build was not run on a node with a Nix build.
