# Rust primary protocol discussion

This inventory covers the [client API](../../api-contract/api_service.proto)
and [cluster API](../../api-contract/cluster_service.proto). Each row below
proposes a home for a capability. We can merge, rename or retire endpoints
as we review them. The first section lists implemented Rust operations.
See [integration differences from Go](primary-go-divergences.md) for proposed
retirements, the write ID mapping and work to resolve before cutover.
The tables retain draft names for lookup while those decisions are open.

## What exists today

| Operation ID | Request | Effect |
| --- | --- | --- |
| [Submitted operation ID](../../rust/crates/engine/src/submission.rs) | Write | The engine checks the operation and records its ID on the accepted event. |
| `0x0001_0001` | Head | Read the committed sequence. |
| `0x0001_0002` | ResumeSession | Bind an existing session and return its principal, session kind, ID and expiry. |
| `0x0001_0003` | Logout | Clear the tunnel binding and subscription. The session remains valid. |
| `0x0001_0004` | Subscribe | Follow all blocks or one series from the committed head. |
| Client 6, 8–9, 11–16 | Authentication and account | Password and passkey sign-in, methods, account changes and revocation. |
| Client 7, 35 | DeploymentHistory, RecentlyDeleted | Read retained deployment history with versioned statuses or page through visible deletions. |
| Client 17–20 | Root operations | List, create or recover administrators and rotate the root key. |
| Client 21–29 | User links and agents | Issue and consume links, approve through a viewed update and collect an agent credential once. |
| Client 30, 58–59, 61–62 | EntityWrites, SecretValue, SecretPlacement, ViewedUpdates, UserApproval | Submit an authored write under its own operation ID and return a scoped receipt after publication. |
| `0x0001_001f` | StateSnapshot | Read both scoped forests and node access at one committed head. |
| `0x0001_0020` | SubscribeState | Receive sidecars, an opening snapshot and scoped updates until stop or logout. |
| Client 36, 39–40 | Source discovery | Saved deployment versions, Git and image checks, product releases. |
| Client 38 | ResetNixStore | Advance a repository's reset version and return a scoped receipt after commit. |
| Client 41 | ArchiveStatus | Summarize committed inventory by node and kind for callers with node view permission. |
| Client 42–45 | DeploymentLogs, RunReport, PrepareOutput, Metrics | Resolve log access in the engine and link the client exchange to queries on member tunnels. |
| Client 46–51 | Assets and secrets | Upload and download, generate, reveal, inspect certificates and unlock the vault. |
| Client 52–54 | Cluster CA fingerprint, enrollment request and status | Check invite authority, submit a node create and issue a certificate for an approved key. |
| Cluster 1–3 | GithubCredentials, Asset, RuntimeInputs | Resolve the member's pinned inputs at one committed head. Cluster 4 is reserved. |
| Cluster 6 | RenewCertificate | Issue a replacement for the authenticated secondary's key. |
| Cluster 7–9 | ChunksSync, ChunksUploadWork, ChunksUploaded | Reconcile local files, assign direct uploads and confirm verified objects. System 11 and 12 identify the two primary-authored events. |
| Cluster 11, 13 | FollowProjection, NetworkStatus | Stream a member snapshot and updates, then track successful network application by connection. Reports are transient. |
| Cluster 12, 17–22 | Member writes | Commit status batches, ACME reports, node updates and instance sessions under node authority. |
| Cluster 14–16 | QueryLogs, QueryMetrics, PrepareOutput | The primary initiates a separate exchange per target node. |
| Client 55–57, 60 | Cross-space moves | A cluster administrator supplies the clone, reference updates and source deletion in one write. |
| Internal 23–24 | NodeConnected, NodeDisconnected | The application reports member session changes. The primary records observations under System 3, including the peer IP supplied with enrollment. |
| System 13–14 | Register and attach asset content | Register after storage and claim in the same block as the asset write. |
| Internal 10–11, 21–22 | Asset storage | Authorize upload, resolve a pinned download, prepare storage and register the worker result. |
| `0x8000_0001` | GithubCheckTokenUsage | Authorize repository validation and resolve the pinned token for application use. |
| `0x8000_0002` | Unsubscribe | Private call to stop one engine registration by its opening request ID. |

