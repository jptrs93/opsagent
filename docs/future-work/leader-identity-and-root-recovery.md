# Leader identity and root recovery

**Status — partly built.** A planned change of the leader's keys is
built. The rules live in the [specification](../../spec/index.html#leader-replacement)
and the procedure in the [key custody note](../engineering/secrets.md#replacing-the-leaders-identity).
The [restore of a lost leader](#restore-of-a-lost-leader) is **planned**.

This page keeps the reasoning for the replacement, the planned restore,
the [choice of history](#choosing-the-history-to-extend) and the
[remaining checks](#remaining-checks).

## What a replacement is

The root authorises another signing key for the principal of the leader.
The principal and the ID of its node stay. Only the machine holds its
identity. Keeping both IDs preserves the appointments of the principal,
placements and volume references. A replacement host still needs its
local data restored separately.

A planned change and the restore of a lost leader use the same
[control decision](../../spec/index.html#leader-replacement). They differ
in what the machine still holds.

| Material | Planned change, built | Restore of a lost leader, **planned** |
| --- | --- | --- |
| Node seed | Fresh randomness on the same machine. The signing key, TLS key, WireGuard key and machine key are new. No recovery copy. | The same, on the new machine |
| Local store: guard key versions, scope keys and shares | Moved under the new machine key | Lost. The write creates a new guard version and a new epoch of the leader scope. Earlier material returns from its recovery copies. |
| Cluster CA | Kept. `ClusterIdentity` stays as it is. | New, pinned by the decision |
| Custodian pairs | Kept | The pairs that lost a half are retired |
| Root signers, recovery recipients, standbys and trust mode | Kept | Kept |

A machine without the node seed of the leader cannot run the command.
The key reconciler lists the keys that no connected holder can supply,
and `root status` shows them. Leadership alone gives no entitlement to
the keys of a space.

## Restore of a lost leader

A cluster with a usable standby promotes it. The standby already holds
the guard key and the leader scope, so nothing is locked. The production
path for a promotion is **planned**.

Without a standby, recovery has two steps that different people can
perform. Both are **planned**.

| Step | Needs | Result |
| --- | --- | --- |
| **Restore** | A backup and the signing threshold | A working leader. Earlier secrets are locked. |
| **Unlock** | The recovery keys | Earlier secrets open again. |

### Restore

`root replace-leader-identity` runs offline on the new machine. It
prepares the decision, writes a decision file and stops. Run again with
the signatures, it applies the change. With the phrase of a root of one
signer it does both in one run.

The decision keeps the principal, the node ID, the standbys and the rest
of the control state, and pins the new cluster CA. Its `effects` commit
to every other change of the same write.

1. The leader's `Node` gets a new signing key, TLS key fingerprint and
   WireGuard key. Its key inventory is cleared.
2. A new guard version with its recovery copy.
3. A new leader scope epoch, established, with its recovery copy.
4. A new cluster CA, server certificate and workload CA in that scope.
5. Under TDH2a, the pairs that lost a half are retired.
6. A new pending epoch for every scope that has no other live holder.

A restore always creates new keys, even if the old ones could be
recovered. The old machine may have been copied.

The cluster then behaves as follows.

- The web interface and sign-in work. The machine needs a new web
  certificate, from ACME, the local CA or the operator.
- Workers verify the control sequence and collect new member certificates
  at the public address. They must trust its web certificate. See
  [member certificate recovery](../../spec/index.html#member-certificate-recovery).
- Running workloads continue with the inputs stored on their nodes.
- New secrets can be written once their scope has a custodian.
- Revealing an earlier secret, or starting a workload elsewhere that needs
  one, waits for the unlock.

**A locked secret never stops the primary from starting.** The feature that
uses it is unavailable and says so. This covers the backup and asset bucket
credentials, the GitHub token and a supplied web certificate. An
administrator can write a new value at once, before any unlock.

### Unlock

The unlock is [assisted recovery](../../spec/index.html#assisted-recovery)
for the material of the leader: the earlier guard versions and the keys
of the leader scope. A root signer reads the recovery copies, opens them
on the device that holds the recovery keys and seals the material to a
one-time key of the restored leader. `root restore-custody` does this
for the keys of an entitlement.

| To open | Under Standard | Under TDH2a |
| --- | --- | --- |
| Secrets of a space with a live custodian | Guard recovery key | Both recovery keys |
| Secrets of a space with no custodian | Both | Both |
| Earlier credentials of the cluster | Both | Both |

TDH2a needs both because the leader's half of every pair is lost with it.

## Choosing the history to extend

- **Planned rotation.** Stop admission, drain and stop the current writer,
  then extend its final durable head. Verify that remote custodians can
  continue using the same TDH2a pairs after restart.
- **Lost machine.** Prefer promotion of a usable standby. Otherwise isolate
  the previous writer and compare the backup with independently retained
  heads and available replicas. A valid backup proves neither
  freshness nor that the old leader has stopped. A backup from before
  a change of the root signers can still recognise the earlier signers on
  its branch.
- **Possible history loss.** Refuse automatic recovery if a newer or
  conflicting head is known. If freshness cannot be established, require
  explicit operator acknowledgement of the selected head and possible
  loss. Deliberately discarding a known later history requires a separate
  disaster procedure. Never reset a peer's accepted history silently.

A higher leadership epoch orders successors on one branch. It cannot
disable a disconnected writer or settle a fork. A returning machine that
observes its replacement must stop writing and require reprovisioning.
See the [handover rules](primary-replication-and-acceptance-rule.md).

The command refuses a history that lacks a head passed as `--known-head`.
Where `--accept-head` is passed, it also refuses a history that ends at
another head.

## Remaining checks

- Restore a lost leader from a backup, in both trust modes and both
  custody suites, with and without a local worker.
- Replace a leader that took over by promotion with the offline command.
- Promote a resynchronised standby after a replacement. The node binary
  starts no follower.
- Run the VM suite.
