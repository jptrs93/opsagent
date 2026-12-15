# Rust primary integration differences from Go

The [endpoint inventory](primary-protocol.md#client-endpoint-review) covers
all 59 [client RPCs](../../api-contract/api_service.proto) and 10
[cluster RPCs](../../api-contract/cluster_service.proto) as of 14 December
2026. **Runtime** describes implemented behavior. **Proposed** marks open
choices. Coverage here means a destination or a retirement decision for
each RPC. Cutover still requires testing the consumers and migrating data.

## Implementation status

The [self-hosted primary](../../rust/crates/primary) serves a separate
[browser build](../../frontend-rust), [Rust client](../../rust/crates/client)
and [worker](../../rust/crates/worker). The [test fork](../../testing-vms-rust)
distinguishes native, Chromium, Linux service and remote enrollment
checks from the extended VM scenarios. The Go release and Go data migration
remain separate concerns.

- All 57 [client operations](../../rust/crates/datamodel/src/operation_id.rs)
  have [tunnel handlers](../../rust/crates/runtime/src/tunnel/requests.rs).
  The [HTTP/1.1 edge](../../rust/crates/edge) serves WebSocket upgrades at
  `/tunnel` and single-use HTTP transfers at `/transfer`. The host supplies
  certificates and tenant routes. Existing Go JSON clients need adapting.
- Of 20 cluster operations, 17 open from the node side and three
  [open from the primary](../../rust/crates/runtime/src/tunnel/observe.rs)
  for logs, metrics and preparation output. The HTTP/2 listener authenticates
  each member using its client certificate.
- The [engine loop](../../rust/crates/runtime/src/engine_thread.rs) drives
  deadlines, session expiry, connection observations and drain releases.
  Startup signals key availability to the certificate operator when
  the host has loaded a master key. Shared unlock and dynamic key custody
  remain deferred.

## What can disappear from the client protocol?

| Candidate | Recommendation | What has to change |
| --- | --- | --- |
| `Head@1`, `Subscribe@4` | **Proposed**. Keep as engine primitives and in-memory tests while building the viewer. Omit from the ordinary browser protocol unless a separate consumer needs them. | Render the block last applied from the snapshot and updates. A fresh global head or notification of every commit is a different requirement. |
| `StateSnapshot@31` | **Proposed**. Give the state exchange a snapshot-only mode and a follow mode. | Both return the same scoped opening. Snapshot-only completes immediately without occupying the live subscription slot. Preserve a one-shot call for agents. |
| `RunReport@43` | **Runtime** keeps this operation. The primary combines authorized status history with a bounded log tail. | Request one instance and run. Display the report even when its log query fails. |
| `RenameAccount@13`, `RevokeSession@11`, `RevokeAgentSession@29` | **Proposed**. Use `ViewedUpdates@61` for actions on visible versioned rows. | Prove each caller has the row and version. Keep a way for a delegated agent to revoke itself without needing a full viewer. Decide retry semantics. |
| `ArchiveStatus@41` | **Runtime** computes the summary on demand. Consider a scoped archive summary alongside backup status if a live dashboard needs it. | The viewer gets no chunk inventory. The primary must still compute the summary. Avoid computing it for every idle connection. |

### Client-side configuration export

Rust drops `ExportConfig` and reserves client tag 33. Export active
deployments, spaces, settings, current plain values, secret metadata and
asset metadata from a single applied admin view. Omit asset bytes and
secret contents.

[Go export](../../backend/app/primary/webuihandler/export.go) checks cluster
view permission and separately enumerates objects across spaces.
[Viewer scope](../../backend/app/primary/domain/viewscope/viewscope.go)
selects these objects independently. An admin can reconstruct the intended
configuration. A scoped viewer may only have a partial configuration.
Choose whether to offer an explicitly scoped export to other viewers.
Never present a partial view as a complete cluster export.

Change the [export overlay](../../frontend/src/components/exportConfigOverlay.js)
to read the tree at one applied block. Avoid mixing in newer optimistic
[receipts](../../frontend/src/state/write.js). Test a fixture with multiple
versions, pinned older versions, a deletion, system values and a restricted
space. Decide whether tools need Go's exact sorting and empty-field pruning.
The export describes current configuration and omits historical versions
unless the product explicitly includes them.

### One state exchange for the viewer

Go already shares the opening calculation between [snapshot and stream](../../backend/app/primary/webuihandler/state_stream.go).
The [browser](../../frontend/src/state/deployments.js) follows changes.
[Agents](../../backend/app/primary/webuihandler/agent_instructions.md)
fetch one snapshot and poll. Preserve both uses. Decide the agent transport
before retiring the JSON routes.

Go attaches the initial node access list to the opening viewer message.
Rust builds both openings from [one scoped snapshot](../../rust/crates/runtime/src/dispatch.rs).
`StateSnapshot` returns a single viewer message. `SubscribeState` sends
sidecars with node access followed by a bare `BlockFrame` at the same head.
Apply both before displaying the initial view. Preserve later access changes
even when there are no tree changes. On reconnect replace the old scope.
Test scope loss and regain without a fresh connection. The [viewer](../../datamodel/wire/block_frame.dm)
can skip invisible blocks. A heartbeat carrying the last delivered
sequence need not report the newest global commit.

**Runtime**. One live subscription per tunnel. Stop uses the existing
exchange ID. The application accepts in-flight updates until Stopped and
consumes the private unsubscribe acknowledgement. Rust keeps the sequence-only `Subscribe` operation separate from the
scoped `SubscribeState` exchange. `StateSnapshot` uses the same scoped
opening without holding the slot. The runtime removes credentials and
invite link keys before building viewer frames. Verify any UI workflow
that previously reconstructed an invitation link from a snapshot.

### History, logs and source discovery

- **Runtime**. `RecentlyDeleted` and `DeploymentHistory` read committed
  records. The [view](../engineering/api.md#global-state)
  omits final instances, earlier status versions and most deleted
  deployments. A removal can also mean lost visibility. The client cannot
  reconstruct an authorized recycle bin by remembering removals.
- Rust orders history by descending block and then by write within each
  stream. Within a block it presents configuration before reports. Go uses
  timestamps. Read the status and its version from the wrapper. A node's
  observation time can go backwards. Deleted pages use descending deletion
  write sequence with ascending deployment ID for ties.
- **Proposed**. Let callers select versions, instances or status ranges
  and page at a stable head. The [logs page](../../frontend/src/pages/logs.js) fetches
  full history just to populate a version picker. The [run report UI](../../frontend/src/components/runReportOverlay.js)
  uses a separate operation. Like the [Go report](../../backend/app/primary/webuihandler/run_report.go),
  Rust returns up to 20 lines in chronological order for stopped runs.
  A run without a recorded status is refused. A missing log source yields a warning.
- [DeploymentVersions](../../backend/app/primary/webuihandler/deployments.go)
  discovers **available upstream** branches, commits or image tags.
  [DeploymentHistory](../../backend/app/primary/webuihandler/deployment_history.go)
  records **previously deployed** versions. Share source discovery with
  [ValidateRepository](../../backend/app/primary/webuihandler/repo_validate.go).
  Distinguish a saved deployment ID from an arbitrary proposed source.
  Go checks deployment view for the former and creation access for the
  latter. Resolve the saved source on the server and keep credential use
  within that authority. Keep `Releases` for the product's own binaries
  and checksums.
- **Runtime** combines four metrics RPCs in `Metrics` with a workload or
  node scope and latest or range mode. Rust checks `ViewLogs` for the
  relevant resource. The application merges compatible results in node
  order, preserves gaps and warns about missing nodes or mismatched time
  grids. An entirely unavailable query fails. The [worker store](../../rust/crates/worker-logs)
  reads live rows and immutable compressed chunks from SQLite. The archive
  format differs from the Go store. The Linux tests query a running workload.

## Member operations and workload certificates

### Node installation and upgrades

The [node executable](../../rust/crates/node) runs a primary, a worker or
both. The [installer](../../rust/crates/node/src/install.rs) creates one
`opendeploy-node.service` and stores the static roles in `run.json`.
A combined node uses one Rust process. The worker still connects over the
cluster mTLS listener. The [worker](../../rust/crates/worker/README.md)
owns its Rust client, SQLite store, log and metric queries, compaction and
archive sync. The Go child handles machine reconciliation and cached inputs.
Containerd remains independent.

Primary installation creates the first block with the cluster settings,
keys, node, spaces, grants, placement and ingress defaults. Ordinary startup
requires an existing log. Use `opendeploy-node restore` for offline replay.
Worker installation downloads `opendeploy-node-<version>-linux-<arch>` and
`opendeploy-reconciler-<version>-linux-<arch>`. The [release installer](../../rust/crates/installer)
is shared by installation and self-upgrade. A successful automatic upgrade
exits the node and systemd restarts every configured role. Clients reconnect
when that includes the primary.

Go's `NodeSoftware.net` selects an independent proxy release. Rust uses
`NodeSoftware.reconciler` for the Go child that also supplies the proxy
image. The Rust agent and child must share one version. Each has its
own SHA-256. Rebuild these references for migrated nodes. Do not reuse
a Go deployment's old proxy hash for a new reconciler. An activation
uses one release symlink for both executables. A download or verification
failure leaves the old release running. The worker reports an agent
failure and retries after five minutes or when the requested pair changes.

### Connection observations

Go [records connection changes](../../backend/app/primary/domain/nodes/nodes.go)
as primary writes under [group zero](../../api-contract/model/events.proto).
Rust already gives these [observations](../../rust/crates/engine/src/operators/nodes.rs)
the logged ID `System.ObserveNode@3`. During migration identify the
observation by its author and mutations. Group zero covers other writes too.

**Runtime** uses `Internal.NodeConnected@23` and `Internal.NodeDisconnected@24`
for application commands about the authenticated member session. The primary
authors the logged observation. A new session replaces the old one. Only
the current connection can take a member offline. Eviction closes the session
and writes its own offline observation. Reconnecting with a known
evicted key also triggers teardown on the worker. The cluster listener
returns HTTP 410 for this key and HTTP 403 for unknown identities.

Go [records the enrollment source address](../../backend/app/primary/webuihandler/node_enrol.go)
after the invite write. Rust passes the socket peer IP alongside
`Client.EnrollmentRequest@53`. The primary records it in a separate
`System.ObserveNode@3` event in the same block. The invite receipt still
contains only the node. A member connection refreshes the address. Adapters
without a peer address omit the enrollment observation.

### Route withdrawals

**Runtime** scopes [drain waits](route-flips-and-instance-draining.md) to
the sessions that previously took a withdrawn target. Go compares sequence
numbers across reporting nodes and can delay one rollout for another.
Rust includes a subscribed worker before its first report. A clean
`NetworkStatus@13` releases its waits through the applied sequence. A
disconnect, replacement or stream stop clears that session's waits.
Unchanged targets need no acknowledgement. Rust keeps the 30-second
deadline during live operation. On primary startup the scheduler moves
inherited drains to `Terminate` immediately.

### Member requests

- **Runtime** binds the node at registration. The node supplies an authored
  instance session create with the container's digest. The receipt supplies
  the assigned ID. Only `RunServing`, `RunStandby` and `RunDraining` allow
  new sessions or workload input fetches. Existing sessions survive
  `Terminate` until finalization or ordinary expiry.
- Replace the two Go value endpoints with one `RuntimeInputs@3` batch.
  Tag 4 stays reserved. A single out-of-scope reference refuses the batch.
  Use versions pinned by the assigned instances, including during rollout.
  Publishers can fetch their latest issued ACME certificate secret. Assets
  stream separately. GitHub credentials require a Nix build or GHCR image.
- Go bootstrap and Rust genesis both store an independent workload CA
  certificate and signing key. [Workload certificates](workload-certificates.md)
  are deferred.
- **Runtime** sends inventory to the engine directly. The primary authors
  System 11 for inventory changes and System 12 for confirmed objects.
  Both upload work and completion can discover an existing object. Rust
  requires matching size and SHA-256 and checks the current row again before
  committing. Both the memory and [S3 targets](../../rust/crates/application/README.md#archive-targets)
  use tenant, node and digest below any configured prefix. Members upload
  directly with a signed create-only PUT and the supplied headers. The
  primary checks size and SHA-256 by HEAD. Verify checksum support and
  map old archive keys before migrating existing archives.

## Authentication and writes

**Runtime**. `ResumeSession@2` replaces Login and returns the bound principal,
session kind, ID and expiry. CurrentSession is retired and tag 10 is reserved.
Use the successful authentication reply on that tunnel. Logout detaches
it. Revocation invalidates a session across connections. The application
owns exchange progress and the engine owns binding and expiry.

- The Go browser validates its saved bearer through current-session.
  The [WASM core](../../frontend-rust/core/src/lib.rs) stores the credential
  returned at sign-in and resumes it on a new tunnel. It builds writes
  with the numeric session ID and manages scoped snapshots, subscription
  updates and optimistic receipts. The browser still handles WebAuthn
  prompts and rendering.
- Keep `Account` on demand for private passkey metadata and password
  presence. [Go](../../backend/app/primary/webuihandler/account.go) reads
  these from the full user. Ordinary viewer leaves omit credentials.
  Keep password changes, registration and deletion as credential operations.
- [Rust viewed updates](../../rust/crates/engine/src/submission/users.rs)
  already implement self-rename, owner revocation and agent decisions.
  [Go user](../../backend/app/primary/webuihandler/user_sessions.go) and
  [agent](../../backend/app/primary/webuihandler/agent_sessions.go)
  revocations can succeed again when already complete. A stale versioned
  write may fail. Update the [sessions UI](../../frontend/src/pages/sessions.js)
  and agent instructions if adopting this change. Preserve rejection of a
  pending request, self-revocation and the distinction from logout.
- **Runtime**. Passkey start and finish now run within each login,
  registration, invite or recovery exchange. Consider returning login
  methods on tunnel setup and link details as the first response of
  invite acceptance or recovery. Keep standalone discovery if the public
  landing page needs it before a tunnel exists. Root creation and recovery also reserve the login slot.
  Keep root-only listing, key rotation and unlock separate from ordinary
  viewer actions.
- The current [Go API](../../api-contract/api_service.proto) and
  [Rust exchanges](../../datamodel/protocols/client/links.dm) both return
  pending approval for invite acceptance and recovery. Keep approval and
  subsequent sign-in separate. Go starts the optional passkey proof on a
  separate route. Rust keeps it within the same exchange.
- Keep agent request and pickup independently resumable. Approval can
  outlive a connection. Collection can consume a one-time credential.
  Cover a lost reply after collection. Keep direct delegation for callers
  with no approval wait.
- **Runtime** keeps [ClusterCaFingerprint@52](../../datamodel/protocols/client/enrollment.dm)
  separate from the public web CA. It requires permission to create nodes
  and an unlocked vault. [Node invite creation](../../frontend/src/components/nodeInviteOverlay.js)
  must retain the generated link for sharing. Rust redacts the link key in
  viewer state, so [copying a link later](../../frontend/src/pages/cluster.js)
  requires a retained copy or a new invite. Revocation accepts the redacted row.
- **Runtime**. The [enrolling client](../../rust/crates/worker/src/enrollment.rs)
  uses the invite's web origin and a public WebSocket tunnel for enrollment
  and certificate collection. HTTPS checks the host against public roots
  plus any private PEM roots supplied through `--web-ca` to the installer.
  Rust verifies the returned cluster CA against the invite's `ca` fingerprint
  before installing the worker's mTLS credentials. HTTP remains available
  for isolated tests and exposes the invite token in transit. Before
  production deployments, decide whether to require an explicit HTTP
  opt-in and how to distribute private web CA pins.
- **Runtime** keeps Client 53 for the invite-authored write. Client 54 and
  Cluster 6 use one certificate issuer. After a lost reply, restart or
  expiry, a secondary can regenerate a signed CSR from its retained key
  and poll Client 54. No replay of the invite or original CSR bytes is
  necessary. Renewal over Cluster 6 uses the authenticated peer certificate.
  Migration must preserve the immutable public-key identifiers and all four
  sealed cluster records. Rust provisions them together in System 9 and
  renews the primary server certificate alone in System 10.
- Rust drops [NodeExposure](../../backend/app/primary/domain/nodes/evict.go)
  and reserves client tag 37. When migrating the [eviction dialog](../../frontend/src/components/evictNodeOverlay.js),
  keep the current placement warning from the viewer state and remove
  the historical rotation checklist. Go infers exposure from past instance
  assignments, which pruning can erase. Revisit credential delivery
  history when designing auditing.
- Keep server-side `GenerateSecret` for agent creation without receiving
  plaintext, even though the browser has a local generator. Preserve
  create-only behavior. [CheckCertificate](../../backend/app/primary/webuihandler/secrets.go)
  checks a pinned secret without downloading its key. Keep reveal explicit.
- **Runtime**. [ResetNixStore](../../backend/app/primary/domain/nixstores/nixstores.go)
  returns a scoped write receipt. Nodes should compare the repository's
  reset version when deciding whether to reseed. Several requests can
  share a timestamp. The published set contains the latest version for
  each repository and a reconnect receives the whole set.

### Cross-space moves

**Rust restricts all four moves to cluster administrators.** A cluster
administrator is a user who holds `access.write`, in person or through an
agent session with a delegated allow of it. Go checks
separate permissions on the source, destination and referrers. Rust drops
`PreviewMove`, the [Go preview endpoint](../../backend/app/primary/webuihandler/moves.go),
and reserves client tag 34.

At cutover, replace the preview RPC in the [move UI](../../frontend/src/lib/spaceMove.js)
with a local calculation from the admin view and hide moves for other callers.
Submit one [atomic write](../../datamodel/protocols/client/writes.dm).
Refresh on conflict. The [engine](../../rust/crates/engine/src/submission/moves.rs)
checks every rewrite and rejects historical pins and leftover references.
Remove or edit grants naming the old deployment before the clone, either
separately or as leading mutations of the same write. Account for their
count in the clone placeholder. Never transfer access implicitly.

### Entity shapes

**Rust follows `datamodel/` as retyped on 15 December 2026.** Go keeps the
earlier shapes. The information is the same, so a migration converts each
entity without a decision.

- A selector is a union. The spaces of a rule or of a policy are listed
  spaces or all spaces. The nodes, the node permissions and the domains of a
  policy are an exact list or all but an excluded list. The users of a grant
  are exact users, all users but an excluded list, or exact service accounts.
  The service accounts of a rule are listed accounts or all accounts. Go has
  a record with optional lists and a law that exactly one is present.
- The effect of a node access policy and of a space domain policy is an enum.
- The version of a deployment is in its source, and is absent where Go has an
  empty string. The same holds for the Nix target, the user and the working
  directory of the runtime.
- The readiness signal is part of the Rollover strategy.
- The host mounts of a runtime are `host_mounts`.

The [Rust worker](../../rust/crates/worker/src/desired.rs) writes the input
of the Go reconciler in the Go form.

## Application service integration

The [application guide](../../rust/crates/application/README.md) describes
configuration, shared Tokio execution and admission limits. The [Rust client](../../rust/crates/client)
can use an in-process peer or a WebSocket. The [listener](../../rust/crates/edge) takes host-supplied TLS and
tenant routes. Live provider access is opt-in.

- Test old passkey handles and credential encodings before migration.
  Rust uses webauthn-rs records. Existing Go passkeys may require conversion
  or re-registration. Set the trusted origin per tenant. User session
  address and user agent remain empty. The peer IP is currently used
  only for node observations.
- The agent pickup secret is random. Its digest identifies the request.
  Collection mints a separate bearer and is single-use. A lost reply
  requires a new delegation. An approved request has a 15-minute pickup
  window. The operator still approves through a viewed update.
- GitHub release binary hashes use the API asset digest. Older assets with
  only `sha256sums.txt` need a fallback or a history cutoff. Validate
  pagination and rate limits against deployed repositories. Resolve the
  public release repository configuration before cutover.
- The self-hosted process unlocks one master from a private local file.
  Restoring from the physical backup requires the current root key.
  Verify migrated Go wraps separately.
  A lost rotation reply can leave the caller without the new root key.
  Decide how to recover the replacement before enabling unattended rotation.
- Migrate Go asset versions and shared objects to [logged asset content](primary-asset-content.md).
  Every new Rust upload gets a fresh object and content ID. Replace client
  storage keys with a single-use claim by the uploading session. Consume
  size and digest from the asset view. Negotiate a ticket on the tunnel and
  keep the exchange open for the final result. HTTP upload success confirms
  storage only. The tunnel returns the registered content ID after commit.
  Local assets persist in the data directory. Enabling backup settings
  selects S3 for future uploads. Preserve local-only files separately from
  log backups. Pruning,
  orphan collection and automatic storage migration remain open.
- Shutdown abandons in-flight exchanges. A lost receipt leaves the outcome
  unknown. Reconcile committed state before retrying. Only the engine waits
  for submitted blocks and syncs materialised state.

## Cutover checklist

- [ ] **Operation IDs and log history.** Replace hard-coded group numbers
  in [browser writes](../../frontend/src/state/write.js), node writes,
  tooling and agent examples. Test the [old group](../../api-contract/model/events.proto)
  to [new operation](../../rust/crates/datamodel/src/operation_id.rs)
  mapping below. Decide how to handle historical group zero and
  primary-authored consequences separately. A log rewrite changes hashes
  and any dependent signatures. Verify replay and resulting state on both
  pre-alpha clusters before switching. Rust [state roots](../../rust/crates/engine/README.md#read-state)
  include allocation and prune counters. Rebuild the materialisation and
  derive viewer and node forests from committed records. Finalize the
  provisional set hash before fixing the migration format.
- [ ] **Write results.** Preserve the distinction between transport
  failure, admission refusal and committed success. Test stale edits,
  assigned IDs, a receipt arriving before the stream, and a lost reply
  after commit. The Rust runtime now supplies a scoped core frame after publication.
  The sequence and mutation headers are also available internally.
  The [tunnel](../../rust/crates/runtime/src/tunnel/replies.rs) sends the
  scoped frame. [SessionInfo::write](../../rust/crates/datamodel/src/authored.rs)
  fills the author and session and leaves the signature empty. Implement
  operation signing and verification separately from host block signing.
- [x] **Nodes.** The Rust client replaces the [Go Connect envelope](../../api-contract/model_cluster_operations.proto)
  with separate [exchanges](../../datamodel/protocols/cluster/connection.dm).
  `Connect` delivers the protocol version, API origin, committed status
  watermarks, Nix reset list and eviction. `FollowProjection` supplies
  the initial [projection](../../datamodel/projections/node_projection_tree.dm)
  and updates, including the assigned profile. The worker acknowledges
  applied networks and fetches pinned inputs under node authority. It
  resumes locally queued status writes using the committed watermarks.
  Reverse queries run independently of projection updates.
- [ ] **Streaming and storage.** Go can cancel log work by request ID.
  Rust cancels locally. The [wire adapter](../../rust/crates/runtime/src/application/wire.rs)
  discards late results and the remote worker can keep running. Decide
  how to propagate cancellation to the worker and test terminal failure
  after partial preparation output. Retry
  interrupted [asset transfers](primary-networking.md#file-transfers)
  with a fresh exchange and ticket.
  The Rust browser uploads asset bytes separately from the metadata
  write. Exercise interruption and progress for multi-gigabyte files.
  The worker resends a complete chunk inventory on reconnect and
  complete changed days between reconnects. An omitted inventory
  and an empty inventory have different meanings.
- [ ] **Consumers.** The Rust host exposes health, static files, WebSocket
  upgrades, transfers, the worker installer and release downloads.
  Public CA distribution and legacy agent JSON examples remain open.
  Document error mapping, timestamp precision, reconnect behavior and
  support for one-shot callers. The model already reserves the retired
  current-session, export, preview and exposure tags. Resolve the remaining
  proposals above before declaring the new protocol stable.

### Write ID crosswalk

These are semantic counterparts for review. The right column lists
operation tags within the named partition, in the same order as the
middle column. A migration still needs to verify event shape and author.

| Go group | Meaning | Draft operation |
| --- | --- | --- |
| 0 | Unspecified or predating groups | Classify from context or retain legacy encoding |
| 1 | Entity writes | Client 30 |
| 2–4 | Deployment, plain value and asset moves | Client 55–57 |
| 5 | Instance statuses | Cluster 12 |
| 6–8 | ACME failure, report and certificate | Cluster 17–19 |
| 9 | Node enrollment request | Client 53 |
| 10–12 | Secret value, placement and move | Client 58–60 |
| 13–14 | Viewed updates and user approval | Client 61–62 |
| 15–17 | Node report, node status and instance session | Cluster 20–22 |
| 18 | Agent session request | Client 26 |
