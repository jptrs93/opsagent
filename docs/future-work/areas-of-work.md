# Areas of work

16 December 2026.

Keep related changes together in their agreed sprint. Each section
records what other work can rely on until then. [Proposed areas](#proposed-areas)
are still open for discussion.

## Pruning and retention

**Launch decision.** Launch with `Forever` for all five retention classes
(configuration, instances, statuses, logs and metrics). Rust genesis stores
these in `SystemConfig.settings.retention`. Settings validation rejects
finite periods. No prune operation runs. The engine keeps every version
and workers keep every chunk. Plan storage capacity for continued growth.

**After launch.** Roll out [configurable retention](../../datamodel/entities/core/system_config.dm)
and [System.Prune](../../datamodel/block/block.dm). Keep `Forever` as the
default for existing clusters. Selecting a finite period changes eligibility.
History stays in state until a prune applies the
[eligibility and dependency rules](../../datamodel/materialised/retention.dm).

- **Pruning in the engine.** Implement policy changes, scheduling, replay,
  counters and state roots. Test that restoring a snapshot gives the same
  result as full replay when pinned versions survive their successors.
- **Redacted replay.** Decide how to authenticate dependencies hidden from
  a verifier, including reported chunks that pin core settings.
- **Retention on the worker.** Coordinate file removal and inventory sync
  so a reconnect cannot register a pruned chunk again.
- **Asset content.** The sweep of interrupted uploads, the sweep of content
  that nothing refers to, the `Deleting` state, and the delete of the bucket
  object
  ([asset-content-deletion-and-bucket-usage.md](asset-content-deletion-and-bucket-usage.md)).
- **Retention of the archive and of the backup bucket.**

### Open pruning decisions

A version is eligible only when the protocol permits removal and the
configured retention period has elapsed. The protocol still needs to
settle three questions.

- **Historical references.** Which references must remain resolvable?
  The model currently keeps the exact secrets, plain values and assets
  pinned by every retained deployment version. Should keeping a deployment
  for audit also keep everything needed to run it again?
- **Finalized instances.** A running instance needs its exact deployment
  version. After finalization, would the deployment ID and version number
  alone suffice? The model currently keeps the deployment version too.
- **Expired records.** When can the last version of a user, agent or
  instance session, invite or recovery link be pruned? The general rule
  keeps it indefinitely. Decide which of expiry, revocation or completion
  starts the retention period for each type and what evidence must survive.

The model currently prunes both streams in one block. If core and reported
prune independently, define how each prune checks pins from the other
stream, including when one stream still retains an eligible record.

## Block log compaction and subscription bootstrap

**Base case.** [Node subscriptions](../../rust/crates/runtime/README.md#node-subscriptions)
resume from a durable cursor and catch up to live delivery. The projection
snapshot covers the worker's view. Replaying history still requires the log.

- Implement [sparse stream heads](event-log-storage.md#sparse-stream-heads)
  at ten-block intervals and [sparse proofs](event-log-storage.md#sparse-proofs)
  for historical redacted replay. Test rebuilding from the durable log
  with no MatDB, including a tail between intervals and a leadership change.
- Coordinate chunk replacement with the log reader so active replays can
  continue. When the requested history is no longer available, bootstrap
  the subscription from a [checkpoint](event-log-storage.md#checkpoint-transfer)
  and replay subsequent blocks.

## Primary replication and failover

**Base case.** Rust supports signed control changes, Full replay and live
replication, primary material transfer and [planned handover](primary-replication-and-acceptance-rule.md#rust-implementation).
The default self-hosted installation runs one leader.

- Connect the managed controller, routing, automatic reconnection and
  cross-host receipt transport. Reconcile outstanding acknowledgements
  on restart before serving a replicated tenant.
- Resolve [worker elections, fencing and competing histories](primary-replication-and-acceptance-rule.md#deferred-implementation-decisions).
  A rejected history currently stops at `Rebase`.

## Rate limits, quotas and resource budgets

The [runtime resource limits note](runtime-resource-limits.md) records the
first implementation, the choices made while building it and what is left.

**Base case.** The Rust runtime limits concurrent expensive jobs, provider
calls, transfers and replay reads. Each member subscription has byte and frame
limits on outstanding deliveries. Engine threads serve runnable tenants
round-robin. Fixed [admission limits](../engineering/primary-networking.md#admission-limits)
cover sockets, client tunnels, credential attempts by address, queued
openings and the request rate of a tenant and of a principal. Per-tenant
storage and bandwidth budgets remain open.

- Set request rates for members and per session. Make the limits
  configurable and decide the shares of the users of one tenant.
- Define storage quotas and budgets for concurrent operations and expensive
  computation.
- Limit simultaneous subscriptions, replay work and bandwidth. Check that
  a busy tenant leaves capacity for others.

## Settings, the host and the stores

**Base case.** The [settings reference](../../user-docs/src/routes/reference/system-settings/+page.svelte)
covers the host, listeners, backup, assets and archive. Changing the
configured destination affects new copies. Each existing copy pins the
settings version that locates it.

- **The store of a managed host.** Where a managed service keeps the assets
  and the chunks of a tenant, and its configuration.
- **A move of content between stores.** A change of `assets` or of the
  store of the archive leaves existing copies where their record says. A
  background move to the new store is not designed.
- **The settings page with the backup off.** `BackupOff` holds no bucket,
  so switching the backup on again starts from empty fields. The page can
  refill them from the earlier version of the settings.

## Secret custody and signed operations

**Base case.** [Self-hosted custody](../engineering/secrets.md) trusts the
primary with key selection, authorisation and the first custodian's keys.
Worker admission assigns all scopes. A control-only standby receives no custody assignment.

The [independent custody proposal](secret-keys-shares-and-keeper.md)
covers separate provisioning, root proofs, signed releases and standby
recovery. Coordinate signed input and redacted views with
[verification](signed-writes-and-verification.md).

The [field partitions](entity-redaction-report.html) and opt-in
[local worker projection](../../rust/crates/projection/README.md#local-worker-projection)
are implemented. Next, exercise the [draft write acceptance rules](entity-partitions-and-write-acceptance.md)
in the primary and clients and check releases against the public dependency
list of the exact version assigned to the recipient.

## Proposed areas

The following areas are candidates.

- **[User keys, sessions, invites and recovery](user-invite-links.md).**
  Finish workload client signatures and the
  transition away from unsigned bootstrap. Decide root rotation policy.
- [Migration of existing clusters](../go-divergences.md#cutover-checklist).
- **Access for agents and service-account workloads.**
  [Survey](rust-primary-remaining-work.md#access-for-agents-and-service-account-workloads).
- **Web UI TLS.** [Survey](rust-primary-remaining-work.md#web-ui-tls).
- **End-to-end verification against Rust.**
  The [native and Chromium suites](../../testing-vms-rust/README.md#native-and-browser-checks)
  cover both custody modes. [Deployment checks](rust-primary-remaining-work.md#end-to-end-verification)
  remain open.
- **Releases and installer.**
  [Survey](rust-primary-remaining-work.md#releases-and-installer).
- **Hardening.** [Survey](rust-primary-remaining-work.md#hardening).
