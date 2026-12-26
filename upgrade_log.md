# Upgrade log

Notes for operators upgrading a cluster, newest release first. Each entry
covers what changes on disk and on the wire, what to check before upgrading,
and what to expect during and after the rollout.

## v0.0.666 (mandatory release, released 2026-12-18)

Upgrade every node to **v0.0.666** before moving to the next release.
This is the last release with Rust block format 4 and cluster protocol
29. Do not skip it. The following release requires an offline history
rewrite to format 5 and uses protocol 30.

### Preparing for the next release

**The conversion of an existing cluster is planned and not built.** The
next release founds a cluster on the
[control model](docs/future-work/control-and-custody.md): a control
sequence of signed decisions, a root of signers with a threshold and
custody by entitlement. A build of `main` founds new clusters and opens
no cluster of v0.0.666 or v0.0.667. The
[history rewrite tool](rust/crates/history-rewrite/README.md) stops at
block 1 of such a log with `the conversion of an earlier cluster to the
control model is not built yet` and writes nothing. Stay on v0.0.666 or
v0.0.667 until a release ships the conversion. The entry of that
release names the supported source versions, the credentials the tools
need and the cases they refuse.

Until then:

1. Back up the cluster data and the local keys. Keep the matching
   `master.key` with each copy of the log.
2. Keep the original printed founding credential and every later root
   key in private files, apart from the log. The conversion builds the
   founding decision of the cluster from the control record and the
   root key of the earlier form.
3. Record the cluster ID and the exact origin that existing passkeys
   use, including the scheme and any non-default port.
4. Plan one downtime for all members. Protocol 30 does not mix with
   protocol 29. Never pair the old MatDB files with the new log.

The rest of this entry describes the next release. Each sentence about
what the rewrite does describes the tool as written before the control
model, and is confirmed again when the conversion is built.

