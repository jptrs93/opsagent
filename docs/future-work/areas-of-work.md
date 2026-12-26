# Areas of work

20 December 2026.

Keep related changes together in their agreed sprint. Each section
records what other work can rely on until then. [Proposed areas](#proposed-areas)
are still open for discussion.

## Pruning and retention

**Launch decision.** Launch with `Forever` for all five retention classes
(configuration, instances, statuses, logs and metrics). Rust genesis stores
these in `SystemConfig.settings.retention`. Settings validation rejects
finite periods. No prune operation runs. The engine keeps every version
in primary state. Worker files have separate local retention of
[30 days for logs](../engineering/log-storage.md) and
[90 days for metrics](../engineering/metrics.md#storage).

**After launch.** Roll out [configurable retention](../../datamodel/entities/core/system_config.dm)
and [System.Prune](../../datamodel/block/block.dm). Keep `Forever` as the
default for existing clusters. Selecting a finite period changes eligibility.
History stays in state until a prune applies the
[eligibility and dependency rules](../../datamodel/materialised/retention.dm).

- **Pruning in the engine.** Implement policy changes, scheduling, replay,
  counters and state roots. [Replay](../../rust/crates/engine/src/replay.rs)
  currently rejects empty mutation lists. Allow one empty event only
  for a valid dedicated prune block. Include it at its global position
  in [both histories](../../rust/crates/datamodel/src/block_codec.rs)
  and in redacted frames. Test that restoring a snapshot gives the same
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

The model prunes both entity partitions in one block. If Core and Reported
ever prune independently, define how each prune checks pins from the other
partition, including when one partition still retains an eligible record.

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

**Base case.** Rust supports the control sequence with a promotion as a
control decision, Full replay and live replication, the transfer of
control material and [planned handover](primary-replication-and-acceptance-rule.md#rust-implementation).
The default self-hosted installation runs one leader and starts no
follower.

- Start a follower from the node binary and add the command that
  proposes a promotion.
- Connect the managed controller, routing, automatic reconnection and
  cross-host receipt transport. Reconcile outstanding acknowledgements
  on restart before serving a replicated tenant.
- Resolve [fencing and competing histories](primary-replication-and-acceptance-rule.md#deferred-implementation-decisions).
  A rejected history stops at `Rebase`.
- Restore a [lost leader](leader-identity-and-root-recovery.md#restore-of-a-lost-leader)
  that has no standby.

## Rate limits, quotas and resource budgets

The [runtime resource limits note](runtime-resource-limits.md) records the
first implementation, the choices made while building it and what is left.

**Base case.** The Rust runtime limits concurrent expensive jobs, provider
calls, transfers and replay reads. Each member subscription has byte and frame
limits on outstanding deliveries. Engine threads serve runnable tenants
round-robin. Fixed [admission limits](../engineering/primary-networking.md#admission-limits)
cover sockets, client tunnels, credential attempts by address, queued
openings and the request rate of a tenant, of a principal and of a member
node. Per-tenant storage and bandwidth budgets remain open.

- Set request rates per session. Make the limits configurable and decide
  the shares of the users of one tenant.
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

**Base case.** Control states who may hold the keys of a scope, as the
[custody entitlement](../../spec/index.html#custody-entitlements) of a
principal. The leader of a [self-hosted cluster](../engineering/secrets.md)
founds with an entitlement for every space and for ingress and holds the
first custodian's keys. Approving a worker gives it no entitlement. A
standby holds the control material by role. The key reconciler on the
leader asks holders for missing material and for recovery copies.

- Run a custodian with no node, apart from the cluster.
- Have the leader check the verification level of a member against the
  minimums of the verification policy. A worker checks its own.
- Retire old recovery copies automatically once the
  [evidence for it](control-and-custody.md#open-decisions-and-checks) is
  defined.

The [independent custody proposal](secret-keys-shares-and-guard.md)
covers separate provisioning, signed releases and standby
recovery. Coordinate signed input and redacted views with
[verification](signed-writes-and-verification.md).

The [field partitions](entity-redaction-report.html) and opt-in
[local worker projection](../../rust/crates/projection/README.md#local-worker-projection)
are implemented. Next, exercise the [draft write acceptance rules](entity-partitions-and-write-acceptance.md)
in the primary and clients and check releases against the public dependency
list of the exact version assigned to the recipient.

## Confirmed small pieces of work

- **Full replay of signed worker reports.** Check required node proofs
  on reported-only writes during [full verification](../../spec/index.html#full-verification)
  and standby replay in `VerifiedWrites`. Admission already checks them.
  Test `InstanceStatuses` and `NodeStatus` with valid, missing and invalid
  proofs under a valid block seal. Keep leader-issued read sessions and
  historical `TrustedLeader` records subject to their own evidence rules.

- **Implemented. Write proofs and retries.** [Protocol 30](../../spec/index.html#write-proofs)
  uses one proposal digest, an eight-byte nonce and a canonical proof
  commitment. The Rust writer and verifier enforce the [same retry rule](../../spec/index.html#replay-protection)
  for signed and unsigned proposals. Login challenges remain transient.
- **Implemented. Link key registration at copy time.** The issuer signs
  [`RegisterLinkKey`](../../datamodel/protocols/client/links.dm) before
  sharing an invitation or recovery URL. Registered copies survive
  sign-out and temporary key expiry. All copies share the parent's limits.
- **Implemented. [Accounts and recovery](../../spec/index.html#accounts-and-recovery).**
  Users sign in with a permanent key. Both trust modes check human
  signatures on live proposals affecting Core and require signed user invites and
  recovery links. `TrustedLeader` still permits unsigned history.
- **Planned. Full history rewrite.** The [offline tool](../../rust/crates/history-rewrite/README.md)
  targets the two existing trusted clusters. It stops where it would
  write the control model, and its [completion](rust-primary-remaining-work.md#control-and-custody)
  comes first. Then dry-run a copy of each log with its actual public
  origin. Check the internal CA fingerprint against an enrolled worker.
  Review all refusals and identify users
  who need a new key before stopping writes. Rewrite into separate storage and verify the result.
  Retain the original for rollback, refresh replicas and worker caches,
  and reissue outstanding links. A fixture run cannot establish that
  either deployed history is suitable.

- **Completed.** [`CoreMutation`](../../datamodel/wire/core_stream.dm)
  carries `header`, `unredacted` and `commitments` in cluster protocol 29.
  Readers derive the body commitment. Protocol 30 workers refresh their
  cached history after the rewrite.
- **Completed.** The [Rust workload client](../../rust/crates/client/README.md#service-account-writes)
  generates an Ed25519 key per session. The node signs the binding to the
  instance and service account. The workload signs its own writes.
  Both modes require these signatures and signed node reports and
  ACME submissions. `VerifiedWrites` adds independent replay.
- **Implemented. [Signed agent requests](../engineering/signed-core.md#agent-request-and-pickup).**
  Each invitation stores a public key. Its holder signs the request.
  The owner signs approval. The agent signs activation, writes and
  self-revocation of the signing key. Direct issuance has been retired.
- **Implemented. Signed secret releases.** [Reveals and node inputs](../../spec/index.html#secret-releases)
  require an end-requester signature in both modes. Remote custodians
  check the signature and version commitments. Only `VerifiedWrites`
  requires independent verification of the key history. Independent
  permission checks and detection of withheld history remain open.
- **Decided. No intermediate trust mode.** `TrustedLeader` and
  `VerifiedWrites` remain the only write modes. In `VerifiedWrites`
  independent proposals affecting Core require author proofs. The leader records
  [read sessions](../../spec/index.html#accounts-and-recovery)
  in Reported under the block seal. Each guarantee depends on
  [what consumers verify](signed-writes-and-verification.md#write-modes-and-consumer-levels).
  - **Remaining.** Custodians check a runtime release against the signed
    deployment version. A remote image is fixed by digest. Decide whether
    approving an agent key requires the permanent key.
  - **Deferred.** A lighter worker subscription, with distrusted keys in
    a control decision and endorsement of existing versions. Controlled
    sources become a later policy layer. They cannot replace signed
    deployments.

## Proposed areas

The following areas are candidates.

- **Emergency invalidation after a leader compromise.** Consider a
  control-authorised block cutoff for read sessions. Require fresh
  sign-in for sessions issued before the cutoff. Preserve independent
  signing keys. Ordinary leadership transfers would continue to honour
  existing sessions.

- **[User keys, sessions, invites and recovery](user-invite-links.md).**
  A [change of the root signers](../../spec/index.html#control-authorisation)
  is a control decision in both modes. [Guard rotation](../../spec/index.html#guard-key-rotation)
  and [custodial rotation](../../spec/index.html#on-demand-custodial-rotation)
  use a scoped permission. Remaining work includes successor identity
  recovery and optional assistance
  from surviving key holders. Keep the split of a recovery key
  outside the protocol.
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
