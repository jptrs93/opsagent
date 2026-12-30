# Leader identity and root recovery

A [leader replacement](../../spec/index.html#leader-replacement) gives
the same principal fresh machine keys. A bound worker keeps its node ID.
A [planned change](../engineering/secrets.md#replacing-the-leaders-identity)
moves the existing local store to the new keys. A [planned handover](../../rust/crates/node/README.md#planned-handover)
transfers leadership to a standby and requires the old writer to retire.

## Restore of a lost leader

Use this procedure when the leader's machine keys are gone. Root
signatures authorise a replacement. Recovery keys open earlier material.
Different people can supply these independently.

### Choosing the history to extend

1. Isolate the old writer. Keep it offline and reprovision it before reuse.
   A newer epoch cannot stop a disconnected writer on another branch.
2. Obtain the cluster ID independently of the backup. Compare the history
   with records held by other participants. Keep all accepted control
   decisions. Stop if a newer or conflicting head is known.
3. Accept a specific core head only after assessing possible loss. A
   valid backup can predate a revocation or a change of root signers.
   Replay proves neither freshness nor that the old writer has stopped.

### Restore

Use a trusted host with the service stopped, a physical backup directory
and a new data directory. Keep private files on temporary protected
storage and remove them from the host after use. With a single signer,
start with the following command.

```sh
opendeploy-node root replace-leader-identity \
  --backup /srv/history --data /srv/restored \
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase
```

The command restores the selected tenant, replays from genesis and stops
with the block number and core head. Check them as described above.
Repeat against the restored directory, omitting `--backup`. Supply any
independently observed heads as repeated `--known-head BLOCK:HASH`
arguments. The command rejects a history missing any supplied head.

```sh
opendeploy-node root replace-leader-identity \
  --data /srv/restored --trusted-genesis "$CLUSTER_ID" \
  --accept-head "$CORE_HEAD" --phrase-file /run/private/root-phrase
```

With several signers use the same `--submission FILE` throughout.
[Collect signatures](../engineering/secrets.md#replacing-the-leaders-identity)
on that decision. The final run can use the signed file alone.
After interruption, rerun against the same data and accepted head.
Keep the staged directory until the command finishes.

The replacement block commits the new identity, retires all TDH2a
pairs and reserves fresh keys. Ordinary writes then establish the guard
version and leader scope epoch with their recovery copies. Other affected
scopes await their custodians. The final run also tries any recovery
keys derived from the phrase supplied to that run.

Restore asset bytes, volumes and listener configuration separately. If
the stored web certificate is locked, supply the certificate and private
key with `--cert` and `--key`. Keep the existing workload CA. Issuing
certificates under it requires access to its sealed key.

### Unlock

The leader can run with earlier values locked. Check `root status` for
missing material. On the trusted, stopped leader, supply an earlier
phrase with `--phrase-file` or one or both recipient keys.

```sh
opendeploy-node root unlock-leader \
  --data /srv/restored --trusted-genesis "$CLUSTER_ID" \
  --guard-recipient-key /run/private/guard \
  --custody-recipient-key /run/private/custody
```

Each recipient file can hold the raw 32-byte key or the phrase that
derives it. Repeat with different keys as needed. The command checks
the history and local leader identity, checks recovered material against
its commitments and keeps only keys the leader may hold. It leaves the
identity and epochs unchanged. Recovered TDH2a custody uses fresh pairs.

A historical value needs its guard version and access to its custody
key. Standard custodians that still hold the key can supply their part.
Under TDH2a the loss of the leader shares requires fresh pairs. For
other entitled principals use [online assisted recovery](../engineering/secrets.md#restoring-custody).
Without a usable copy or a surviving holder, earlier values may be lost.

## Remaining checks

The [installed standby test](../../rust/crates/node/tests/self_hosted.rs)
covers restoring a previously promoted leader.

- Exercise a subsequent planned handover to a resynchronised standby.
- Test the procedure across hosts with independent storage and routing.
