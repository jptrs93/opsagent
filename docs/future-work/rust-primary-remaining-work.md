# Rust implementation gaps

Review of the self-hosted build on 15 December 2026. These are limits
and verification tasks. The [areas of work](areas-of-work.md) govern
the timing of deferred changes. Check the current implementation and
tests before treating a dated observation as an outstanding defect.

## Operator access and verification

### Access for agents and service-account workloads

The [edge](../../rust/crates/edge/src/) exposes the tunnel, transfers,
health and downloads. Agents and workloads can use the [Rust client](../../rust/crates/client/README.md)
or implement the wire protocol. There is no JSON API, command-line
client or agent instruction endpoint.

### Web UI TLS

The [primary](../../rust/crates/primary/src/lib.rs) loads a pinned certificate
secret. Local CA and ACME modes still need a launch-time bundle. Automatic
provisioning, renewal and local trust instructions remain open. See
[host configuration](../engineering/primary-networking.md#host-configuration-and-settings).

### End-to-end verification

The [VM suite](../../testing-vms-rust/README.md) distinguishes the service
and enrolment checks from the full scenario matrix. Verify upgrade,
authentication limits, reinstall behaviour, release downloads and rollback
on disposable machines before cutover.

## Feature gaps

### Pruning

The [launch policy](areas-of-work.md#pruning-and-retention) is `Forever`
for all five classes. The engine indexes already support pruned records.
Configurable retention and pruning are post-launch work.

### Asset content

- No sweep of interrupted uploads or of content that nothing refers to. A
  move of content to `Deleting` is refused.
- No migration of existing content between local storage and S3.
- The asset fields of the backup status are always zero.

### Retention on the worker

Track retention with [pruning](#pruning). Cancellation of running queries
still needs worker support. Verify which component logs reach the worker
store in addition to workload output.

### Workload networking

See [network implementation](../engineering/networking.md#planned-workload-networking)
for placement, balancing and ingress dependencies. The viewer also lacks
ingress diagnostics. Check [subscriptions](../../rust/crates/runtime/src/subscriptions.rs)
and the [policy authorisation test gap](../engineering/network-policy-e2e-coverage.md#authorization).

### Sources

Only `https://github.com/` remotes are accepted
(`rust/crates/sources/src/github.rs`). Private registries and paging of image tags are missing.

### Releases and installer

- Releases reach the primary by a manual copy into its release directory.
  The release workflow has no Rust build.
- The primary is not upgraded from the Nodes page. The web distribution is
  not upgraded with the binary.
- Review release selection, a dry run, removal of installed data, TLS
  provisioning, passkey policy and additional origins during installation.
- The offline command that makes a new root key is missing.

### Refusal detail

A refused write returns no law identity and no field path. The browser
build shows a generic message for those refusals. Detail in a refusal was
deferred by the user, so this is listed and not planned.

### Browser build

Beyond the items above:

- upload progress reports 0 and 100 per cent only;
- the "Received" bytes of the stream status always show 0;
- the restore instructions in Settings are manual steps with placeholders.

## Hardening

- [Rate limits, quotas and resource budgets](areas-of-work.md#rate-limits-quotas-and-resource-budgets)
  have a dedicated sprint. The first [admission limits](../engineering/primary-networking.md#admission-limits)
  use fixed defaults. Members have no request rate and storage quotas
  remain open.
- **Sessions.** The requesting address and the user agent of a user session
  are left empty. Extra passkey origins are not supported.
- **Process logging.** The Rust primary and worker print a few lines and
  have no structured logging in the node process.

## Related work

- [Control records, full replication and primary material](areas-of-work.md#primary-replication-and-failover)
- [Host and storage integration](areas-of-work.md#settings-the-host-and-the-stores)
- [Independent custody and signed releases](secret-keys-shares-and-keeper.md)
- [Verification](signed-writes-and-verification.md) and [subscription bootstrap after compaction](areas-of-work.md#block-log-compaction-and-subscription-bootstrap)
