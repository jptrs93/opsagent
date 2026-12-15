# Go access upgrade from format 7 to 8

The Go primary upgrades the deployed format directly. The earlier draft of
the grant model never shipped. A new database starts at format 8 with the
same built-ins as an upgraded database.

## Before rollout

1. Record each cluster's grants, custom templates, subjects, exclusions,
   disabled flags and invite offers using the old release. Keep this record
   private. Leave credentials and link keys out of it.
2. Identify the people who can sign in through an enabled grant of the
   built-in `cluster_admin` template. Confirm that at least one intended
   admin will retain access. A user in recovery cannot sign in.
3. Review custom denies in particular. **Removing a deny can broaden access.**
   Check delegated access, service accounts and open invites. Prepare the
   replacements in the new vocabulary before opening the upgraded cluster
   to traffic.
4. Confirm no workload relies on issued TLS. Keep a current backup of
   the primary and its machine keys. Allow room for a second database
   and the SQLite transaction log. Rehearse on an isolated copy.

## Self-deployment from v0.0.655

1. Keep the old primary running. Use it to deploy the new release to
   **all secondaries first**. Verify the restart on each node. A node
   that has already upgraded will appear disconnected on the old primary.
2. A restarted secondary sends its hello and waits for protocol 22.
   While the primary speaks 21 the secondary retries with backoff from
   one to 30 seconds. It accepts no projection and sends no writes
   until the protocol matches. A secondary still on 21 after the primary
   moves to 22 cannot receive the upgrade over that connection.
3. Pause ordinary changes. Request the primary's own software upgrade.
   The running primary downloads the binaries and restarts. The new
   binary upgrades the database before opening the state engine,
   reconciling host binaries or starting listeners.
4. Watch the startup log for the recovery copy and completion of startup.
   The secondaries reconnect on their next attempt.

The installer is an offline fallback for a primary that cannot upgrade
itself. Stop the primary before making offline adjustments. Installer
validation checks a private snapshot of format 7. Startup performs the
live conversion in either route.

## What startup does

[UpgradeAccess](../../backend/storage/primarydb/pq/access_upgrade.go)
verifies the block log and makes a private SQLite recovery copy alongside
the database, named `primary.db.format7-*` for a database named
`primary.db`. It includes committed WAL pages. Protect it like the original
database. The startup log records the path.

A single SQLite transaction rewrites each affected core mutation using the
[frozen decoder](../../backend/storage/primarydb/pq/internal/format7),
recomputes the core hash chain and log size, and rebuilds the materialized
tables. Existing block and event numbers, authors, entity IDs and deletes
survive. Block hashes change.

- The two built-in templates and the built-in visibility grant take their
  new definitions throughout history.
- A grant of template ID 1 with no arguments keeps its recipients,
  exclusions, ID, name and disabled flag. A grant's name conveys no rights.
  User invites keep only offers of that same template.
- Other historical grants become disabled and custom templates receive a
  placeholder definition. One final primary-authored block deletes any that
  remain live, including grants of `space_admin`. This preserves ID allocation
  and replay. Consult the original database for historical access decisions.

Startup verifies the result before recording format 8. Failure rolls back
the transaction. A subsequent start at format 8 skips the rewrite.

## After startup

Verify that each secondary reconnects and receives its projection. Check
admin sign-in and the grants and invites that survived. Recreate the
desired custom access manually before resuming normal use. Existing node
and domain policies with space exclusions retain their meaning. When
editing one, choose all spaces or select the exact spaces it should cover.

With backup enabled, verify that the new `format8` chain begins at block
one. Keep the old chain and recovery copy until the rollout is verified.

## Rollback

To roll back, stop the primary and restore the format-7 copy with the old
binary in a clean database directory. Keep the format-8 database, WAL and
shared memory files together and separate from the restore. Writes made
after the upgrade are absent from that copy. Return the secondaries to
the matching protocol-21 binaries as well. A protocol-22 secondary cannot
receive a downgrade from a protocol-21 primary.

The [upgrade tests](../../backend/storage/primarydb/pq/access_upgrade_test.go)
use a database produced by the format-7 Go writer. They cover replay,
repeated startup and a forced failure at the final format change.
