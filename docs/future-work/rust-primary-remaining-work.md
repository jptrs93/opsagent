# Rust implementation gaps

Review of the self-hosted build on 15 December 2026. These are limits
and verification tasks. The [areas of work](areas-of-work.md) govern
the timing of deferred changes. Check the current implementation and
tests before treating a dated observation as an outstanding defect.

## Operator access and verification

### Access for agents and service-account workloads

The [edge](../../rust/crates/edge/src/) exposes the tunnel, transfers,
health and downloads. Agents and workloads can use the [Rust client](../../rust/crates/client/README.md)
or implement the wire protocol. There is no JSON API and no command-line
client. The primary serves [instructions and a Python module](../../frontend-rust/README.md#pages-for-an-agent)
to an agent. They do not cover signed writes, uploads, secrets or
metrics.

### Web UI TLS

The [primary](../../rust/crates/primary/src/lib.rs) loads a pinned certificate
secret. Local CA and ACME modes still need a launch-time bundle. Automatic
provisioning, renewal and local trust instructions remain open. See
[host configuration](../engineering/primary-networking.md#host-configuration-and-settings).

### End-to-end verification

The [extended VM suite](../../testing-vms-rust/README.md#extended-multi-vm-suite)
passed in full on 2026-12-17: 206 cases, the machine checks after the flows
and the replacement of the primary from its bucket. It covers two upgrades
of a worker and a release download. Verify authentication limits, reinstall
behaviour and rollback on disposable machines before cutover.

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

- A release carries no signature. A node checks a binary against the
  hash its release states, and the primary reads the hash of a published
  binary from the publisher.
- Review release selection, a dry run, removal of installed data, TLS
  provisioning, passkey policy and additional origins during installation.
- The offline command that makes a new root key is missing.

### Refusal detail

A refused write names the law or the operation rule it breaks, and the
primary prints a line for each refused write. The
[engine](../../rust/crates/engine/README.md#refusals) describes the classes.
Still open:

- **Checks with no law.** 45 checks return the generic refusal because the
  data model has no law or rule for them. Each needs a decision: a new law,
  a new operation rule, or the removal of the check.
  - Keys: a public key that is zero or not a point (`UserKey`,
    `UserSigningKey`, `AgentSigningKey`, `RootKey` and the three link
    keys), a new key that is created revoked, a signing key that names no
    session, a public key or a credential id held twice.
  - Secrets: a stored secret that states a plain value, a sealed secret
    that names no custodial key, and encrypted parts made for another
    write or with a proof that does not hold.
  - Instances and nodes: an instance on another node than its deployment,
    the delete of an instance or a node, one address family for the
    underlay of all members, a key inventory before membership.
  - Invites and recovery: the form of a new user invite and of a new
    recovery, a recovery for a user who is not approved, the shape and the
    form of an acceptance and of a redemption, the grants of an invite
    after its creation, an invite that is closed at acceptance.
  - Settings and assets: retention other than forever, the archive of an
    asset content after its creation, a storage key that is not a digest.
  - Names: a user name with white space around it.
  - Operations with no shape rule: the create of a link, instance
    statuses, and the account and session operations the verifier replays.
- **One law for each refusal.** The engine stops at the first law. A
  refusal states no mutation position and no field path, and is marked
  truncated.
- **What a client is shown.** Every client receives the law or the rule.
  How much a client without a session is shown is not decided.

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
