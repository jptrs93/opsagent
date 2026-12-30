# Importing a Go primary

**Status.** The conversion to the control model is **planned** and not
built. The tool stops with one error, `the conversion of an earlier
cluster to the control model is not built yet`, where it would write the
founding decision or key material: the principal of the primary node, the
guard key, the recovery copies or machine keys. The rest of this document
describes the conversion to the earlier key design. See
[control, authority and key custody](../../../docs/future-work/control-and-custody.md)
and [what the conversion has to do](../history-rewrite/README.md).

`primary-migration` reads a prepared Go format 8 SQLite history and writes
a new Rust format 5 log and MatDB state. For a Rust v0.0.666 log, use
[history-rewrite](../history-rewrite/README.md) instead.

From `rust/`, build with `cargo build --release -p primary_migration`.
Supply the stopped Go primary's data directory and a new output path
outside that directory.

```sh
primary-migration --data /path/to/stopped-primary --out /path/to/new-primary
```

The default database is `primary.db` under the supplied directory.
`--db` selects a copy explicitly. With only `--db`, the tool can inspect
and convert the history but the resulting Rust primary cannot open the
Go secrets. With `--data`, it also converts and checks the sealed values.

The importer constructs new operations from the source mutations,
including the founding and custody writes. The two source tables
provide no common write sequence. In each output block it places
the constructed core writes before the reports, retaining the order
within each list. It keeps separately generated operations distinct
even if they have the same author and timestamp.

Each output write advances the global sequence once. Imported proposals
use that sequence for the nonce. A newly signed custody contribution
keeps its complete signed proposal header, including its operation ID
and nonce. The importer checks the sequence and authenticates each block,
including its custody contributions. It replays the log into a fresh
state file and compares the two sealed heads.

Trusted replay keeps historical operations such as `ViewedUpdates`
for link revocations and `DeletePasskey` for passkey removals.
Inferred `RevokeSession` writes also receive a nonce.

The built-in `cluster_admin` template gains cluster-wide `custody.rotate`,
including system custody. This rule does not delegate to agents.

The importer discards every user password hash, the old passkey
requirement and bearer strings from user invitations and recoveries.
It omits password-only profile updates and any writes and blocks left
empty. Existing read sessions keep their historical operation IDs.
An invitation acceptance keeps the user and their passkeys.

Check the report for non-rejected users without an active key. Only
passkeys can be imported from the Go account records. The importer
leaves the public origin unset, so check the settings and recovery
route before switching. See the [migration guide](../../../docs/engineering/go-primary-migration.md#user-sign-in).

The importer converts lifecycle timestamps into explicit statuses. A
removed passkey becomes a revoked user key. A revoked session or invite
stays revoked, and a used recovery becomes redeemed. An approved agent
session becomes active when it has a token, including a session created
by its owner. The importer rejects a recovery marked both revoked and
redeemed, or a pending or rejected agent session with a token. The
transition times remain available through block acceptance metadata.

User and agent sessions keep their token hashes. Their lifetime is
the original expiry minus the activation block's acceptance time,
capped at 48 hours for users and six hours for agents. The importer
refuses an active token already expired at activation. For a session
already revoked at the start of the imported history, the remaining
interval is clamped between one millisecond and the applicable cap.
The session remains unusable. Pending and approved agent sessions
without tokens require a new request after import. Imported sessions
carry no signing authority.
