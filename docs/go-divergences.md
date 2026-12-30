# Go divergences

The reference point is the [Rust implementation](architecture.md) and the
[system specification](../datamodel/README.md). This register covers the
older Go primary, secondary and browser. The Rust worker uses a [separate Go reconciler](../rust/reconciler/)
with its own module and source tree.

Use the [RPC inventory](#client-endpoint-review) when porting a caller,
the [write ID crosswalk](#write-id-crosswalk) for old events and the
[cutover checklist](#cutover-checklist) before moving a cluster.
A cluster leaves Go in three steps: the
[preparation release](engineering/go-migration-preparation.md), Go
v0.0.657, then the offline [migration of the primary](engineering/go-primary-migration.md)
with the tool of the Rust bundle, then the [switch of each worker](engineering/go-worker-migration.md).
No other Go release takes part. The [Go converter](../backend/storage/primarydb2/README.md)
is a development tool and moves no cluster. Never start a Rust primary on
a Go data directory the migration tool has not converted, and never
restore a Go backup with the Rust restore command.

## Where Go trails the target

| Area | Rust or target | Legacy Go behaviour and migration impact |
| --- | --- | --- |
| Interfaces | Numbered client and cluster exchanges. Separate single-use HTTP transfer tickets. | HTTP routes with protobuf messages, JSON clients and a single member stream. Port the caller and its session handling. |
| Writes | A stable operation ID identifies the action in the event header. | Operation groups and unclassified primary writes. Resolve the event's actual effect before converting its ID. |
| State | Independent block log, materialisation and scoped projections. | SQLite holds the log and entity tables in the same transaction. Go calls retained versions a state tree. Its table layout and hash chain cannot serve as a Rust checkpoint. |
| Deployment model | A container spec includes networking, upgrade strategy and service account. Source version belongs to the source. Default volume choices are explicit. A typed declaration holds the targets of environment and mount references. | References are inline. The [Rust worker](../rust/crates/worker/src/desired.rs) expands the indexes for the Go reconciler. A workload union sits beside networking. Readiness is separate. Empty strings and a disabled flag encode choices. Preserve absence, defaults, units and version pins when importing. |
| Access | Typed selectors and effects. Cluster administrators move resources and preview locally. System secrets have no space. | Optional lists, separate checks on the source, destination and referrers, a move preview RPC and system space zero. Re-evaluate visibility and permissions after import. |
| Secret custody | [Standard or TDH2a](engineering/secrets.md) with a secret guard, scope keys and per-value encryption. | Go seals values with a cluster master key. Plan an authorised export and fresh encryption of every retained value and verify historical pins. |
| Settings | Host kind, listener configuration, backup and explicit store choices. Existing copies pin settings versions. | Earlier sections in the primary and browser. The old large-asset check can refuse a change while content is in a bucket. Preserve historical storage locations. |
| Assets | Logged content ID per upload with a one-time claim. | Shared objects by storage key and local placement outside the log. Copy bytes, preserve sharing across retained versions and verify digests and pins. |
| Node lifecycle | One service runs every node, and every node runs the agent. `Node.capabilities` states whether the node runs containers. The agent and its reconciler are one release, stated with the time of its write, and an install made on the machine at a later time is kept. The proxy release is pinned apart under the containers capability, by the hash of the reconciler of that release. A node references its profile at a version or holds one inline. | The remote worker is called a secondary. Separate services and independent agent and proxy releases. A proxy digest cannot identify a reconciler. `operator.worker` and `software` on the node, a profile by id alone, and no record of an install made on the machine. |
| Networking | Drain waits are scoped to live recipients of a withdrawn target. | Progress across reporting nodes can hold unrelated drains. Check simultaneous rollouts. |
| History and observations | History ordered by block and write. MatDB holds the log index and metric manifests. One metrics exchange. | Timestamp ordering, SQLite log index, JSON manifest files and separate metrics calls. Both workers use the same WALs, Parquet files, archive keys and local retention periods. |
| Backup | Physical log objects grouped by history. | Per-format block files. Root key wraps, asset objects and worker history need separate handling. |

## Porting decisions

The [model](../datamodel/README.md) and [Rust runtime](../rust/crates/runtime/README.md)
are the reference for new code. These checks address data and client
assumptions that an endpoint mapping alone cannot resolve.

### Callers and authority

- Resume a saved bearer with `ResumeSession` on each new tunnel. Keep
  native key or passkey challenges and proofs in the same exchange.
  Recreate a viewer subscription with its current scope after reconnecting.
- Sign core proposals by users, agents and workloads in both trust modes.
  Nodes sign reports, ACME submissions and creation of each workload
  session. The workload supplies a fresh public key and signs its
  subsequent writes. See the [authority checks](engineering/signed-core.md#authority-paths).
- Replace agent bearer links with [signed invitations](engineering/signed-core.md#agent-request-and-pickup).
  The owner approves each request. The agent signs activation before
  using the bearer.
- Replace the [move preview](../backend/app/primary/webuihandler/moves.go)
  with a local preview from an administrator's view. Submit the
  [move](../datamodel/protocols/client/writes.dm) atomically and recompute
  the preview on conflict. Review grants naming the old deployment before
  cloning. An agent needs delegated authority to perform the move.
- The old [exposure estimate](../backend/app/primary/domain/nodes/evict.go)
  inferred credential access from past assignments. A current projection
  cannot establish everything an evicted node has seen. Keep any audit
  evidence needed for rotation separately.
- Check legacy selectors for absent lists, exclusions and empty lists
  before constructing a typed selector. Convert system space zero to an
  absent space only for system secrets. Test effective visibility with
  a deny and with a delegated session.

### Stored records and workers

- For a [deployment](../datamodel/entities/core/deployment.dm), distinguish
  a disabled volume, a default mount and an explicit path. Place readiness
  under rollover and preserve source pins. The [worker translation](../rust/crates/worker/src/desired.rs)
  adapts records for the running reconciler. It cannot migrate a database.
- Preserve node key identifiers and the sealed cluster credentials.
  Test certificate renewal after reconnect and a lost enrolment reply.
  Match the worker with its reconciler release. Check both reset version
  and timestamp when importing Nix store reset requests.
- Preserve the worker index alongside its log files. The two indexes
  are independent. An omitted inventory and an empty inventory have
  different meanings. See [archive sync](engineering/chunk-archive.md)
  and [worker storage](engineering/log-storage.md). Both workers retain
  logs locally for 30 days and metrics for 90 days.
- Separate transfer success from the committed asset claim. An interrupted
  transfer needs a fresh ticket. Test a disconnect after the upload and
  before attachment. See [asset transfer](engineering/primary-asset-content.md).

## Capabilities to check before cutover

Some release features still need a Rust equivalent or an explicit retirement
decision. Check the [Rust backlog](future-work/rust-primary-remaining-work.md)
against the build being deployed. In particular, review web TLS provisioning,
command-line and agent access, release delivery, retention, cancellation
of worker queries and the recovery procedure. Go can cancel log work by
request ID. In Rust, ending the local exchange can leave work running on
the remote worker.

## Cutover checklist

- [ ] Rehearse on a copy. Inventory cluster identities, administrator access,
  passkey records, secret wraps, grants, pins, content objects and archive
  locations. Preserve the original database, log, keys and compatible binaries.
- [ ] Convert records and operations together. Recompute affected hash
  chains, rebuild state and compare full replay with the imported head.
  Check both viewer and node projections under the new rules.
- [ ] Identify users without an active permanent key. Passwords and
  bearer links for users, nodes and agents cannot carry over.
  Arrange key recovery and issue new signed links before cutover.
- [ ] Verify root recovery, passkey compatibility, delegated sessions and
  re-enrolment. Check stored credentials against the [Rust passkey adapter](../rust/crates/application/README.md)
  before deciding whether users must register fresh keys. Confirm each worker can fetch its pinned inputs. Keep the
  previous primary isolated when activating the replacement.
- [ ] Exercise stale writes, lost receipts, interrupted transfers, reconnects,
  changed grants and archive inventories. A missing reply can follow a commit.
- [ ] Verify release pairs, browser assets, TLS, backups and a separate
  restore. Decide how to roll back before admitting new writes.

## Write ID crosswalk

These are semantic counterparts for review. The right column lists
operation tags within the named partition, in the same order as the
middle column. The converter preserves authors and maps the numbered
groups below. Replay does not reauthorize historical operations.

| Go group | Meaning | Operation tag |
| --- | --- | --- |
| 0 | Unspecified or predating groups | Preserve operation ID zero |
| 1 | Entity writes | Client 28 |
| 2–4 | Deployment, plain value and asset moves | Client 50–52 |
| 5 | Instance statuses | Cluster 10 |
| 6–8 | ACME failure, report and certificate | Cluster 15–17 |
| 9 | Node enrollment request | Client 48 |
| 10–12 | Secret value, placement and move | Client 53–55 |
| 13–14 | Viewed updates and user approval | Client 56–57 |
| 15–17 | Node report, node status and instance session | Cluster 18–20 |
| 18 | Agent session request | Client 24 |

## Client endpoint review

The left column gives the RPC names in the [client](../api-contract/api_service.proto)
and [cluster](../api-contract/cluster_service.proto) schemas. The right
column gives the corresponding operation or retirement. See the
[protocols](../datamodel/protocols/) for wire types and effects.

### Authentication, sessions and account

| Go RPC | Rust client destination |
| --- | --- |
| GetV1AuthMethods | [AuthMethods](../datamodel/protocols/client/authentication.dm) |
| PostV1AuthPasskeyLoginStart | [PasskeyLogin](../datamodel/protocols/client/authentication.dm) · Begin |
| PostV1AuthPasskeyLoginFinish | [PasskeyLogin](../datamodel/protocols/client/authentication.dm) · Proof |
| PostV1AuthPasswordLogin | Retired. A native key can use [KeyLogin](../datamodel/protocols/client/authentication.dm). |
| GetV1AuthCurrentSession | [ResumeSession](../datamodel/protocols/client/tunnel.dm) |
| PostV1UserSessionsRevoke | [RevokeSession](../datamodel/protocols/client/authentication.dm) |
| GetV1Account | [Account](../datamodel/protocols/client/authentication.dm) |
| PostV1AccountRename | [EntityWrites](../datamodel/protocols/client/writes.dm) · complete user update |
| PostV1AccountPassword | Retired. Rust holds no account password hashes. |
| PostV1AuthPasskeyRegisterStart | Register locally with WebAuthn. |
| PostV1AuthPasskeyRegisterFinish | [RegisterUserKey](../datamodel/protocols/client/writes.dm) signed by an existing permanent key |
| PostV1AccountPasskeysDelete | [RevokeUserKey](../datamodel/protocols/client/writes.dm) |

### Bootstrap, invitations and recovery

| Go RPC | Rust client destination |
| --- | --- |
| PostV1RootAdminsList | [RootAdmins](../datamodel/protocols/client/bootstrap.dm) |
| PostV1RootAdminsCreate | [AdmitAdmin](../datamodel/protocols/client/authentication.dm) with the signatures of the threshold of root signers |
| PostV1RootAdminsRecover | [RecoverRootAdmin](../datamodel/protocols/client/bootstrap.dm) |
| PostV1RootKeyRotate | Retired. A control decision replaces a root signer or the key of a wrapping recipient. [SubmitControl](../datamodel/protocols/client/bootstrap.dm) relays it. |
| PostV1AuthLinkInfo | [CheckSignedLink](../datamodel/protocols/client/links.dm) with proof of the copy key |
| PostV1AuthLinkPasskeyStart | Register locally with WebAuthn after checking the signed link. |
| PostV1AuthInviteAccept | [RegisterLinkKey and SubmitSignedLink](../datamodel/protocols/client/links.dm) with `AcceptInvite` |
| PostV1AuthRecoveryRedeem | [RegisterLinkKey and SubmitSignedLink](../datamodel/protocols/client/links.dm) with `RedeemRecovery` |
| PostV1UserInvitesCreate | [CreateSignedLink](../datamodel/protocols/client/links.dm) with `CreateInvite` |
| PostV1UserRecoveriesCreate | [CreateSignedLink](../datamodel/protocols/client/links.dm) with `CreateRecovery` |
| GetV1AgentSessionsInstructions | No Rust route |
| PostV1AgentSessionsRequestStart | [RequestAgentSession](../datamodel/protocols/client/agents.dm) |
| PostV1AgentSessionsGetSession | [CollectAgentSession](../datamodel/protocols/client/agents.dm) |
| PostV1AgentSessionsCreate | Retired. Use [request, owner approval and collection](engineering/signed-core.md#agent-request-and-pickup). |
| PostV1AgentSessionsRevoke | [RevokeAgentSession](../datamodel/protocols/client/agents.dm) |

### State, reads and subscriptions

| Go RPC | Rust client destination |
| --- | --- |
| PostV1Write | [Named client writes](../datamodel/protocols/client/writes.dm) |
| PostV1GlobalEvents | [StateSnapshot](../datamodel/protocols/client/state.dm) |
| PostV1GlobalEventStream | [SubscribeState](../datamodel/protocols/client/state.dm) |
| PostV1GlobalExportedConfig | Removed |
| PostV1MovesPreview | Removed |
| PostV1DeploymentsRecentlyDeleted | [RecentlyDeleted](../datamodel/protocols/client/deployments.dm) |
| PostV1DeploymentsHistory | [DeploymentHistory](../datamodel/protocols/client/deployments.dm) |
| PostV1DeploymentsVersions | [DeploymentVersions](../datamodel/protocols/client/deployments.dm) |
| PostV1NodesExposure | Removed |
| PostV1NixStoreReset | [ResetNixStore](../datamodel/protocols/client/deployments.dm) |

### External services, archives and streams

| Go RPC | Rust client destination |
| --- | --- |
| PostV1ReposValidate | [ValidateRepository](../datamodel/protocols/client/sources.dm) |
| PostV1Releases | [Releases](../datamodel/protocols/client/sources.dm) |
| PostV1ArchiveStatus | [ArchiveStatus](../datamodel/protocols/client/observability.dm) |
| PostV1DeploymentsLogQuery | [DeploymentLogs](../datamodel/protocols/client/observability.dm) |
| PostV1DeploymentsRunReport | [RunReport](../datamodel/protocols/client/observability.dm) |
| PostV1DeploymentsPrepareOutput | [PrepareOutput](../datamodel/protocols/client/observability.dm) |
| PostV1MetricsQuery | [Metrics](../datamodel/protocols/client/observability.dm) |
| PostV1MetricsLatest | [Metrics](../datamodel/protocols/client/observability.dm) |
| PostV1MetricsNodesQuery | [Metrics](../datamodel/protocols/client/observability.dm) |
| PostV1MetricsNodesLatest | [Metrics](../datamodel/protocols/client/observability.dm) |
| GetV1AssetsContent | [DownloadAsset](../datamodel/protocols/client/assets.dm) |
| PostV1AssetsContent | [UploadAsset](../datamodel/protocols/client/assets.dm) |

### Secrets, enrollment and HTTP resources

| Go RPC | Rust client destination |
| --- | --- |
| PostV1SecretsGenerate | [Generate locally](../rust/crates/client/src/secrets.rs) and submit [SecretValue](../datamodel/protocols/client/writes.dm) |
| PostV1SecretsReveal | [RevealSecret](../datamodel/protocols/client/secrets.dm) with a locally constructed release request |
| PostV1SecretsCheckCertificate | [CheckCertificate](../datamodel/protocols/client/secrets.dm) |
| PostV1SecretsUnlock | No Rust route. [RestoreCustody](engineering/secrets.md#restoring-custody) gives a custodial key to an entitled principal from a recovery copy. The [leader unlock](future-work/leader-identity-and-root-recovery.md#unlock) runs offline. |
| GetV1NodeInvitesClusterCa | Retired. [EnrollmentStatus](../datamodel/protocols/client/enrollment.dm) returns the control sequence. |
| PostV1NodesEnrollmentsRequest | [EnrollmentRequest](../datamodel/protocols/client/enrollment.dm) |
| PostV1NodesEnrollmentsCertificate | [EnrollmentStatus](../datamodel/protocols/client/enrollment.dm) |
| Get | HTTP static files |
| GetV1Healthz | HTTP liveness |
| GetV1TlsCaCert | No Rust route |

## Cluster endpoint review

The worker opens the connection. Handle the [selected mode and replay](../rust/crates/runtime/README.md#node-subscriptions)
before live delivery. A custodian also uses AcquireCustody, TransferCustody,
Contribute and RewrapCustody on the member tunnel. The primary can initiate log,
metric and preparation queries over that connection.

| Go RPC | Rust cluster destination |
| --- | --- |
| GetV1ClusterGithubCredentials | Retired. [SourceCredential](../spec/index.html#operation-Cluster.SourceCredential) releases only the credential of an assigned source. |
| GetV1ClusterAsset | [Asset](../datamodel/protocols/cluster/resources.dm) |
| GetV1ClusterSecrets | [RuntimeInputs](../datamodel/protocols/cluster/resources.dm) |
| GetV1ClusterPlainValues | [RuntimeInputs](../datamodel/protocols/cluster/resources.dm) |
| GetV1ClusterRenewCertificate | [RenewCertificate](../datamodel/protocols/cluster/resources.dm) |
| PostV1ClusterChunksSync | [ChunksSync](../datamodel/protocols/cluster/archives.dm) |
| PostV1ClusterChunksUploadWork | [ChunksUploadWork](../datamodel/protocols/cluster/archives.dm) |
| PostV1ClusterChunksUploaded | [ChunksUploaded](../datamodel/protocols/cluster/archives.dm) |
| PostV1ClusterConnect | [Connect](../datamodel/protocols/cluster/connection.dm), [Named node writes](../datamodel/protocols/cluster/writes.dm), [NetworkStatus](../datamodel/protocols/cluster/connection.dm), [QueryLogs](../datamodel/protocols/cluster/connection.dm), [QueryMetrics](../datamodel/protocols/cluster/connection.dm), [PrepareOutput](../datamodel/protocols/cluster/connection.dm) |

## Legacy releases

The [primary](../scripts/install_primary.sh) and [secondary](../scripts/install_secondary.sh)
release wrappers install the Go services. Keep the release, browser and
protocol versions together when maintaining an existing cluster. Some
clusters predate creation of the workload CA at bootstrap. Check for an
existing key pair before provisioning one.

## Preparation for the storage migration

Go v0.0.657 collects the founding key material of the new format while
the cluster runs. See [preparing a Go cluster](engineering/go-migration-preparation.md).
No Go release converts the history. The [migration tool](engineering/go-primary-migration.md)
of a released Rust bundle, v0.0.667 or earlier, converts the store of the
stopped primary to the Rust format of those releases. The conversion to
the control model is **planned**: the tool of a build of `main` stops
with `the conversion of an earlier cluster to the control model is not
built yet`.

## Go format 7 to 8

This release upgrade only applies to existing Go databases. It leaves the
cluster on Go. The access rewrite changes grants and can broaden access
when a deny disappears.

### Before rollout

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

### Self-deployment from v0.0.655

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

### What startup does

[UpgradeAccess](../backend/storage/primarydb/pq/access_upgrade.go)
verifies the block log and makes a private SQLite recovery copy alongside
the database, named `primary.db.format7-*` for a database named
`primary.db`. It includes committed WAL pages. Protect it like the original
database. The startup log records the path.

A single SQLite transaction rewrites each affected core mutation using the
[frozen decoder](../backend/storage/primarydb/pq/internal/format7),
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

### After startup

Verify that each secondary reconnects and receives its projection. Check
admin sign-in and the grants and invites that survived. Recreate the
desired custom access manually before resuming normal use. Existing node
and domain policies with space exclusions retain their meaning. When
editing one, choose all spaces or select the exact spaces it should cover.

With backup enabled, verify that the new `format8` chain begins at block
one. Keep the old chain and recovery copy until the rollout is verified.

### Rollback

To roll back, stop the primary and restore the format-7 copy with the old
binary in a clean database directory. Keep the format-8 database, WAL and
shared memory files together and separate from the restore. Writes made
after the upgrade are absent from that copy. Return the secondaries to
the matching protocol-21 binaries as well. A protocol-22 secondary cannot
receive a downgrade from a protocol-21 primary.

The [upgrade tests](../backend/storage/primarydb/pq/access_upgrade_test.go)
use a database produced by the format-7 Go writer. They cover replay,
repeated startup and a forced failure at the final format change.