**The root is a set of signers with a threshold.** A phrase of 24 words
gives one signer and the two recovery keys of a small cluster. `init`
and `install primary` take the public keys of the root as
`--root-bundle FILE`, which `root create` writes on the device of the
holder. Without it the installer generates a phrase and shows it once.
`--root-key-file` is gone. Administrator sessions alone cannot replace
a lost phrase. See [the root](docs/engineering/secrets.md#the-root).

**A control decision changes who decides and who holds keys.** The
signers, the wrapping recipients, the standbys, the custody
entitlements, the control grants and the write trust change only in a
decision that the threshold of root signers signs, or one grantee
within its control grant. `root propose` prepares a decision, `root
sign` adds a signature and `root submit` relays it. See
[decisions and signatures](docs/engineering/secrets.md#decisions-and-signatures).

**The cluster ID is the control head of the founding decision**, at
control sequence 1. An earlier cluster has no such decision, so the
cluster ID of a converted cluster is decided with the conversion. The
trust pin of each worker and the material sealed under the earlier ID
depend on that answer.

**Custody follows an entitlement.** The admission of a node grants no
custody. A decision entitles the principal of a node to the keys of the
scopes it names, and the node then acquires them. See
[making a node a custodian](docs/engineering/secrets.md#making-a-node-a-custodian).
A node whose principal holds an appointment or an entitlement is not
evicted until a decision removes it. A leader that lost its custodial
keys starts, and [`root restore-custody`](docs/engineering/secrets.md#restoring-custody)
gives the keys to an entitled principal from the recovery copies.

**A wrapping recipient changes at once.** Recovery copies are sealed
to the key of a wrapping recipient. A decision that replaces that key
takes effect when it is accepted. The holders seal new copies to the
new key, and the root retires the earlier copies with
`root retire-recovery-copies`. Keep each phrase and
each recovery key for as long as a backup of its period is kept. See
[recovery recipients](docs/engineering/secrets.md#recovery-recipients).
The [guard key](docs/engineering/secrets.md#rotating-the-guard-key)
rotates by an operation of its own. Protocol 30 requires hybrid key
transfers for rotation and standby acquisition.

**The write trust has new names.** `init` and `install primary` take
`--write-trust trusted-leader` or `--write-trust verified-writes`. A
later change takes a control decision. `run` no longer takes
`--control-verification`: the control decisions of a history are always
verified. Remove the flag from a unit that passes it.

**The keys of the leader are replaced offline.**
[`root replace-leader-identity`](docs/engineering/secrets.md#replacing-the-leaders-identity)
runs on the machine that holds the `node.seed` of the leader, with the
node stopped. The node ID, the cluster CA and the enrolled workers stay
as they are. The command takes the cluster ID, so record it with the
root phrase. A leader without its `node.seed` refuses to start. The
restore of a lost leader on a new machine is planned.

The rewrite adds `custody.rotate` to the built-in `cluster_admin`
template without agent delegation. Custom grants and `space_admin`
retain their previous permissions. [Custodial rotation](docs/engineering/secrets.md#rotating-custodial-keys)
advances one scope at a time and leaves existing secret versions intact.

Format 5 stores each accepted write once in global order. A write
affecting both core and reported state contributes its complete hash
to both histories. New clusters bind the cluster CA in the founding
decision. Workers check the control sequence on enrolment, including in
projection mode.

[Rotating the cluster CA](docs/engineering/secrets.md#rotating-the-internal-cluster-ca)
is a separate, optional root action. It immediately disconnects all members.
Before rotating, upgrade every node, confirm it has a trust pin and
verify access to the public enrolment endpoint. For a worker without a
saved public address, check the release server origin or configure
`--recovery-endpoint wss://cluster.example.com/tunnel`. The existing
member TLS key is sufficient for collection. No new invite is needed.

Protocol 30 also changes the proposal layout. Upgrade clients and
reissue outstanding signed links. The proposal header now carries the
operation ID explicitly. Ordinary proofs use `OpenDeploy/authored-write/v3`
and cover every proposed mutation in order, including reported changes.
The custody records of an earlier cluster are converted with the cluster,
which is planned.

Keys, sessions, invitations and recovery links now carry explicit status
values. The rewrite converts their former lifecycle timestamps to these
statuses. Use the block time of a transition for audit. Expiry requires
no write.

Read sessions and temporary keys now expire and revoke independently.
The rewrite derives user session lifetimes from existing deadlines,
capped at 48 hours. The dry run refuses existing temporary signing keys.
Closing a read session leaves outstanding keys visible in **Signing keys**.

**Account passwords are removed.** The rewrite discards all account
password hashes and password-only changes. It removes the passkey-only
setting and obsolete bearer secrets for user, node and agent invitations and recovery.
Reissue those links. Existing read sessions remain subject to their own expiry and
revocation. Keep the old history protected because it still contains
the old credential material.

**Node enrolment uses signed invitations in both trust modes.** Generate
a fresh link in the dashboard. Supply the cluster ID separately with
`--trusted-genesis`, or a control checkpoint with `--trusted-checkpoint
SEQ:HEX`. The leader logs the checkpoint as `control checkpoint
<seq>:<digest>` at its start and after each decision. Use
`--verify-history` to enable authenticated replay.
Enrolled workers keep their existing membership and replay settings.

Users can sign in with a passkey or a twelve-word signing phrase.
The client derives the signing key locally. Native keys remain available
even without a WebAuthn origin. A user without an active key needs a
signed recovery link and approval, or root-signed administrator recovery.
Changing or clearing the public origin revokes existing passkeys.

**Update clients and workers with the leader.** Both modes require signed
user, agent and workload proposals, signed node reports and signed secret
releases. Workloads must supply a fresh signing key when requesting an
instance session. Reconnect with a new session to replace a bearer-only
workload session. A browser may prompt for a signing key before a reveal.

Rename an account through `EntityWrites`.
`RenameAccount` and `ViewedUpdates` are retired. Approval and signed recovery
now submit a complete user. `CheckSignedLink` requires a signature from
the link holder before returning a recovery target's name, email and
existing WebAuthn handle.

Clients must submit complete next-version updates to revoke sessions,
links and keys. The session projection now includes the credential hash.
Use `RevokeLink` for invitation and recovery links and `RevokeUserKey`
for permanent credentials. `DeletePasskey` is reserved for historical replay.
An agent can view its own session to revoke it.

Replace old agent URLs and saved prompts from **Sessions**. Open
invitations keep their expiry and remaining uses. Each new URL registers
a fresh public key before sharing. This applies to user, node and agent
invitations and recovery links. Copies survive sign-out and temporary
key expiry. Revoking the permanent credential or parent disables them.

Direct bearer issuance
(`CreateAgentSession`) is retired. Agent clients must sign the request
with the invitation key and generate their own Ed25519 key pair. Save
the bearer and pickup secret at request time. Approval and collection
each change the key and then the read session in two consecutive writes.
Both lifetimes start at activation and are capped at six hours. Repeat
uncollected legacy requests. Download the new Python module and schema
and install `cryptography>=40` before requesting a session.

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