The [runtime guide](../../rust/crates/runtime/README.md) records the
private calls and the [shutdown contract](../../rust/crates/runtime/README.md#write-and-shutdown-contract).
Under normal operation the engine processes queued writes and replies
to live callers. At shutdown it can abandon queued requests and replies.
Each write is atomic even on a hard crash. Syncing the log and materialised
state reduces recovery work.

The [in-memory protocol](../../rust/crates/runtime/src/protocol.rs) uses typed
messages. Register, disconnect, close, stop and commit notifications have no
operation ID. The [application](../../rust/crates/runtime/src/application.rs)
accepts decoded external openings. The GitHub token query stays private to
the application and engine. The [external protocol](../../rust/crates/protocol)
and [Rust client](../../rust/crates/client) share generated messages and
transitions. The [runtime tunnel](../../rust/crates/runtime/src/tunnel.rs)
translates between external exchanges and the application inbox.

### Integration limits

- Native and browser clients can drive a binary WebSocket connection.
  The [HTTP/1.1 listener](../../rust/crates/edge) handles upgrades and
  separate transfers. The host supplies TLS, tenant routing and relying parties.
- The [cluster exchanges](../../rust/crates/runtime/src/enrollment.rs)
  use the immutable node identifier to find an enrollment across restarts.
  The [member listener](primary-networking.md#worker-listener) serves the
  primary certificate, requires mutual TLS under the tenant's cluster
  authority and passes the verified leaf to the renewal tunnel. It reloads
  the certificate when a renewal is published. A self-hosted primary
  renews at startup when fewer than 30 days remain and requests a
  supervisor restart two weeks before expiry.
- The [member adapter](../../rust/crates/runtime/README.md#member-exchanges)
  accepts an authenticated identity in memory or from the member listener
  over HTTP/2. The tunnel serves
  `Connect`, `FollowProjection` and `NetworkStatus` on that connection.
  The [worker](../../rust/crates/worker) handles reverse requests for
  logs, metrics and preparation output. A self-hosted archive resolves
  the backup credentials and archive prefix from committed settings.
- Genesis provisions an independent workload CA. Cluster 5 remains deferred
  until workload certificate issuance, renewal and reload are designed.
- Deployment history returns the full retained timeline for one deployment.
  Deleted pages use the current committed head on each request. The in-memory
  node receiver carries reset sets alongside projection frames. The cluster
  adapter will send them as `Connect.Resets`.

## Operation ID allocation

Use one unsigned 32-bit operation ID throughout the protocol, engine and
event log. Compute it as `(partition << 16) | operation_tag`. For example,
`Client@1` and `Head@1` yield `0x0001_0001`. New assignments start at one.
The [partition registry](../../datamodel/wire/operation_ids.dm) reserves
the high 16 bits. Run `e2e operations datamodel` to list external operations.

| Partition | Meaning |
| --- | --- |
| `0x0001` | [Client operations](../../datamodel/protocols/client/) |
| `0x0002` | [Cluster operations](../../datamodel/protocols/cluster/) |
| `0x0003` | [Primary-authored system operations](../../rust/crates/engine/src/operations.rs) |
| `0x8000` | Private application–engine operations, including [queries](../../rust/crates/engine/src/query.rs) |

Each external invocation executes one operation graph. Its handler can
call private operations as needed. It cannot invoke another external
operation as a step. Message tags belong only to the enclosing operation.
For example, `Proof@3` in PasskeyLogin neither starts an operation nor
identifies a write. Several independent invocations may share a connection.

An external write keeps its operation ID when the engine accepts it.
[Client writes](../../datamodel/protocols/client/writes.dm) and
[node writes](../../datamodel/protocols/cluster/writes.dm) share an
[AuthoredWrite payload](../../datamodel/protocols/common.dm). The selected
operation supplies the ID for the signed event header. The payload has
no second selector. Rust's `Request::Write` is an in-process carrier.

Internal operations also have stable IDs. Their individual assignments
and payloads live in Rust. An internal write records its own ID on its
events. A read produces no event. System consequences have their own IDs
too. For example, AcceptInvite creates a locked user, then the primary
records consumption of the invite in a separate event of the same block.
The two events have distinct IDs.

The Rust header keeps field 7 as a `u32`. Zero means unspecified.
Historical Go group numbers remain readable as their original numbers.
Reassigning previously persisted IDs requires rewriting the affected
hash chain and addressing any signatures. The Rust changes do not migrate
existing logs.

Keep an explicit set of operations available to each client type and session
state. Partition membership alone never grants access. HTTP-only resources and
local function calls need no tunnel IDs.

## Exchange and request lifetimes

| Identifier | Scope and purpose |
| --- | --- |
| Operation ID | Stable name of an action. An accepted write records it in the log. |
| Message tag | One message kind in the graph of one operation. |
| `ConnectionId` | One live tunnel, identified by its application thread and local connection number. |
| `ExchangeId` | One invocation on that tunnel, chosen by the initiating peer and shared by both peers through the final message. |
| `RequestId` | One engine or service call, allocated by the application thread across its connections. |

The [application thread](../../rust/crates/runtime/src/exchange.rs) owns the
mapping from engine requests to exchanges. Exchange and request IDs are
transient. Neither goes into the log. The Rust transport allocates odd IDs for client openings
and even IDs for server openings. Two connections can use the same
exchange ID. Reopening a live ID on the same connection closes that
connection because the two replies would be indistinguishable.

One opening may lead to several engine and service calls. The application
retains the exchange state across messages. Worker and network completions
enter the same inbox as engine results. Each private call gets a
fresh request ID. The engine sees the connection and the call.
It owns authentication, session
expiry and authorization. The application decides which exchanges may
coexist and can enforce future timeouts and budgets. Disconnect discards
the exchange state. A submitted write can still commit.

### Subscription example

1. The client opens Subscribe on exchange 41. The application reserves the
   connection's subscription slot immediately and sends engine request 7.
   A refusal releases the slot. Success returns the head and keeps it open.
2. The client tries Subscribe on exchange 43. The application refuses 43
   locally. Commits on request 7 continue to reach exchange 41.
3. The client sends Stop on exchange 41. The application moves from
   Following to Stopping and sends private Unsubscribe request 8 targeting
   request 7. Updates already in flight still reach exchange 41.
4. The engine ends 7 and acknowledges 8. The application sends Stopped
   on 41 and releases the slot when it receives the end of 7. The
   acknowledgement of 8 stays private. The client can now subscribe again.

The [graph](../../datamodel/protocols/client/tunnel.dm) has one initiator.
After the opening, outgoing transitions determine which peers can send.
In Following, the client can send Stop while the server sends commits or
ends the stream. Logout ends the stream and clears the binding. A Stop
crossing Stopped has no further effect. The application enforces the limit
through Opening, Following and Stopping. The engine can track several
registrations for one connection and stop them individually.

Stop is a local message tag. Client operation tag 5, formerly Unsubscribe,
is reserved.

## Session resumption

`ResumeSession@2` retains the ID of the original Login operation. It checks
an existing credential and binds one unauthenticated connection. Authentication
returns the numeric session ID, kind, expiry and principal ID needed for
authored writes. A user or delegated agent acts for a user. An instance acts
for a service account. The engine checks that binding on subsequent writes.

The client retains this result for the tunnel lifetime. On reconnect it
presents the credential again. Logout clears the binding. Display names
and other mutable account details belong to the viewer or account query.
The former CurrentSession operation is retired and tag 10 is reserved.

## Passkey login

[Client.PasskeyLogin](../../datamodel/protocols/client/authentication.dm)
has the draft ID `0x0001_0006`. A single invocation covers both Go
endpoints. The client sends Begin, the server issues a Challenge, the client
returns Proof and the server answers Authenticated. The server may also
answer Refused at either turn. [Client.ResumeSession](../../datamodel/protocols/client/tunnel.dm)
binds a session using an existing credential.

The application owns transient progress. The graph imposes no general
transaction boundary. A server can record an audit event for each attempt,
including invocations that never reach a terminal reply. The session
commit rule below is specific to successful login.

### Observable requirements

- An unauthenticated tunnel can begin login. A successful invocation
  authenticates that tunnel. Refusal leaves it unauthenticated.
- A proof is valid only for the pending, unexpired challenge of this
  invocation. A second proof, a message from the wrong role or any message
  after completion is outside the graph. No invalid step can authorize a
  session. Expiry while awaiting proof invalidates the challenge. A late
  proof can only lead to refusal.
- Only report success after the credential update, if required, and new
  session have committed together. No transaction stays open while waiting
  for the client.
- Losing the connection or the server discards the unfinished conversation.
  Start a fresh invocation with a fresh challenge. A lost success reply
  does not undo a commit. A new login can create another session. Operations
  where duplication is unacceptable need a durable way to identify the
  effect or check its outcome before retrying.

### Application and engine responsibilities

The [Go passkey handler](../../backend/app/primary/webuihandler/passkey.go)
and [session creation](../../backend/app/primary/webuihandler/user_sessions.go)
provide the starting behaviour. The Rust implementation splits the work across the application and engine.

1. The application thread owns the invocation state. On Begin it uses the
   trusted tenant configuration to generate a fresh challenge and remember
   its purpose, expected relying party, origin policy and expiry. For the
   whole exchange, including waits for Proof and engine replies, reserve
   one login slot shared by ResumeSession, PasskeyLogin, PasswordLogin and
   root operations that create a session. Refuse
   another login on a different exchange while that slot is occupied.
2. On Proof the application consumes the challenge once. It can request
   the verification record and version from the engine, then verify the
   assertion using a WebAuthn library. See [challenge requirements](https://www.w3.org/TR/webauthn-3/#sctn-cryptographic-challenges)
   and [assertion verification](https://www.w3.org/TR/webauthn-3/#sctn-verifying-assertion).
3. A trusted internal completion request supplies the verified credential
   reference and version. The engine checks the current credential, user
   status and policy. A credential removal or account lock can commit while
   the application is verifying the proof. Session issuance and any
   credential update commit together. The engine has no knowledge of the
   external graph.
4. After publication the runtime binds the still-live tunnel. The
   application can now send Authenticated. A disconnect drops pending
   application context even when a submitted write must finish.

The [dispatcher](../../rust/crates/runtime/src/dispatch.rs) permits
unauthenticated discovery and credential proofs. The [application](../../rust/crates/runtime/src/services.rs)
owns the challenge and verifies passkey proofs inline. Fresh sign-in
returns `SignedIn` with session metadata and a resumption credential.
Resumption returns only the metadata.

## Client endpoint review

The left column uses the exact RPC names for searching. The middle column
links to the draft operation or names an HTTP resource. Static files,
health, public CA download and rendered agent instructions stay on HTTP.
Authentication or enrollment can also be bound to HTTP without changing
the message graph. The last column lists what would cross the thread
boundary. Names in that column are proposals,
except for operations identified in the current inventory above.

The runtime also exposes [Head, Logout and Subscribe](../../datamodel/protocols/client/tunnel.dm).
Subscribe follows commit sequences. SubscribeState shares its application
slot and delivers scoped content. StateSnapshot completes in one reply.
See the [runtime](../../rust/crates/runtime/README.md#execution-and-subscriptions).
Review whether the browser needs the two sequence-only operations once
it receives scoped frames.

### Authentication, sessions and account

| Go RPC | Client surface | Proposed work |
| --- | --- | --- |
| GetV1AuthMethods | [AuthMethods](../../datamodel/protocols/client/authentication.dm) | Consider returning public sign-in policy with tunnel setup. Keep discovery available before login. |
| PostV1AuthPasskeyLoginStart | [PasskeyLogin](../../datamodel/protocols/client/authentication.dm) · Begin | Local challenge if policy is already available. |
| PostV1AuthPasskeyLoginFinish | [PasskeyLogin](../../datamodel/protocols/client/authentication.dm) · Proof | LookupPasskey, verify in application, CompleteLogin. |
| PostV1AuthPasswordLogin | [PasswordLogin](../../datamodel/protocols/client/authentication.dm) | LookupPasswordVerifier, verify off the engine thread, CompleteLogin. |
| GetV1AuthCurrentSession | [ResumeSession](../../datamodel/protocols/client/tunnel.dm) | Rebind on startup or reconnect and retain the returned identity for this tunnel. |
| PostV1UserSessionsRevoke | [RevokeSession](../../datamodel/protocols/client/authentication.dm) | Consider ViewedUpdates for owner revocation. Close affected tunnels and keep logout separate. |
| GetV1Account | [Account](../../datamodel/protocols/client/authentication.dm) | Read the caller's account view. |
| PostV1AccountRename | [RenameAccount](../../datamodel/protocols/client/authentication.dm) | Consider a self-rename through ViewedUpdates using the visible user version. |
| PostV1AccountPassword | [ChangePassword](../../datamodel/protocols/client/authentication.dm) | Prepare the verifier outside the engine and commit a credential change. |
| PostV1AuthPasskeyRegisterStart | [PasskeyRegister](../../datamodel/protocols/client/authentication.dm) · Begin | Read registration context for the bound user, then create a challenge. |
| PostV1AuthPasskeyRegisterFinish | [PasskeyRegister](../../datamodel/protocols/client/authentication.dm) · Proof | Verify registration, then AddPasskey for the bound user. |
| PostV1AccountPasskeysDelete | [DeletePasskey](../../datamodel/protocols/client/authentication.dm) | Commit credential removal under the current login policy. |

### Bootstrap, invitations and recovery

| Go RPC | Client surface | Proposed work |
| --- | --- | --- |
| PostV1RootAdminsList | [RootAdmins](../../datamodel/protocols/client/bootstrap.dm) | Check root proof and return eligible accounts. |
| PostV1RootAdminsCreate | [CreateRootAdmin](../../datamodel/protocols/client/bootstrap.dm) | Verify root authority, create user and grant, then establish a session. |
| PostV1RootAdminsRecover | [RecoverRootAdmin](../../datamodel/protocols/client/bootstrap.dm) | Verify root authority, replace credentials and invalidate old sessions. |
| PostV1RootKeyRotate | [RotateRootKey](../../datamodel/protocols/client/bootstrap.dm) | Authorize rotation, coordinate key custody and commit replacement. |
| PostV1AuthLinkInfo | [LinkInfo](../../datamodel/protocols/client/links.dm) | Consider a first response in invite acceptance or recovery if the landing page opens a tunnel. |
| PostV1AuthLinkPasskeyStart | [AcceptInvite](../../datamodel/protocols/client/links.dm), [RedeemRecovery](../../datamodel/protocols/client/links.dm) · Begin | Resolve link context and bind the registration challenge to it. |
| PostV1AuthInviteAccept | [AcceptInvite](../../datamodel/protocols/client/links.dm) | Verify new credentials and consume the invite in the acceptance write. |
| PostV1AuthRecoveryRedeem | [RedeemRecovery](../../datamodel/protocols/client/links.dm) | Replace credentials, revoke sessions and enter pending approval atomically. |
| PostV1UserInvitesCreate | [CreateInvite](../../datamodel/protocols/client/links.dm) | Authorize, generate the link material and commit the invitation. |
| PostV1UserRecoveriesCreate | [CreateRecovery](../../datamodel/protocols/client/links.dm) | Authorize the target and commit the recovery link. |
| GetV1AgentSessionsInstructions | HTTP instructions | Check invite status, then render the instructions locally. |
| PostV1AgentSessionsRequestStart | [RequestAgentSession](../../datamodel/protocols/client/agents.dm) | Consume invite usage and create a pending agent session. |
| PostV1AgentSessionsGetSession | [CollectAgentSession](../../datamodel/protocols/client/agents.dm) | Read status. Successful first collection also commits a token claim. |
| PostV1AgentSessionsCreate | [CreateAgentSession](../../datamodel/protocols/client/agents.dm) | Authorize delegation and commit an immediately usable session. |
| PostV1AgentSessionsRevoke | [RevokeAgentSession](../../datamodel/protocols/client/agents.dm) | Consider ViewedUpdates for operator decisions. Preserve an agent’s ability to revoke itself. |

### State, reads and subscriptions

| Go RPC | Client surface | Proposed work |
| --- | --- | --- |
| PostV1Write | [Named client writes](../../datamodel/protocols/client/writes.dm) | Select the operation directly and return a scoped receipt. |
| PostV1GlobalEvents | [StateSnapshot](../../datamodel/protocols/client/state.dm) | Consider snapshot-only mode on the viewer exchange. Preserve one-shot agent reads. |
| PostV1GlobalEventStream | [SubscribeState](../../datamodel/protocols/client/state.dm) | Return the scoped opening including node access, then stream updates until Stopped. |
| PostV1GlobalExportedConfig | Removed, tag 33 reserved | Build the export from one applied admin view on the client. |
| PostV1MovesPreview | Removed, tag 34 reserved | Cluster administrators preview locally and submit a single [move write](../../datamodel/protocols/client/writes.dm). |
| PostV1DeploymentsRecentlyDeleted | [RecentlyDeleted](../../datamodel/protocols/client/deployments.dm) | Filter by scope and space before counting and paging. Return the last live version and deletion metadata. |
| PostV1DeploymentsHistory | [DeploymentHistory](../../datamodel/protocols/client/deployments.dm) | Read retained deployment versions, instances and versioned statuses in committed block order. |
| PostV1DeploymentsVersions | [DeploymentVersions](../../datamodel/protocols/client/deployments.dm) | Discover Git branches, commits or registry tags. Share provider work with ValidateRepository and preserve saved-source authorization. |
| PostV1NodesExposure | Removed, tag 37 reserved | Show current placements from the viewer state. Omit the historical rotation checklist. |
| PostV1NixStoreReset | [ResetNixStore](../../datamodel/protocols/client/deployments.dm) | Commit the reset and return a receipt. Repeated requests for the same repository must take effect. |

### External services, archives and streams

| Go RPC | Client surface | Proposed work |
| --- | --- | --- |
| PostV1ReposValidate | [ValidateRepository](../../datamodel/protocols/client/sources.dm) | The application checks a Git snapshot or uses optional GitHub and public image clients after authorization. |
| PostV1Releases | [Releases](../../datamodel/protocols/client/sources.dm) | Check access as required, then fetch or cache release metadata in the application. |
| PostV1ArchiveStatus | [ArchiveStatus](../../datamodel/protocols/client/observability.dm) | Keep on demand unless a live dashboard warrants a node-authorized sidecar. |
| PostV1DeploymentsLogQuery | [DeploymentLogs](../../datamodel/protocols/client/observability.dm) | Resolve authorized log sources, then fetch the requested data. |
| PostV1DeploymentsRunReport | [RunReport](../../datamodel/protocols/client/observability.dm) | Read authorized run history. For a stopped run request the last 20 lines and preserve the report if logs are unavailable. |
| PostV1DeploymentsPrepareOutput | [PrepareOutput](../../datamodel/protocols/client/observability.dm) | Resolve log access and placement, then stream from the node. |
| PostV1MetricsQuery | [Metrics](../../datamodel/protocols/client/observability.dm) | Resolve permitted deployment series and read the requested range. |
| PostV1MetricsLatest | [Metrics](../../datamodel/protocols/client/observability.dm) | Use latest mode and gather live samples. |
| PostV1MetricsNodesQuery | [Metrics](../../datamodel/protocols/client/observability.dm) | Use node scope with a time range. |
| PostV1MetricsNodesLatest | [Metrics](../../datamodel/protocols/client/observability.dm) | Use node scope and latest mode. |
| GetV1AssetsContent | [DownloadAsset](../../datamodel/protocols/client/assets.dm) | Resolve an authorized version and stream its content. |
| PostV1AssetsContent | [UploadAsset](../../datamodel/protocols/client/assets.dm) | Store bytes and commit a fresh [content ID](primary-asset-content.md). Claim it once in a separate asset write. |

### Secrets, enrollment and HTTP resources

| Go RPC | Client surface | Proposed work |
| --- | --- | --- |
| PostV1SecretsGenerate | [GenerateSecret](../../datamodel/protocols/client/secrets.dm) | Authorize, generate and seal a secret, then commit its version. |
| PostV1SecretsReveal | [RevealSecret](../../datamodel/protocols/client/secrets.dm) | Check reveal access for a specific version before unsealing. |
| PostV1SecretsCheckCertificate | [CheckCertificate](../../datamodel/protocols/client/secrets.dm) | Check access and inspect the pinned certificate. Return findings only. |
| PostV1SecretsUnlock | [UnlockSecrets](../../datamodel/protocols/client/secrets.dm) | Check authority, unlock through the key service and publish status. |
| GetV1NodeInvitesClusterCa | [ClusterCaFingerprint](../../datamodel/protocols/client/enrollment.dm) | Require node creation permission. Return the 32-byte SHA-256 digest of the cluster CA public key in DER SubjectPublicKeyInfo form. |
| PostV1NodesEnrollmentsRequest | [EnrollmentRequest](../../datamodel/protocols/client/enrollment.dm) | Verify the invite, cluster version and signed CSR. Bind the proposed node identifier to that key and return a node-only receipt after commit. |
| PostV1NodesEnrollmentsCertificate | [EnrollmentStatus](../../datamodel/protocols/client/enrollment.dm) | Accept a signed CSR for the retained key. Report unknown, pending or rejected, or issue a fresh certificate for a member. |
| Get | HTTP static files | Application only. |
| GetV1Healthz | HTTP liveness | Application only. |
| GetV1TlsCaCert | HTTP CA download | Serve the configured public certificate. |

## Cluster endpoint review

Keep the node protocol and its authentication context distinct from the
browser API. The node is the client. The primary can initiate queries
on the established connection. The draft splits the bidirectional Go
Connect stream into independent invocations. Projection updates, writes
and queries may interleave. Transport cancellation interrupts an invocation
and has no operation ID.

| Go RPC | Cluster surface | Proposed work |
| --- | --- | --- |
| GetV1ClusterGithubCredentials | [GithubCredentials](../../datamodel/protocols/cluster/resources.dm) | A running Nix or GHCR workload permits lookup of the configured GitHub token. |
| GetV1ClusterAsset | [Asset](../../datamodel/protocols/cluster/resources.dm) | Resolve permitted asset content and stream it. |
| GetV1ClusterSecrets | [RuntimeInputs](../../datamodel/protocols/cluster/resources.dm) | Check the entire mixed batch before releasing any value. |
| GetV1ClusterPlainValues | [RuntimeInputs](../../datamodel/protocols/cluster/resources.dm) | Include pinned plain values in the same request as secrets. |
| GetV1ClusterIssuedTls | [IssuedTls](../../datamodel/protocols/cluster/resources.dm) | Deferred for the pre-v1 workload certificate review. |
| GetV1ClusterRenewCertificate | [RenewCertificate](../../datamodel/protocols/cluster/resources.dm) | Use the authenticated peer leaf as the key source and the same membership checks and issuer as EnrollmentStatus. |
| PostV1ClusterChunksSync | [ChunksSync](../../datamodel/protocols/cluster/archives.dm) | Reconcile archive chunk metadata. |
| PostV1ClusterChunksUploadWork | [ChunksUploadWork](../../datamodel/protocols/cluster/archives.dm) | Assign eligible upload work. |
| PostV1ClusterChunksUploaded | [ChunksUploaded](../../datamodel/protocols/cluster/archives.dm) | Record upload completion. |
| PostV1ClusterConnect | [Connect](../../datamodel/protocols/cluster/connection.dm), [FollowProjection](../../datamodel/protocols/cluster/connection.dm), [Named node writes](../../datamodel/protocols/cluster/writes.dm), [NetworkStatus](../../datamodel/protocols/cluster/connection.dm), [QueryLogs](../../datamodel/protocols/cluster/connection.dm), [QueryMetrics](../../datamodel/protocols/cluster/connection.dm), [PrepareOutput](../../datamodel/protocols/cluster/connection.dm) | Open the node session, publish reset and eviction notices, follow the projection, report progress, submit writes and serve reverse queries. |
