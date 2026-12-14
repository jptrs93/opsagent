# API design

## Overview

This page describes the deployed Go API. The [E2E data model](../../datamodel/README.md)
specifies the intended types, encoding and behaviour for implementation
and audit. Handwritten and generated code are held to the same contract.
The [Rust primary protocol](../future-work/primary-protocol.md) records
the operation IDs and proposed changes to the client interface.

The API is HTTP + binary protobuf v3. Each service has its own file — `api-contract/api_service.proto` and `cluster_service.proto` — holding its RPC definitions and per-route access policies; model messages are split per entity into `api-contract/model/<entity>.proto` (data model shapes) and `api-contract/model_<entity>_operations.proto` (endpoint request/response shapes). The generator concatenates every file into one schema before running, so a message defined in any of them is visible to all. The contract was written from the DSL under `datamodel/`: an entity shape is the DSL's and field numbers equal the DSL tags. The DSL states the target design, so it differs from the contract where the target is not built (a root key held as an entity, a signature on each mutation and a state root in each seal, a `WriteMetadata` with no `created_time`, no `NodeProjection` around a `ProjectionFrame`, a `ProjectionFrame` with no hashes and no status watermarks, which the primary sends at the start of a node's write connection). The files are one for each entity: `datamodel/entities/core/` for the core entities, the sessions among them, `datamodel/entities/reported/` for the statuses and chunk records, `datamodel/materialised/` for the retention contract and write metadata, `datamodel/projections/` for viewer and node paths, `datamodel/block/block.dm` for the block, `datamodel/wire/node_projection.dm` for what the primary sends a node, and `datamodel/materialised/worker_local_net_state.dm` for the rendered `WorkerLocalNetState`. Go and JS code is generated from the proto schema using [cleanproto](https://github.com/jptrs93/cleanproto/blob/main/README.md), the branch `feat/go-presence-and-oneofs` pinned by commit in `api-contract/proto_generate.sh` (a sibling `../cleanproto` checkout is used when present), whose Go output carries presence and unions: an `optional` field is a `Maybe[T]` (`Present`, `Value`), a `oneof` is a `<Msg>ValueOneof` struct of pointers of which exactly one is set, every message has `Validate()` from its `buf.validate` rules, `Encode()` panics on a message that fails validation, and `EncodeChecked()` returns the error instead. Ids are `uint64` on the wire and in Go. In JS a 64-bit integer field is a `bigint` unless it carries `(cp.js_type) = "number"`, which decodes to a number and throws beyond the safe integer range; every id, block number, write number, counter and epoch-millisecond field carries the option except the sample times `MetricsSample.time` and `NodeMetricsSample.time` (epoch milliseconds). Those two, the nanosecond fields `RawLogLine.time`, `LogRecord.time`, `LogChunk.min_time` and `LogChunk.max_time`, and the random file number `LogChunk.seq` stay `bigint`. `lib/network` keeps `int32` addressing ids internally and callers narrow at that boundary.

The split follows the security boundary, not just size: each service is served on a different listener with a different notion of caller identity, so which file an RPC lives in decides what can reach it.

| File | Service | Listener | Caller identity |
|---|---|---|---|
| `api_service.proto` | `ApiServer` | public front-end | per-route policy: `full` (an active user) or `account` (an instance session) |
| `cluster_service.proto` | `OpsagentClusterV1` | cluster mTLS | client cert CN |

There is no enrollment service and no enrollment listener. A machine that is not a node yet asks for enrolment on the public front-end, through two routes of `ApiServer` that take no session (see [Node enrolment](#node-enrolment)). `enrollment_service.proto` and `EnrollmentV1` were removed with the listener.

## Code generation

Regenerate after changing the proto schema:
```sh
bash api-contract/proto_generate.sh
```

Key generated files:
- `backend/apigen/model.gen.go` — Go message structs and enums.
- `backend/apigen/encode.gen.go` — `Encode`, `EncodeChecked`, and `Decode` per message.
- `backend/apigen/validate.gen.go` — `Validate()` per message from the `buf.validate` rules.
- `backend/apigen/maybe.gen.go` — the `Maybe[T]` presence type.
- `backend/apigen/mux.gen.go` — HTTP mux route registration and request/response wiring.
- `frontend/src/capi/model.js` — JS typedefs and protobuf encode/decode functions.
- `frontend/src/capi/capi.js` — Typed JS API client class.

Decoders silently drop unknown fields, and a peer re-encodes what it decoded.
So for any message that a worker persists or relays (assignments and their
embedded configs above all), moving data to new field numbers destroys it in
the mixed-version rollout window: the old binary drops the new fields on
decode and writes blobs carrying the data in neither format. Keep old field
numbers, or dual-write old and new layouts across the transition and fold the
old layout into the new fields on decode, removing the dual-write only once
every cluster runs the new release. `MsgToSecondary.cluster_protocol_version`
(tag 9) and `MsgToPrimary.cluster_hello` (tag 6) keep their tags, so a
secondary on the wrong release reads a protocol mismatch rather than a
decode failure, and `NodeEnrollmentRequest.cluster_protocol_version` is checked
against `apigen.ClusterProtocolVersion` with `enrollment_protocol_mismatch`
(400) on a mismatch. The four node-local formats that outlive an agent
upgrade (`WorkerLocalNetState`, `CertBundle`, `MetricsSample`, `RawLogLine`) keep every
tag.

## Mux and handler flow (Go)

- Routes use `http.NewServeMux()` with Go 1.22+ pattern syntax (e.g. `"POST /v1/auth/password/login"`).
- Each route decodes the request body, calls its generated service handler, and writes a binary response.
- Primary handlers are split by security surface, one per service file: `webuihandler.Handler` implements `ApiServer` and `clusterhandler.Handler` implements `OpsagentClusterV1`.
- Web UI auth is enforced by `webuihandler.Handler.VerifyAuth`; cluster peer identity comes from mTLS. The two enrolment routes of a machine take no session: the request is authorised by the token of a node invite, and the certificate read by the key of the certificate request.
- Static SPA assets are served from embedded `backend/web/dist`; unknown paths fall back to `index.html`.
- The frontend is built via `//go:generate` in `backend/main.go` before embedding.
- Write handlers go through `state.Write(engine, author, op)` (see [The engine and a write](#the-engine-and-a-write)): every check-then-write sequence (deployments, secrets, plain values, assets, cluster settings) is a write operation that the engine runs on its own goroutine. The operation re-reads its dependencies on the transaction-bound `pq.Queries` and adds its mutations through `b.Apply` to the block the engine writes and publishes. Domain logic lives in `app/primary/domain/<name>` packages (`deployments`, `instances`, `nodes`, `networkpolicies`, `assets`, `secrets`, `values`, `authz`, `users`, `agentsessions`, `systemconfig`); handlers call those functions or `pq.Queries` directly. Deployment endpoints validate in two layers: pure shape rules before the write is queued, and a per-operation validator inside the operation (`inLockValidateDeploymentCreate` / `Update` / `Delete` in `domain/deployments/validate_layers.go`). Authz and network I/O (nix source verification) run before the write is queued; the `expected_block_seq` check closes the gap. Lock order: the asset operation lock (where asset file operations are involved), then a subsystem lock (the secrets manager's, the config service's), then `Mu`: a subsystem holds its own lock while its write waits for the engine, which takes `Mu` to run it.

## Client flow (JavaScript)

- `frontend/src/capi/capi.js` is the typed API wrapper.
- `frontend/src/capi/err.js` decodes `ApiErr` responses and throws JS errors.
- Protobuf encoding/decoding uses generated local runtimes, with no frontend protobuf runtime package required.

## Error handling

- UI errors are `ApiErr` with a `display_err` and `code`.
- `HandleReqErr` logs and writes a binary error body.
- The JS client surfaces the display error via `handleErr()`.
- `POST /v1/write` answers a refused write in its reply and not as an
  `ApiErr` ([The reply of a write](#the-reply-of-a-write)). Every other
  endpoint answers as above.

## Endpoints

Every route below is generated from `api-contract/*_service.proto`.

### Root
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/` | — | embedded SPA assets; unknown paths fall back to `index.html` | NO_AUTH |
| GET | `/v1/healthz` | — | — | NO_AUTH |

### Cluster settings
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/nix-store/reset` | `NixStoreResetRequest` | — | ANY_OF full |

The cluster settings are the `SystemConfig` entity, written through
[the one write](#the-one-write).

### Auth
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/auth/methods` | — | `AuthMethodsResponse` | NO_AUTH |
| GET | `/v1/tls/ca.crt` | — | the local CA certificate as PEM | NO_AUTH |
| POST | `/v1/auth/password/login` | `PasswordLoginRequest` | `LoginResponse` | NO_AUTH |
| POST | `/v1/auth/link/info` | `LinkInfoRequest` | `LinkInfo` | NO_AUTH |
| POST | `/v1/auth/link/passkey/start` | `LinkPasskeyStartRequest` | `WebAuthNOptionsResponse` | NO_AUTH |
| POST | `/v1/auth/invite/accept` | `InviteAcceptRequest` | `PendingApproval` | NO_AUTH |
| POST | `/v1/auth/recovery/redeem` | `RecoveryRedeemRequest` | `PendingApproval` | NO_AUTH |
| POST | `/v1/root/admins/list` | `RootAdminListRequest` | `RootAdminList` | NO_AUTH, the root key in the body |
| POST | `/v1/root/admins/create` | `RootAdminCreateRequest` | `LoginResponse` | NO_AUTH, the root key in the body |
| POST | `/v1/root/admins/recover` | `RootAdminRecoverRequest` | `LoginResponse` | NO_AUTH, the root key in the body |
| POST | `/v1/root-key/rotate` | — | `RootKeyResponse` | ANY_OF full |
| POST | `/v1/user-invites/create` | `UserInviteCreateRequest` | `UserLinkCreated` | ANY_OF full |
| POST | `/v1/user-recoveries/create` | `UserRecoveryCreateRequest` | `UserLinkCreated` | ANY_OF full |
| GET | `/v1/auth/current/session` | — | `LoginResponse` | ANY_OF full |
| GET | `/v1/account` | — | `AccountView` | ANY_OF full |
| POST | `/v1/account/rename` | `AccountRenameRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/account/password` | `AccountPasswordRequest` | — | ANY_OF full |
| POST | `/v1/account/passkeys/delete` | `AccountPasskeyDeleteRequest` | — | ANY_OF full |
| POST | `/v1/auth/passkey/register/start` | — | `WebAuthNOptionsResponse` | ANY_OF full |
| POST | `/v1/auth/passkey/register/finish` | `WebAuthNFinishRequest` | `LoginResponse` | ANY_OF full |
| POST | `/v1/auth/passkey/login/start` | — | `WebAuthNOptionsResponse` | NO_AUTH |
| POST | `/v1/auth/passkey/login/finish` | `WebAuthNFinishRequest` | `LoginResponse` | NO_AUTH |

### Agent sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/agent-sessions/instructions?invite=` | query params: the token of an agent session invite | rendered markdown (HTML when `Accept` prefers it) | NO_AUTH |
| POST | `/v1/agent-sessions/request-start` | `AgentSessionRequestStartRequest` (`invite`, the token of an agent session invite) | `AgentSessionRequest` | NO_AUTH |
| POST | `/v1/agent-sessions/get-session` | `AgentSessionGetRequest` | `AgentSessionPickup` | NO_AUTH |
| POST | `/v1/agent-sessions/create` | — | `AgentSessionCreated` | ANY_OF full |
| POST | `/v1/agent-sessions/revoke` | `AgentSessionRevokeRequest` | — | ANY_OF full |

A request for a session is a write that an agent session invite authors
([The request of an agent for a session](#the-request-of-an-agent-for-a-session)).
A user creates and revokes an invite through `POST /v1/write`.

### User sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/user-sessions/revoke` | `UserSessionRevokeRequest` | — | ANY_OF full |

### Access control

A grant and a grant template are written through [the one write](#the-one-write) (`AuthzGrant`, `AuthzGrantTemplate`). See [auth.md](auth.md) for the access-control model.

### Global state
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/global/events` | `EventStreamRequest` | `EventStreamMsg` | ANY_OF full |
| POST | `/v1/global/event-stream` | `EventStreamRequest` | stream `EventStreamMsg` | ANY_OF full |
| POST | `/v1/global/exported-config` | — | `ExportedConfigBlob` | ANY_OF full |
| POST | `/v1/write` | `WriteRequest` | `BlockFrame` | ANY_OF full |

`/v1/global/event-stream` is the browser's state feed. A browser follows
the primary the way a worker does: it opens with a snapshot of the part of
the state trees it may see, and then receives a frame for each block that
changes that part. The trees, their paths and the scope of a viewer are
described under [State trees](#state-trees).

- The request (`EventStreamRequest`) carries nothing. There is no replay and
  no position to resume from. A reconnect opens with a snapshot again.
- The first message carries the sidecars: the secrets status, and the backup
  status and ingress diagnostics for a cluster viewer.
- The second message is the opening: `block_seq`, `node_access`, and `block`, a
  `BlockFrame{block_seq, time, core, reported}` whose two frames hold one
  change for every leaf of the viewer's scope. It is the snapshot: the first
  block frame of a connection, and the client replaces what it holds with
  it. No field of a frame says that it is the snapshot. The place of the
  block frame in the connection does.
- Each later block that changes something the viewer holds arrives as one
  message with a `block`. A block frame after the first is the changes of
  one block, with the frame of each tree the block changed for the viewer.
  A block that changes nothing the viewer holds sends nothing. No later
  block frame is a snapshot.
- A cluster admin is sent the block frame of every block, with both frames,
  also when a frame holds no change (`treeFollower.step`). The frames give
  it the head of the log: the block with its time and its seal in `block`,
  and the size of the log in `log_size_bytes`
  ([The write log](#the-write-log)). The State page reads
  it there ([frontend.md](frontend.md#the-state-page)). `log_size_bytes`
  is 0 in the frame of any other viewer and in a receipt.
- A heartbeat message every five seconds carries `heartbeat` and the current
  `block_seq`.
- A frame carries the view state. What a tree holds beyond it is served by
  the deployment and status history endpoints, and a descriptor in the frame
  states how much there is ([State trees](#state-trees)).

`/v1/global/events` is the one-shot form for agents and scripts: the same
request, and one `EventStreamMsg` that holds the sidecars and the snapshot
frame together.

#### State trees

The Go API uses two logical trees for the `core` and `reported` streams.
The target viewer paths are in `datamodel/projections` and the frame a
viewer receives is typed in `datamodel/wire/block_frame.dm`. The
[retention contract](../../datamodel/materialised/min_materialised_state.dm)
leaves the layout of the underlying information open. The sessions
are entities of core and are a branch of the core tree. These terms have
one meaning each:

| Term | Meaning |
|---|---|
| State tree | Every entity of a stream that is not pruned: each version of a deployment or a value, each instance, each status an instance or a node had, and a deleted deployment. The root of a tree is its state root |
| Pruned | Gone from the state tree by a rule of the fold. A prune rule is part of the protocol, so a replay of the blocks applies it and gives the same tree and the same tables. A start from a snapshot of the state does not see a pruned entity. Whether the blocks that wrote it are kept is a separate matter, and no code path of the application reads them for it |
| Scope | What a viewer may see of the trees. The access rules select entities, and the paths follow from them ([Scope](#scope)) |
| View state | What a browser needs to draw its pages with no further request. The primary decides it, and it is the same for every browser |
| Reconciliation state | What the node projections are derived from: what a node needs to run its instances. It is not held as a set of paths, and it is not a part of the view state or the other way round |
| Cleared | A field that no viewer is sent |
| Descriptor | What a frame carries in place of data it leaves out. The data behind it is fetched by a request |

The tables of `pq` hold the state trees whole: a row for every entity that
is not pruned ([The write log](#the-write-log) lists the prune rules). The primary also holds a part
of the two trees in memory (`state.Trees`, built on `lib/statetree`, which
uses the tree of `lib/projection`): the view state, with a descriptor for
each list the tables hold more of. A frame is cut from this part by the
scope of its viewer. Number 3 of `StateTree` is reserved. A leaf is one
entity as its table row holds it. A path is a list of integers, and the tags
of each level are the enums of `api-contract/model/state_trees.proto`.

| Tree | Path | Leaf |
|---|---|---|
| core | `cluster / system_config` | `SystemConfig` |
| core | `cluster / nodes / <id>` and the same for `network_policies`, `space_domain_policies`, `node_access_policies`, `grant_templates`, `grants`, `nix_store_resets`, `keyslots`, `root_keys`, `user_invites`, `user_recoveries`, `node_invites`, `node_profiles`, `service_accounts`, `instance_sessions` | The entity |
| core | `cluster / acme / <group> / hostname` | The hostname of the group |
| core | `cluster / acme / <group> / attempts / <id>` | `AcmeIssuanceAttempt` |
| core | `spaces / <space> / space` | `Space` |
| core | `spaces / <space> / deployments / <id> / id` | The id of the deployment |
| core | `spaces / <space> / deployments / <id> / versions / <version>` | One version of the deployment, for each version of the view state |
| core | `spaces / <space> / deployments / <id> / versions_descriptor` | `ListDescriptor`: the number of versions the deployment has |
| core | `spaces / <space> / deployments / <id> / instances / <id>` | `Instance`, for each instance of the view state |
| core | `spaces / <space> / deployments / <id> / instances_descriptor` | `ListDescriptor`: the number of instances the deployment had |
| core | `spaces / <space> / secrets / <id> / id` and `.../versions / <version>`, and the same for `plain_values` and `assets` | The id, and one version of the value |
| core | `spaces / <space> / vault_directories / <id>` and `asset_directories / <id>` | The directory |
| core | `users / <id>` | `User` |
| reported | `spaces / <space> / deployments / <id> / instance_statuses / <instance> / instance_id` | The id of the instance, for each instance of the view state that has a status |
| reported | `spaces / <space> / deployments / <id> / instance_statuses / <instance> / versions / <version>` | `InstanceStatus`: the latest status of the instance, at the version it is |
| reported | `spaces / <space> / deployments / <id> / instance_statuses / <instance> / versions_descriptor` | `ListDescriptor`: the number of statuses the instance had, the latest included |
| reported | `node_observed_statuses / <node> / node_id`, `.../versions / <version>` and `.../versions_descriptor` | The same three for what the primary observed of a node: its id, its latest `NodeObservedStatus` and the number of statuses it had |
| reported | `node_reported_statuses / <node> / node_id`, `.../versions / <version>` and `.../versions_descriptor` | The same three for what a node stated of its reconciliation: its id, its latest `NodeReportedStatus` and the number of statuses it stated ([The statuses of a node](#the-statuses-of-a-node)) |
| reported | `log_chunks`, `deployment_metrics_chunks`, `node_metrics_chunks` | The chunk records. No viewer takes them |
| core | `sessions / <user> / user_id` | The id of the user |
| core | `sessions / <user> / agent_sessions / <id>` and `user_sessions / <id>` | The session |
| core | `sessions / <user> / agent_session_invites / <id>` (`[4, user, 4, id]`) | The agent session invite of the user, an `AgentSessionInviteWrapper` |
| core | `counts / <entity type>` | The counts of the type: how many entities of it were written, and how many versions of them, with a field for each class. One leaf for each entity type of the core stream, of a message that is specific to the type |
| reported | `counts / <entity type>` | The same for each entity type of the reported stream: the statuses and the chunk records |

- The group of an ACME hostname is keyed by the first 53 bits of the SHA-256
  of the hostname (`statetree.AcmeGroupKey`). The node projection tree uses
  64 bits. A browser reads a path element as a number and its decoder
  refuses one above 2^53, so every element of a path is at most 2^53 - 1.
- A leaf is an encoded `StateLeaf`: a oneof with one arm for each kind of
  leaf. An entity is in a wrapper, `{metadata, <entity>}`. A status or a
  chunk record is the leaf itself and carries no metadata.
- The metadata of a wrapper is a `WriteMetadata`: the block that last wrote
  the entity, its author and the version the write made. See
  [Write metadata](#write-metadata). A mutation of [the one write](#the-one-write)
  states `metadata.authorship.version` plus one. An endpoint that takes an
  `expected_block_seq` takes `metadata.acceptance.block_seq`.
- Every session names a user. Tag 5 of the core tree, which held the
  sessions with no user, is reserved.
- The version that deletes a deployment is a `DeploymentWrapper` with
  `metadata` and no `deployment`. See
  [Reading a deleted deployment](#reading-a-deleted-deployment).
- The view state of a deployment is its current version, every instance
  that is not final, and each version one of those instances pins. A final
  instance is not in the view state. The history of a deployment gives
  every instance it had (`PostV1DeploymentsHistory`), and the inspector of
  a stopped deployment reads its last instances from there. A deleted
  deployment is in the view state while an instance of it is, with the
  version that deleted it. A status is in the view state when it is the
  latest status of an instance of the view state, or of a node. Every
  entity of another kind that is not pruned is in the view state whole.
  The marks that hold this are described under
  [Nodes, deployments, and instances](#nodes-deployments-and-instances).
- A status is a version of the statuses of its instance or its node
  ([The version](#the-version)), and the tree holds it as a deployment
  holds a version: the element of an instance or a node has its id, a
  `versions` list and the descriptor of that list. The view state holds the
  latest version. The three tags of the element are `ReportedStatusTag`.
  A write of a status changes three paths of the element: the descriptor,
  the version before, which is removed, and the new version. The first
  status of an instance or a node adds the id in place of a removal. Tag 3
  of a reported deployment and tag 6 of the reported tree, which held a
  descriptor for each instance and each node, are reserved.
- A descriptor is a `ListDescriptor{count}`: the number of elements the
  list holds in the tables. It has a tag of its own in the element, beside
  the list (`versions_descriptor`, `instances_descriptor`). The versions of
  a status number from 1 with no gap and none is pruned, so the descriptor
  of a status list is the version of the latest status.
  `/v1/deployments/history` returns the
  versions, the instances and the statuses of a deployment
  ([Deployments](#deployments)). No endpoint returns the statuses a node
  had. The browser keeps the count of each descriptor, and no page reads
  one today.
- A count leaf is a message of the fields its entity type counts. `total`
  is how many were ever written: what the tree holds and what was pruned.
  Each other field is one class. An entity, or a version of one, is in at
  most one class, and `deleted` is the one where two apply. What the fields
  leave of the total is one more class that the leaf does not state. A
  reader computes it. The fields named `versions_` count the versions of
  the entities. The key of a count leaf is the number of its
  `CoreEntityType`.

  | Message | Entity types | Fields beside `total` and `pruned` | What is left of the total |
  |---|---|---|---|
  | `DeploymentCounts` | Deployment | `reconciling`, `deleted`, and `versions_total`, `versions_reconciling`, `versions_deleted`, `versions_pruned` | Of the versions: history |
  | `InstanceCounts` | Instance | `reconciling`, `finalised`, `deleted` | Nothing |
  | `NodeCounts` | Node | `reconciling`, `evicted` | Nothing |
  | `ValueCounts` | Secret, plain value, asset | `reconciling`, and `versions_total`, `versions_reconciling`, `versions_pruned` | Unreferenced |
  | `ReconcilingEntityCounts` | System config, the network, space domain and node access policies, space, store reset, grant, grant template | `reconciling` | Nothing. Of the grants: disabled. Of the grant templates: unused |
  | `EntityCounts` | Every other type of the core stream, and the chunk records | None | Held, with nothing reconciled against it |
  | `InstanceStatusCounts` | Status of an instance | `latest`, `finalised`, `deleted` | History |
  | `NodeStatusCounts` | Observed status of a node, reported status of a node (one count leaf each) | `latest` | History |

- A count is of the state tree, not of the view state: it counts every
  entity that is not pruned, in a frame or not, and what was pruned beside
  it. The classes are in [The write log](#the-write-log). The counts are at
  the root because an entity keeps its count when it leaves a branch: a
  deleted deployment has no element under its space, and its count is in
  the field `deleted`.
- What was pruned is state of its own, since the tree does not hold what
  it counts. The table `pruned_counts` holds it for each entity type: the
  entities, and the versions of them. The reducer adds to it in the
  transaction that removes the rows (`countDelete` and `pruneUnheld` in
  `pq`), and `RebuildFromLog` empties it and builds it again, so a
  restore fills it from the log, as the conversion of v0.0.641 did.
  `state.Trees` reads the table at a start and after a block that pruned.
- `state.Trees` holds the counts in memory (`state/tree_counts.go`). A
  start counts from the tables: `pq.DeploymentTallies` counts what each
  deployment holds with two queries, and the entities of every other type
  are counted as their leaves are put. The fold moves the counts with each
  block. A write to a deployment or an instance counts that deployment
  again (`pq.DeploymentTallies` with its id). A status of an instance of
  the view state adds one to its count with no query. A status of any
  other instance counts its deployment again. The count of the statuses of
  an instance is the version of its latest status, so no count reads the
  rows of the status history.
- The fold holds the pins of the value versions for the counts of a value
  and its versions: for each pinned version how many holders pin it, and
  for each holder what it pins. A holder is a deployment, by its versions
  that are reconciling, or the system config. A refresh of a deployment reads its
  pins from the rows it already holds and moves the ones that changed
  (`Trees.setPins`). It adds no query. A version that gains its first pin
  becomes reconciling, and one that loses its last becomes unreferenced.
  A value is reconciling while one of its versions is. Measured on a development machine: 13 µs
  for a refresh of a deployment with 20 references when every pin changes,
  and about 680 MB of heap for 500,000 deployments with 20 references each
  to 7.5 million distinct versions. The cost follows the deployments and
  their references. A status write does not touch it.
- `Trees.putCounts` writes the leaf of every
  type at the end of a fold, and a leaf that states what it stated is no
  change.
- The list of deployments of a space has no descriptor. A deleted
  deployment that has left the view state is in no frame, and
  `/v1/deployments/recently-deleted` lists it. A count there would have to
  be made for each viewer, since a viewer may be allowed one deployment of
  a space and not the others.
- The newest version of a value carries the last write of the value, so
  after a rename it states the block, the time and the author of the rename.
  An older version carries the write that made it.
- The trees take the mutations of an author at the close of its events
  (`Trees.apply`, called from `Block.endEvents`), after the reducer has
  marked the view state. A deployment and a value are read back
  from their rows with the counts of their descriptors, since the marks
  change rows that no mutation describes. The system config
  is read back from its row. Every other entity is written from its
  mutation and the metadata `b.Apply` returned for it: a status is the one
  its mutation states, at the version of that metadata, and the fold reads
  no table for it.
- An error in the fold stops the process (`Engine.fatal`), as a storage
  error does. The next start builds the trees from the tables
  (`Trees.seed`).
- `Engine.CheckProjection` also compares the trees with a set built from
  the tables, so `statetest.AssertBlockMatchesLog` covers them in tests.
- A reader holds the write mutex: it is inside a `state.Subscribe`
  callback or inside `Engine.View`.
- No hash of a tree is sent to a browser. A block frame holds the seal of
  its block, with the hash of the log of each stream, and a browser checks
  nothing against it.

A `BlockFrame` is `{block, core, reported, log_size_bytes}`. `block` is a
`BlockMeta`, the block the frame is at: `{block_seq, epoch, time, seal}`
([A block](#a-block)). `time` is the primary's clock at the block, and the
seal states the number of the last event of each stream at the block
(`seal.core.write_seq`, `seal.reported.write_seq`). The first block frame of
a connection states the last block on disk (`Engine.Head()`), a later one
the block of its commit (`Block.Meta()`), and a receipt the last block on
disk when it was read. `core` is a `CoreFrame` and `reported` a
`ReportedFrame`, each `{changes}`: the changes to its tree in the order they
apply. The two frames have the same fields today and are types of their
own. A block frame after the first holds a frame only for a tree
with a change. A `StateChange` is `{path, removed, leaf}`, and its tree is
that of the frame it is in. The JSON form of a frame states, beside the path
of a change, the `entity_type`, `entity_id` and `version` its path names
(`CoreFrame.MarshalJSON`, `ReportedFrame.MarshalJSON`). A removed path is gone with everything under it, and a
frame reports the highest path that is gone: when the last secret of a space
leaves, the frame removes the list of secrets of the space. A client
therefore removes by prefix and holds its leaves by path. A removed path has
left what the viewer is sent: the entity was pruned, it left the viewer's
scope, or it left the view state. The change does not say which.

Over JSON a change also carries `entity_type`, `entity_id` and `version`,
read from the path, and `leaf` is the decoded `StateLeaf`. The `version` of
a status is the version it is of the statuses of its instance or its node,
and its `entity_id` is the id of that instance or node. The binary form
has the path alone.

#### Scope

The scope of a viewer is what it may see of the state trees. The access
rules select entities, and an entity keeps its identity wherever a path
places it. The built form of a scope is derived from that selection: a list
of paths taken and a list of paths left out under them (`statetree.Scope`).
`viewscope.Compute` derives it from the rules, the node access policies and
the index of the trees. It is not stored. A scope applies to the view state
and to what is behind a descriptor alike: an endpoint that returns the
elements of a list checks the same rule as the path of the list.

| Paths | Taken when |
|---|---|
| `system_config`, `nix_store_resets`, `node_profiles` | `cluster:view` |
| `space_domain_policies` | `domain_policy:view` |
| `grant_templates` | Always |
| `grants`, `node_access_policies` | `access:view`. Without it, the path of each grant that selects the viewer |
| `users` | `user:view`. Without it, the viewer's own user. Only cluster admins see locked users |
| `user_invites`, `user_recoveries` | The viewer is a cluster admin |
| `node_invites` | `node:view` and `node:create`, the permissions that revoke an invite. A node invite holds the key of its link, so a viewer who may not make an invite is not sent one |
| `service_accounts / <id>` | `view` on that service account. An account holds it on itself ([auth.md](auth.md#service-accounts)). The list is taken whole by a viewer who may view every account |
| `instance_sessions` | Never. The session of an instance holds the hash of a secret, and no viewer takes it |
| `counts` of each tree | The viewer is a cluster admin. A count of every entity of a type says something about what another viewer may not see |
| `nodes`, `node_observed_statuses`, `node_reported_statuses` | `node:view`. Without it, each node that may run a space the viewer sees. Space 0 holds no deployment, so no node runs it |
| `spaces / <space> / space` | Any rule of the viewer reaches the space |
| The deployments of a space, in both trees | The viewer may view every deployment of the space. A deployment a deny names is left out. Without the list, the element of each deployment an allow names |
| The secrets, plain values or assets of a space | `view` on the kind in the space |
| `vault_directories` | `view` on secrets or plain values in the space |
| `asset_directories` | `view` on assets in the space |
| An ACME hostname group | A deployment the viewer holds has a current version with an ACME route for the hostname |
| A network policy | A peer of the policy is in a space the viewer sees, or no peer of it names a space or a live deployment that exists |
| The viewer's own sessions and agent session invites (`sessions / <viewer>`, the branch whole) | Always. An agent session takes the branch of its user. A cluster admin takes no branch of another user |
| `keyslots`, `root_keys`, the chunk records | Never |

- A locked user opens no stream: the stream routes are not open to it
  ([auth.md](auth.md#scope-layer)).
- A viewer allowed one deployment of a space it does not otherwise see
  receives the element of that deployment and the space leaf. The secrets,
  plain values and assets the deployment names are not in its scope: it
  reads their ids in the deployment and not their names.
- A leaf is cleared of what no viewer receives before it is sent
  (`statetree.Public`): `Secret.sealed`, `User.authentication`,
  `User.password_hash`, `AgentSession.token.hash` and
  `UserSession.token_hash`. A cleared field has no descriptor: no request
  returns it. An invite and a recovery are sent whole, with the key of
  their link ([auth.md](auth.md#link-keys)).
- A block that writes a grant, a grant template, a space, a node, a node
  access policy, a network policy, a deployment or a user can change
  a scope (`viewscope.MayRescope`). For such a block each connection
  computes its scope again and receives the difference in the frame of that
  block: a removal for each path it no longer takes, and the leaves of each
  path it gained (`Forest.Step`). No snapshot is sent for a change of scope.
- A deployment or a value that moves between spaces is a clone and a delete
  ([Clone](#clone)). A viewer of the destination alone receives the new
  element. A viewer of the source alone receives the removal. Neither learns
  the other id.

#### Mutation

A `Mutation` is one write to one entity. It has the shape of `Mutation` in
the data model (`datamodel/block/block.dm`): a header that names
the entity and the change, and a body that holds the entity. The one union is
the entity in the body (`CoreEntity`).

| Part | Fields |
|---|---|
| `header` (`MutationHeader`) | `entity_type`, `kind` (`MutationKind`: create, update, delete, clone), `entity_id`, `version`, `source_id` for a clone |
| `body` (`MutationBody`) | `payload`, the `CoreEntity`. Absent in a delete |

- `version` is the version the write makes: 1 in a create or a clone, and
  the one after the current version in an update or a delete. A write to the
  reported stream states 0. A writer leaves it 0 and the reducer counts it
  ([Write metadata](#write-metadata)). The log stores the header with the
  counted version, and the encoding of the header is under the stream hash
  ([The write log](#the-write-log)).
- A mutation carries no metadata. Who wrote it and when is in the header of
  its event. `b.Apply` returns each mutation with the metadata the entity
  holds after it, as an `apigen.Applied{Mutation, Metadata}`.
- The accessors read the fields: `Kind()`, `Type()`, `EntityID()`,
  `SourceID()`, `Entity()`. `Verb()` gives the kind as an `AuthzVerb`, with
  a clone as a create. The log stores the kind itself, in the `kind` column
  of the mutation tables.
- The field numbers follow the data model. Number 4 of a mutation was the
  author's signature and stays reserved: since 2026-12-03 the data model
  holds the signature on the write event (number 4 of `WriteEvent`), and it
  is not built. Number 3 of the mutation, number 2 of the body and number 4 of
  `MutationKind` are reserved in both. No entity is written as an append, so
  neither has that kind.
- The laws of the data model that relate two fields (a clone names a source,
  a delete has no payload) are not in the generated `Validate`. The store
  builds a mutation with `pq.Mutation.Wire()`, which gives a delete no
  payload and a source to a clone alone. The reducer refuses a clone with no
  source and a change with no payload. `apigen.CreateMutationOf`,
  `UpdateMutationOf`, `DeleteMutationOf` and `CloneMutationOf` build a
  mutation outside the store.
- A mutation is in the `WriteEvent` of its author, and the event is in the
  `StreamBlock` of its stream in a `Block` ([A block](#a-block)).
- No endpoint sends a `Mutation` or a `Block`.

#### Clone

A `clone` mutation is a create that names the entity it is made from: its
header has the kind `MUTATION_KIND_CLONE` and a `source_id`. The same write
deletes the source. A [space move](#space-moves) writes one, and nothing else
does.

- Every fold treats a clone as a create: the reducer, `RebuildFromLog`, the
  projection fold, the scheduler and the state trees. A fold asks only
  whether a mutation is a delete, and `Type()`, `EntityID()` and `Entity()`
  read a clone as they read a create. A clone makes version 1. `Verb()`
  returns `AUTHZ_VERB_CREATE` for a clone. No verb is added.
- `Mutation.SourceID()` returns the source and `ok = false` for a mutation
  that is not a clone.
- The source is in the mutation alone. No entity payload and no materialised
  row holds it.
- A writer builds a clone from the create it would have written:
  `pq.CloneMutation(create, sourceID)`, where `create` comes from a
  per-entity converter (`pq.DeploymentMutation`, `pq.SecretMutation`,
  `pq.PlainValueMutation`, `pq.AssetMutation`). The `Source` field of a
  `pq.Mutation` holds it.
- The reducer refuses a clone whose source is 0 or its own id. It does not
  check that the same write deletes the source.
- A mutation whose header states no kind has none: `Kind()` returns
  `MUTATION_KIND_UNSPECIFIED`. The reducer refuses it, and a reader of the
  log refuses a stored kind it does not know.
- A browser never receives `source_id`, because the source may be in a space
  the viewer cannot see. A frame states leaves and removed paths and has no
  field for it. This holds on the stream and in a receipt.

#### Write metadata

`WriteMetadata` is the one metadata of an entity. It states the write that
last wrote the entity. It is beside the entity and is not a field of it.

| Part | Fields |
|---|---|
| `acceptance` (`WriteAcceptance`), stated by the primary | `block_seq`, the block of the write. `write_seq`, the number of the event of the write in the stream of the entity. `time`, the time of that block: the primary's clock in epoch milliseconds, a copy of what the block states |
| `authorship` (`WriteAuthorship`), stated by the author | `author_kind` and `author`: the id of the user, the node, the invite, the recovery or the `RootKey`, and 0 for the root key of the genesis block. `session`, the session a user's write was made in. `version`. `time`, the author's clock |
| `created_time` | The time of the block of the first write of the entity |

The message is held in these places:

- A table. Every entity table has one `metadata` BLOB column that holds the
  encoded message (`pq/meta.go`). The reducer builds it from the block of
  the write, the header of its event and the row before the write.
  `pq.MetadataOf(ctx, type, id)` reads it.
- A state tree. The wrapper of every entity leaf carries it
  ([State trees](#state-trees)), and a browser receives it there.
- A `DeploymentRecord{deployment, metadata, deleted}`: one version of a
  deployment inside the primary and in `InstanceState.config` on the cluster
  protocol. `metadata` is field 3 and number 2 is reserved.
- A Go value beside a mutation or a row. `apigen.Applied{Mutation,
  Metadata}` is a mutation as the store applied it, with the metadata the
  entity holds after it. `apigen.EntityRow{Type, ID, Entity, Metadata,
  ValueVersion, Deleted}` is an entity as a table holds it, and is what
  `pq.Snapshot` returns. Neither is a message.

The write log holds no `WriteMetadata`. The log holds the header of each
event and the header of each mutation, and the reducer derives the message
from them. A rebuild of the tables from the log therefore gives each row the
metadata the write gave it.

- `authorship.time` equals `acceptance.time`: no author states a time of its
  own (`Author.Header`).
- `created_time` is kept from the row before the write. For a version of a
  deployment, a secret, a plain value or an asset it is the first write of
  the identity, so it is the same on every version. The data model's
  `WriteMetadata` has no `created_time`.
- The metadata of a delete is that of the write that deleted the entity.
- A status leaf carries no metadata to a browser. Its row holds one.

Payloads carry authored facts only. What the primary derives from the write
history is in the `WriteMetadata` and never in the payload. The old payload
fields (`created_time` and `author` on the values, nodes, policies,
instances, grants, and sessions, `version` on `Deployment`, `value_version`
on `Secret`, `PlainValue`, and `Asset`) are gone. Pins are authored
references and stay in the payload: `SecretRef{secret_id, version}`,
`PlainValueRef{plain_value_id, version}`, `AssetRef{asset_id, version}`, and
the instance's `deployment{deployment_id, version}`.

##### The version

`authorship.version` counts the writes of an entity. Version 1 is the
create. The rule is the same for every entity of both streams
(`reduction.reduce` in `pq/materialise.go`):

- A mutation whose header states version 0 is counted: 1 when the entity has
  no row, and the version of its row plus 1 otherwise. A write operation
  states 0 for every entity but a status (`pq.Mutation.Version`).
- A mutation whose header states a version keeps it. A converted log
  states the versions the old log held
  ([A log that a conversion wrote](#a-log-that-a-conversion-wrote)).
- The write of a status states its version
  (`pq.InstanceStatusMutation(version, st)`,
  `pq.NodeObservedStatusMutation(version, st)`,
  `pq.NodeReportedStatusMutation(version, st)`). The first status of an
  instance or of a node is a create at version 1, and each later status is
  an update. `Queries.NextInstanceStatus` and
  `Queries.NextNodeObservedStatus` build the write that states the version
  after the latest status, and every operation of the primary that writes a
  status uses them.
- A delete is counted like an update, so its header states the version after
  the last one.
- The header is stored with the version, so the version is inside the stream
  hash.

The version is the token of [the one write](#the-one-write): a mutation
states the version it makes, and it is accepted when the entity is at the
version before. An endpoint with a request of its own names the block that
last wrote the entity, as `expected_block_seq`, and the primary compares it
with `metadata.acceptance.block_seq`.

A deployment has one counter, this version, which goes up on every write of
it. The rows of `deployment_versions` are keyed by it and an instance pins
it. `PreparerStatus.deployment_spec_version` and
`RunnerStatus.deployment_spec_version` (field 1 of each) are removed and
their numbers and names are reserved, with the second counter they named,
which went up only when the spec changed: a status belongs to an instance,
and the instance pins the version. A payload logged or cached before the removal still carries
these fields. Every decoder keeps them as unknown fields, and no logged
payload is rewritten.

##### The value version

A secret, a plain value and an asset have a second number, the value
version. It numbers the contents of the value.

- The reducer gives a write the current value version when its contents
  equal the row of that version, and the next one otherwise
  (`nextValueVersion`). A new value is version 1.
- A rename writes the identity and the same contents. `authorship.version`
  goes up and the value version does not.
- It is the `value_version` column of the identity row and of each version
  row, the last element of the path of a version leaf, and
  `EntityRow.ValueVersion`. It is not a field of `WriteMetadata`.
- A pin names a value version.
- The identity row holds the metadata of the last write of the value. A
  version row holds the metadata of the write that made the version. In a
  snapshot and in a tree the newest version carries the metadata of the
  identity, so after a rename it states the block, the time and the author
  of the rename. An older version carries the metadata of its version row.
  A deployment version carries the metadata of its own write.

The fold oracle in the `state` tests holds the snapshot of the live tables
equal, metadata included, to the snapshot of tables rebuilt from the log
(`statetest.AssertRebuildReproducesSnapshot`).

#### Write responses

Every write endpoint that returns an entity returns a `BlockFrame` with a core frame and no reported frame, called a
receipt: the one write, in every operation group, where it is the `receipt`
of a `WriteReply` ([The reply of a write](#the-reply-of-a-write)); secret
create, set, generate, rename and move; invite and recovery
revoke, user approve and the account rename.

- A receipt is read from the trees after the block of the write is on disk
  (`Handler.written(ctx, type, id)`, and `Handler.writtenAll` for the one
  write). It states the leaves the trees hold for the entity the call
  addressed, or for every entity the one write touched, at the block the
  trees are at.
- A deployment or a value is stated whole: a removal of its element, then
  every leaf under it. For a value with one version that is three changes:
  the removal, the id leaf and the version leaf.
- A receipt is cut to the scope of the caller, as the stream is. A caller
  who may not view what it wrote receives a frame with no change. After a
  move to a space the caller cannot view, the receipt is the removal alone.
- `Handler.writtenToWriter` skips the scope. The account rename returns the user’s own leaf.
- A write of an endpoint with a request of its own that changes nothing
  returns the entity as it is, at the last block, and writes no block. The
  one write refuses it.
- A client reads the new id from the path, the version from
  `metadata.authorship.version`, and the token for its next
  `expected_block_seq` from `metadata.acceptance.block_seq`. Over JSON the
  id and the version are also in `entity_id` and `version` of the change.
- The browser does not fold a receipt into its tree. The block may hold
  further writes (the instances the scheduler wrote, the deployments a
  secret set rolled) that the stream alone delivers in order. The frontend
  reads a receipt with `written(frame, type)` in `state/tree.js`.

These read endpoints are removed, because the stream states what they
returned: `/v1/cluster-settings/get`, `/v1/agent-sessions/list`,
`/v1/user-sessions/list`, `/v1/access/grant-templates/list`,
`/v1/access/grants/list`, `/v1/deployments/get`,
`/v1/nodes/enrollments/list`, `/v1/secrets/status`,
`/v1/vault-directories/list` and `/v1/asset-directories/list`. The secrets
status is the `secrets_status` sidecar. `/v1/nodes/enrollments/info`, which
gave the fingerprint of the enrollment listener, went with the listener. An agent that waited on
`/v1/deployments/get` reads `/v1/global/events` again.

`NodeEvent`, `SecretEvent`, `AssetEvent`, `NetworkPolicyEvent` and
`InstanceEvent` are not messages. The backend keeps them as row views
(`pq.NodeEvent` and siblings, with `pq.PlainValueEvent` and
`pq.AuthzGrantRow`), a `WriteMetadata` and a payload, that never cross the
wire. A browser
receives a `DeploymentWrapper` and never a `DeploymentRecord`.

#### The one write

`POST /v1/write` is the write of most entities. A `WriteRequest` holds an
operation group and mutations. A mutation is a header `{entity_type, kind,
entity_id, version}` and a body whose payload is the entity whole, as the
write leaves it (`CoreEntity`). There is no partial write.

##### The reply of a write

A write that reached the handler is answered with the status 200 and a
`WriteReply`, which is a receipt or a refusal:

| `result` | Holds |
|---|---|
| `receipt` | The `BlockFrame` of the write ([Write responses](#write-responses)) |
| `refused` | An `OperationError`: why the write was refused, as one class |

- Another status means that the request did not reach the write, or that
  the primary failed. The route policy refused the caller, the body is
  larger than 20 MB, the body does not decode as a `WriteRequest`, or the
  primary answered a 5xx. The mux answers each as it does for every
  endpoint. A protobuf body that does not decode is a 500 there, and a
  JSON body that does not parse is a 400.
- The rpc states `cp.go_unvalidated`, an option of `cleanproto`: the mux
  decodes the `WriteRequest` and hands it to `Handler.PostV1Write` without
  the generated validation, which it runs on the request of every other
  rpc. The generated clients send a write without validating it.
- No count bounds the mutations of a write. The size of the body does.
- A refused write is logged at the info level, as a 4xx is.

An `OperationError` is of one class:

| Class | Means | Holds |
|---|---|---|
| `Malformed` | The request is not an operation | A reason, and the position and the paths of each mutation at fault |
| `GroupRejection` | It is not an operation its group allows | The group, one rule of it, the positions of the mutations at fault and the entities the rule names |
| `AccessRejection` | The author does not hold a permission, or an entity the write names does not exist | An item for each: the position of the mutation, the paths, the verb and the kind |
| `Stale` | An entity is not at the version before the one stated | The positions of the mutations |
| `LawViolations` | The write breaks a law | For each mutation, its violations: the identity of the law as numbers (`LawIdentity`) and the paths. `truncated` says that the list is not every law the write breaks |

- An `AccessRejection` does not say which of the two it is. A reference to
  an entity that does not exist, a write to one, and a permission the
  author lacks are the same class, so a refusal does not tell an author
  whether an entity it cannot see exists.
- A path is the place of a value in the entity of its mutation, as steps
  of field tags, list positions, map keys and alternatives of a union
  (`Path`, `apigen.At`). The tags are those of the data model.
- A refusal holds no text. The browser names a law from the table that
  `datamodel/laws_generate.sh` writes (`lib/lawTable.js`), and states a
  sentence for each reason and each rule (`lib/writeRefusal.js`).

The reasons of a `Malformed` (`MalformedReason`):

| Reason | The write |
|---|---|
| `GROUP_UNKNOWN` | States no operation group that the primary takes |
| `NO_MUTATIONS` | Holds no mutation |
| `HEADER` | Holds a header that does not fit its kind: a delete with a body, a create with an id or a version other than 1, another kind with no id or no version |
| `BODY` | Holds a body that does not decode, or that is of another type or id than its header |
| `ENTITY_TWICE` | Names an entity twice |
| `VALUE_TYPE` | Holds a value that is not of its type: a union with no alternative, an enum value that is not a case |

The rules of a group (`GroupRule`). A number is the identity of a rule,
and the numbers are not reused across groups:

| Rule | Group | The rule |
|---|---|---|
| 1 `NOT_WRITABLE` | Entity writes | The group takes the entity type and the kind of each mutation |
| 2 `BUILTIN_STATED` | Entity writes | A create states no built-in |
| 3 `VOLUME_ID_STATED` | Entity writes | A create of a deployment states no volume id |
| 4 `UNCHANGED` | Entity writes | An update changes the entity |
| 5 `ASSET_CONTENT_NOT_STORED` | Entity writes | The content store holds the content an asset names: a row of its `storage_key` with its `sha256` and its `size_bytes`. It is checked for a create, and for an update that names other content |
| 6 `NODE_FIELDS_FIXED` | Entity writes | An update of a node changes its name, its status, its software and its profile alone, and an accept also the time the node was enrolled. The software and the profile change on a member that is not evicted, and in an accept |
| 7 `NODE_STATUS_CHANGE` | Entity writes | An update moves the status of a node from a member status to normal, draining or evicted, or answers a request for enrolment: an accept from requested to normal that states the time of the enrolment, a reject from requested to cancelled. The status of the primary's node does not change |
| 8 `DEPLOYMENT_NOT_STOPPED` | Entity writes | A deployment is deleted once it is stopped, or while its node has no connection |
| 9 `NODE_INVITE_FORM` | Entity writes | A node invite is created in the form of a new invite: a token hash of 32 bytes, no use, no revocation, a limit of at least 1 when it states one, and a label with no space around it |
| 10 `NODE_HAS_DEPLOYMENTS` | Entity writes | A node is evicted once no deployment is placed on it, in the state the write leaves. The rejection names those deployments in `entities` |
| 12 `AGENT_SESSION_INVITE_FORM` | Entity writes | An agent session invite is created in the form of a new invite: a token hash of 32 bytes, no use, no revocation, and a label with no space around it |
| 11 `NODE_SOFTWARE` | Entity writes | A member that is not evicted states its software, and a node that waits for an accept or was rejected states none. A write that states a release of another version than the node held, or where it held none, states its hash |
| 20 `MOVE_SHAPE` | Every move | The mutations are a clone with a source, the updates of the referrers and the delete of the source |
| 21 `MOVE_SAME_SPACE` | Every move | The destination is not the space of the source |
| 22 `MOVE_REFERRERS_DIFFER` | Every move | The referrers stated are the referrers the state holds. The rejection names them |
| 23 `MOVE_MUTATIONS_DIFFER` | Every move | The mutations stated are the mutations the move derives |
| 24 `MOVE_TO_SYSTEM_SPACE` | Deployment move | The destination is not space 0 |
| 26 `MOVE_NOT_STOPPED` | Deployment move | The deployment is stopped and each instance of it has reported stopped |
| 27 `MOVE_REFERRER_PINS_OLD_VERSION` | Secret move, plain value move, asset move | Every deployment that pins the value pins its current version. The rejection names the others |
| 28 `MOVE_NAMED_BY_SETTINGS` | Secret move, plain value move | A value that a cluster setting names stays in the default space |
| 29 `MOVE_CONTENT_NOT_LOCAL` | Asset move | The store of this machine holds the content of the asset |
| 30 `MOVE_SECRET_OF_SYSTEM_SPACE` | Secret move | A secret of space 0 stays in space 0 |
| 42 `SETTINGS_LARGE_ASSETS_NOT_LOCAL` | Entity writes | The large asset storage changes only while every large asset is local |
| 43 `SECRETS_LOCKED` | Entity writes, ACME attempt certificate, Secret value, Secret move | The secrets are unlocked for a write that reads one or seals one |
| 44 `SETTINGS_WEB_CERTIFICATE` | Entity writes | The certificate of the web listener parses |
| 45 `SETTINGS_LISTENERS` | Entity writes | The listeners the settings name can be bound |
| 60 `STATUS_VERSIONS_NOT_IN_ORDER` | Instance statuses | The versions a write states of the status of one instance are each the one after the version before it in the write |
| 70 `ACME_FAILURE_SHAPE` | ACME attempt failure | The write is one update of an ACME issuance attempt to the state failed |
| 71 `ACME_FAILURE_CHANGES_MORE` | ACME attempt failure | The update changes the state and the failure of the attempt alone |
| 80 `ACME_REPORT_SHAPE` | ACME attempt report | The write is one update of an ACME issuance attempt |
| 81 `ACME_REPORT_CHANGES_MORE` | ACME attempt report | The update is one report of the node on the attempt as the state holds it, and changes nothing else |
| 82 `ACME_REPORT_RETRY_TOO_LATE` | ACME attempt report | The retry time of a failure is not later than the deadline of the attempt and the delay of its number |
| 90 `ACME_CERTIFICATE_SHAPE` | ACME attempt certificate | The write is a create or an update of a secret that states a value and no sealed value, and then an update of an ACME issuance attempt to the state issued |
| 91 `ACME_CERTIFICATE_CHANGES_MORE` | ACME attempt certificate | The secret is the internal secret of the hostname of the attempt, created when the state holds none and updated otherwise. The attempt changes its state and its certificate alone, and the certificate names that secret at the version the write makes |
| 92 `ACME_CERTIFICATE_INVALID` | ACME attempt certificate | The value is a certificate chain and its key, the leaf is of the hostname of the attempt, and the attempt states the validity of the leaf |
| 100 `NODE_ENROLLMENT_SHAPE` | Node enrolment request | The write is one create of a node |
| 101 `NODE_ENROLLMENT_FORM` | Node enrolment request | The node is a request for enrolment in its normal form, which states the software the machine runs, no software wanted and no profile |
| 102 `NODE_ENROLLMENT_INVITE_CLOSED` | Node enrolment request | The invite is not revoked, has not expired and has made fewer nodes than it may |
| 103 `NODE_ENROLLMENT_UNDERLAY_FAMILY` | Node enrolment request | The underlay address is of the address family of the members of the cluster |
| 110 `SECRET_VALUE_SHAPE` | Secret value | The write is a create or an update of one secret that states a value and no sealed value, and then updates of deployments alone. A create is followed by none |
| 120 `SECRET_PLACEMENT_SHAPE` | Secret placement | Every mutation of the write is an update of a secret that states no value and no sealed value |
| 130 `VIEWED_UPDATES_SHAPE` | Viewed updates | Every mutation of the write is an update of a user, a user invite, a user recovery, a node invite, a user session, an agent session or an agent session invite that states none of the fields no viewer receives |
| 131 `VIEWED_UPDATE_CHANGES_MORE` | Viewed updates | Each update is the one change its type takes, and changes nothing else |
| 132 `VIEWED_UPDATE_FORM` | Viewed updates | A user states a name with no space around it, and a session states its times in whole seconds |
| 133 `AGENT_SESSION_REQUEST_EXPIRED` | Viewed updates | The request of an agent is approved within 10 minutes of its create |
| 140 `USER_APPROVAL_SHAPE` | User approval | The write is the update of one user that states none of the fields no viewer receives, and then creates of grants alone |
| 141 `USER_APPROVAL_CHANGES_MORE` | User approval | The update makes a locked user active, or a user who was not approved rejected, and changes nothing else. Each grant selects that user alone, and a user in recovery and a rejected user are given no grant |
| 150 `NODE_REPORT_SHAPE` | Node report | The write is one update of a node |
| 151 `NODE_REPORT_CHANGES_MORE` | Node report | The update changes the underlay address, the WireGuard public key, the host addresses, the architecture, the capacity and the release of the agent of the node, and nothing else |
| 152 `NODE_REPORT_FORM` | Node report | The node states an underlay address that is not an IPv4 address mapped into IPv6, a WireGuard public key in its canonical form, its host addresses in canonical form, its architecture, its capacity and the release of its agent |
| 153 `NODE_REPORT_UNDERLAY_FAMILY` | Node report | The underlay address is of the address family of the other members |
| 160 `NODE_STATUS_SHAPE` | Node status | The write is one create or one update of a `NodeReportedStatus` |
| 161 `NODE_STATUS_FORM` | Node status | The failures are in the order of their parts with no part twice, and the missing accounts are in order with none twice |
| 170 `INSTANCE_SESSION_SHAPE` | Instance session | The write is one create of an `InstanceSession` |
| 171 `INSTANCE_SESSION_ACCOUNT` | Instance session | The session states the node of its author and the service account its instance runs as |
| 180 `AGENT_SESSION_REQUEST_SHAPE` | Agent session request | The write is one create of an `AgentSession` |
| 181 `AGENT_SESSION_REQUEST_FORM` | Agent session request | The session is a request in its normal form: the status pending, a session id, an approval code, no approval time and no token, the invite that authors the write, and the user of that invite |
| 182 `AGENT_SESSION_REQUEST_INVITE_CLOSED` | Agent session request | The invite is open at the time of the block: not revoked, before its expiry, and with `uses` below `max_uses` |
| 183 `AGENT_SESSION_REQUEST_PENDING` | Agent session request | No other request of the user waits for an approval. A request older than 10 minutes does not count |

The rules from 42 are rules of a write of the cluster settings that read
what is outside the state. The caller of the engine checks them before it
submits the write ([Admission](#admission)). No other write is checked
against anything but the state
([Checks beside a write](#checks-beside-a-write)).

A write is answered by the first of these checks that refuses it:

| Order | Class | Checked | What the refusal holds |
|---|---|---|---|
| | `GroupRejection`, rules 42 to 45 | By the caller, before `Submit`, for an update of the cluster settings that validates and that the author may make | The first rule that refuses |
| 1 | `Malformed` | In `Submit`, before the queue | Every mutation at fault for the first reason found |
| 2 | `GroupRejection`, rule 1 | In `Submit`, before the queue | Every mutation the group does not take |
| 3 | `LawViolations` of the value level | In `Submit`, before the queue | Every value law that every mutation breaks. Not truncated |
| 4 | `AccessRejection` | In the operation of the engine | Every item the phase found |
| 5 | `Stale` | In the operation | Every stale mutation the phase found |
| 6 | `GroupRejection` of a rule that reads the state | In the operation | The first rule, with every refusal of it |
| 7 | `LawViolations` of the instance, entity and global levels | In the operation | The laws the pathway found before it stopped. Truncated |

In the code a rule returns a typed error of `apigen/refusal_ext.go`:

| Class | Error | Made by |
|---|---|---|
| `Malformed` | `*apigen.MalformedError` | `apigen.NotAnOperation(reason, cause)` |
| `GroupRejection` | `*apigen.GroupError` | `apigen.AgainstGroup(rule, cause)` |
| `AccessRejection` | `*apigen.AccessError` | `apigen.NoAccess(verb, kind, cause, at...)` |
| `Stale` | The sentinel `state.ErrVersion` | |
| `LawViolations` | `*apigen.LawError` | `apigen.Breaks(law, cause, at...)` |

- The cause of a typed error is the error the rule returned before the
  classes: a sentinel of its package or an `ApiErr`. `errors.Is` and
  `errors.As` find it through the typed error.
- `OperationError.Rejection()` builds the message. A pathway may hold
  refusals of several classes when it stops, and the message is of the
  first class in the order malformed, access, stale, group, law, with
  every refusal of that class. `Complete` of the error says that its laws
  are every law of their level that the write breaks.
- A refusal that no rule gave a class is answered as the API error it was
  before the classes (`Handler.writeErr`, over `mapWriteErr` and
  `moveErr`). `OperationError.Unclassed()` lists such refusals, and the
  tests of the handler package fail when a write of a test gets one.
  [one-write-endpoint.md](../future-work/one-write-endpoint.md) lists the
  refusals known to have no class.

##### Laws

A law is a rule that every valid state, or every valid change of state,
satisfies. The data model (`datamodel/`) states the laws of the entities,
in the language of `../e2edesign`, whose `docs/laws.md` defines them. This
project uses the four levels of that definition since 2026-12-06. The level
of a law says what the law reads, and so what must be at hand to check it:

| Level | The law reads | It can be checked with | Examples |
|---|---|---|---|
| `value` | The value it is declared on, and nothing else | The request alone, before any state is read | A port between 1 and 65535, a name that is not empty, port forwarding in virtual mode alone |
| `instance` | One entity, before and after the write | The stored entity and the written one | A field that is fixed after the create, a built-in that is not deleted, a counter that only grows |
| `entity` | Other entities of the same type | The entities of that type, or an index of them | A name that is unique, a directory whose parent is in its space |
| `global` | Entities of another type | The state across types | A reference to an entity that exists, a placement on a member node, the access policy |

- **The order.** Each level reads what the level before it reads, and
  something more. A law is at the lowest level that covers what it reads.
  The tool infers the level from the reads and refuses a law that is
  declared at another level.
- **What a level tells a caller.** A value or an instance violation means
  the request is wrong, and the same request fails again. An entity or a
  global violation means the request conflicts with the state.
- **The identity** of a law is
  `<module>.<level>.<Owner>@<owner tag>.<law tag>`, as in
  `core.value.Port@S1.1` and `core.entity.Space@R8.1`. The owner is what
  declares the law, and its tag is a letter for its kind and a number: `R`
  a root (an entity type; the number is its `CoreEntityType`), `C` a child
  type, `S` a scalar, `E` an enum, `G` a law group, `M` a materialised
  type. The numbers are the identity and the names are labels.
  `datamodel/model.root` numbers the modules, and `core` is 2.
- **A scalar** names a primitive with the value laws of every use of it
  (`datamodel/entities/core/scalars.dm`: `Port`, `PositiveU32`, `PositiveU64`,
  `SpaceNumber`, `SingletonId`, `Name`, `FileName`, `Hostname`,
  `NonEmptyString`, `NonEmptyBytes`, `Label`, `Identifier`, `EnvKey`,
  `ContainerPath`, `HostPath`, `IssuedName`, `DomainPattern`).
- **A prose law** states in words a rule that the language cannot state:
  a clean path, a list in order, a walk of parents, a rule that names
  space 0. It has a level and an identity as any other law, and the tool
  checks nothing of it.
- **Built-in laws** are not written. A key is unique
  (`entity.<Root>.key`) and never changes (`instance.<Root>.key`), a
  reference names an entity that exists (`global.<Owner>.<field>.exists`,
  or `entity.` when a root refers to itself), and an enum with a
  `transitions` block moves along its edges alone.
- **The permissions of an author** are of the global level: they read the
  grants. The data model states no law for them.
- `e2e laws datamodel` lists every law with its identity. The `core`
  module states 267 laws (139 value, 61 instance, 38 entity, 29 global), 78
  of them as prose, and its keys, references and transitions imply 106 more.

`apigen` holds the identity of each law of the `core` and `reported`
modules as a constant (`apigen.Law`, a comparable value; `LawPortInRange`
is `core.value.Port@S1.1`). `datamodel/laws_generate.sh` writes them into
`apigen/law_table_ext.go` from the listing of `e2e laws`, so the script
runs after a law is added. The script also writes
`frontend/src/lib/lawTable.js`, the table by which the browser names the
law of a refusal. `apigen/law_ext.go` is written by hand: the identity as
text, a place in an entity built a step at a time (`At`), and a collector
of violations. The messages of a refused write (`Violation`, `Path`,
`OperationError` with its five classes, the rules of a group) are in
`api-contract/model_write_operations.proto` and in
`datamodel/wire/write.dm`.

No rule is generated from the data model. Each is written by hand:

- **The value laws** are in `apigen` (`value_laws_ext.go`,
  `value_laws_access_ext.go`, `value_laws_deployment_ext.go`).
  `CoreEntity.CheckValue()` returns a `ValueCheck`: every value law the
  entity breaks, with the place of each (`Laws`), and every place whose
  value is not of its type (`NotOfType`). It covers the types the group
  of entity writes takes a body of: a space, the two directory types, a
  plain value, an asset, a node, a deployment, a grant, a grant template,
  the three policy types and the system config.
- **The references** of an entity are in `apigen/references_ext.go`.
  `CoreEntity.References()` states each reference the entity holds: the
  type and the id of the entity it names, the `exists` law of the
  reference and its place. `Deployment.Pins()` and `SystemConfig.Pins()`
  state the value versions an entity pins. The reference index and the
  path of a refused reference come from this one walk.
- **A rule of another level** returns the identity of its law with
  `apigen.Breaks` ([The reply of a write](#the-reply-of-a-write)).

The levels are checked in these places:

| Level | Checked | By |
|---|---|---|
| `value` | In `Submit`, on the goroutine of the caller, before the queue | `CoreEntity.CheckValue`, called by `Engine.shape` |
| `instance` | In the operation of the engine | `laws.Change` (`lib/laws/local.go`) |
| `entity`, `global` | In the operation of the engine | `Type.Authorize`, `Type.Normal` and `Type.Context` of a `state.Type`, and the laws of `state/write_laws.go` over the law indexes |

What is not built:

- The generated `Validate` of `apigen` is still written from the
  annotations of the proto files, and the mux runs it for every other
  endpoint. The one write does not run it.
- `laws.Shape` and `deployrules.CheckShape` hold the value rules as they
  were before `CheckValue`. No write calls them. Tests compare them with
  `CheckValue`.
- An `AuthzEntityRef` has no `exists` law in the data model. A grant or a
  template that names a deployment by an id no deployment has is
  accepted. The id 0 is refused as access.
- The data model is the target design, and it states laws for entities
  the one write does not take.
- Only the pathways of `Submit` check laws and answer with the classes.
  Every other writer holds its rules in its own operation
  ([The queue](#the-queue)), and its endpoint answers with an `ApiErr`.

##### Operation groups

An operation group is two things: a definition of the combinations of
mutations a write may hold, and the one pathway that runs such a write.

- A write states its group in `operation_group_id` (`OperationGroup`). The
  field is required. A write that states 0 or a number the primary does not
  take is refused as `Malformed`, with the reason `GROUP_UNKNOWN`.
- `Engine.Submit` dispatches on the group, with a switch in its body
  ([Submit](#submit)). A pathway is a method of the engine.
- A pathway checks that the mutations are a combination its group allows,
  checks the permissions of the author, and checks what its mutations can
  break. Two pathways need not check the same things.
- `Handler.write` dispatches on the group too, for what a group needs
  beside the state: the admission of a write of the cluster settings
  ([Admission](#admission)), and the asset operation lock around a write of
  entities that states an asset or the cluster settings
  (`Handler.runWrite`).
- The event of a write holds the group in its header
  (`EventHeader.operation_group_id`, the column `operation_group` of the
  events tables), so the group is inside the stream hash
  ([The write log](#the-write-log)). `b.Group` sets it before the first
  mutation of the operation. An event of a write that states no group holds
  0: a write of another endpoint, a write the primary authors, and every
  event written before groups.

| Group | Number | The mutations it allows | Pathway |
|---|---|---|---|
| Entity writes | 1 | One or more mutations. Each is a create, an update or a delete of a type and kind of the table below, and each names another entity | `Engine.entityWrites` (`state/write_entities.go`) |
| Deployment move | 2 | A clone of a `Deployment`, then an update of each deployment and each network policy that names the source, then the delete of the source | `Engine.deploymentMove` (`state/move_deployment.go`) |
| Plain value move | 3 | A clone of a `PlainValue`, then an update of each deployment that pins the source, then the delete of the source | `Engine.valueMove` (`state/move_value.go`) |
| Asset move | 4 | A clone of an `Asset`, then an update of each deployment that pins or mounts the source, then the delete of the source | `Engine.valueMove` |
| Instance statuses | 5 | One or more versions of the status of instances: a create of an `InstanceStatus` for version 1 and an update for a later version, those of one instance in order of version | `Engine.instanceStatuses` (`state/write_statuses.go`) |
| ACME attempt failure | 6 | One update of an `AcmeIssuanceAttempt` that states the attempt as the state holds it, with the state failed and a failure | `Engine.acmeAttemptFailure` (`state/write_acme.go`) |
| ACME attempt report | 7 | One update of an `AcmeIssuanceAttempt` that states the attempt as the state holds it, with one report of the node: its challenge, the ready entry of the node, or its failure | `Engine.acmeAttemptReport` (`state/write_acme.go`) |
| ACME attempt certificate | 8 | A create or an update of the internal `Secret` of a hostname, which states its value, and an update of the `AcmeIssuanceAttempt` of that hostname to the state issued, which names the secret | `Engine.acmeAttemptCertificate` (`state/write_acme.go`) |
| Node enrolment request | 9 | One create of a `Node` in the status enrolment requested, in the normal form of a request | `Engine.nodeEnrollmentRequest` (`state/write_enrollment.go`) |
| Secret value | 10 | A create or an update of one `Secret`, which states its value, and after an update any number of updates of a `Deployment` | `Engine.secretValue` (`state/write_secrets.go`) |
| Secret placement | 11 | One or more updates of a `Secret`, each stating no value | `Engine.secretPlacement` (`state/write_secrets.go`) |
| Secret move | 12 | A clone of a `Secret`, which states no value, then an update of each deployment that pins the source, then the delete of the source | `Engine.valueMove` |
| Viewed updates | 13 | One or more updates of a `User`, a `UserInvite`, a `UserRecovery`, a `NodeInvite`, a `UserSession`, an `AgentSession` or an `AgentSessionInvite`, each stated without the fields no viewer receives | `Engine.viewedUpdates` (`state/write_viewed.go`) |
| User approval | 14 | An update of one `User`, stated without the fields no viewer receives, then any number of creates of an `AuthzGrant`. The update is an approval or a rejection, and a rejection states no grant | `Engine.userApproval` (`state/write_viewed.go`) |
| Node report | 15 | One update of the `Node` of the author that changes what the node reads of itself alone | `Engine.nodeReport` (`state/write_report.go`) |
| Node status | 16 | One version of the `NodeReportedStatus` of the author: a create at version 1 or an update at the version after the one the state holds | `Engine.nodeStatus` (`state/write_node_status.go`) |
| Instance session | 17 | One create of an `InstanceSession` for an instance the author runs | `Engine.instanceSession` (`state/write_instance_session.go`) |
| Agent session request | 18 | One create of an `AgentSession` in the status pending, in the normal form of a request | `Engine.agentSessionRequest` (`state/write_agent_sessions.go`) |

The four move groups are in [Space moves](#space-moves). The group of
instance statuses, the group of the reports of an ACME attempt, the group
of the report of a node and the group of the status of a node are the
writes of a node, which states them
over the cluster session and not over `POST /v1/write`
([Status reports](#status-reports),
[The reports of an ACME attempt](#the-reports-of-an-acme-attempt),
[The report of a node](#the-report-of-a-node),
[The statuses of a node](#the-statuses-of-a-node)). The group
of the enrolment request is the write of a machine that is not a node yet,
which states it on a route of its own with the token of a node invite
([The request of a node for enrolment](#the-request-of-a-node-for-enrolment)).
The group of the request for an agent session is the write of an agent that
holds no session yet, which the primary builds from the token of an agent
session invite
([The request of an agent for a session](#the-request-of-an-agent-for-a-session)).

The group of the failure of an ACME attempt is the write of the primary
that closes an open attempt on its own decision (`acmeissue.Fail`, which
the issuance manager calls): the attempt ran past its deadline, or the
routes of its hostname state another method. The primary's node alone
writes it. The pathway checks, in the operation and in this order:

| Check | Refusal |
|---|---|
| The author is the primary's node | `AccessRejection` with no item |
| The state holds the attempt | `AccessRejection` naming the mutation |
| The version the write states is the one after the version the state holds | `Stale` |
| The attempt the state holds is open | `LawViolations`, the transitions of `AcmeIssuanceState` |
| The stated attempt is the held attempt with the state failed and the failure | `GroupRejection`, rule 71 |

The manager reads the attempts outside the engine and decides on what it
read. A node that writes the attempt after that read (a posted challenge, a
ready report, a certificate, its own failure) leaves it at
another version, so the failure of the manager is refused as stale and
changes nothing. The manager then asks for a pass at once, which reads the
attempt again: its deadline counts from the write of the node, and a closed
attempt is not failed. The failure an initiator states of its own attempt
is a write of the group of reports.

###### The reports of an ACME attempt

A node writes an `AcmeIssuanceAttempt` that names it. A report is one
update of the whole attempt, in the group of reports (7), with the node as
its author. The node reads the attempt and its version from its projection
(`NodeAcmeAttempt`, the leaf of the `acme` branch), changes it, and states
it at the next version (`acmenode.Node.report`):

| Report | Who states it | The attempt the state holds | What the update changes |
|---|---|---|---|
| The challenge | The initiator | `Requested` | The state `ChallengePosted` and the challenge |
| The ready entry | An answering node | `ChallengePosted`, with no entry of the node | One entry of `ready_reports`, appended, that names the node. The node states its time |
| The failure | The initiator | Open | The state `Failed` and the failure, with the reason and the retry time |

A node states the write over its session, as it states its statuses: a
`NodeWrite`, which the session of the primary submits with the node as its
author and answers with a `NodeWriteReply` (`Session.handleWrite`, see
[Status reports](#status-reports)). The session takes a write of any group,
and the engine decides what the node may write. A node with no session
states no report.

`Submit` checks the shape on the goroutine of the caller: one update of an
attempt, else rule 80, and the value laws of the attempt it states
(`AcmeIssuanceAttempt.checkValue` in `apigen`: the challenge of a posted
attempt, a token and a key authorisation that are not empty, the failure of
a failed attempt, no certificate before `Issued`). The pathway then checks,
in the operation and in this order:

| Check | Refusal |
|---|---|
| The author is a node | `AccessRejection` with no item |
| The state holds the attempt, and the node is one of its answering nodes | `AccessRejection` naming the mutation |
| The node is the initiator, for any write but a ready entry on an attempt in `ChallengePosted` | `AccessRejection` naming the mutation |
| The version the write states is the one after the version the state holds | `Stale` |
| The attempt the state holds is open, and its state goes to the stated state | `LawViolations`, the transitions of `AcmeIssuanceState` |
| The retry time of a failure is not later than the last write of the attempt, plus the deadline (5 minutes), plus the delay of its number | `GroupRejection`, rule 82 |
| The stated attempt is the held attempt with that one report | `GroupRejection`, rule 81 |

A report that repeats one already made is refused: the attempt is at
another version, or the update changes nothing (rule 81). A node whose
write is stale waits for the next frame of its projection and makes the
report again on the attempt that frame holds, if that attempt still takes
it.

The node states the retry time of its failure: its own clock plus the delay
of the attempt's number (`apigen.AcmeRetryDelay`). Rule 82 reads the state
alone. It bounds the time by what the primary's own failure at the deadline
would state, so a node cannot hold a hostname back for longer than a failed
attempt does.

The primary writes `ChallengeReady`. After the events of every operation,
in the events of the primary's node of the same block, the engine looks at
each attempt the operation wrote (`Engine.challengesReady`): an attempt in
`ChallengePosted` whose every connected answering node has an entry becomes
`ChallengeReady`. The block of the last ready entry so holds two events: the
update of the node, and the update of the primary.

###### The certificate of an ACME attempt

The initiator states the certificate of an attempt as one write of the
group of the certificate (8), over its session
(`acmenode.Node.reportCertificate`). The write has two mutations:

1. The internal secret of the hostname (`internal.acme.cert.<hostname>`,
   `laws.AcmeCertificateSecretName`, in space 0). Its `value` is the chain
   and the key as PEM. The first certificate of a hostname is a create, and
   a later one is an update of the secret that the last issued attempt of
   the hostname names. The node reads that attempt from its projection.
2. The update of the attempt at its next version: the state `Issued` and
   the certificate, which names the secret and the value version the write
   makes, and states the validity of the leaf.

A create names its secret by a placeholder id: the attempt names
`{2^52, version 1}`, the placeholder of mutation 0
(`apigen.PlaceholderID`). The engine gives the secret its id and writes
that id in the attempt.

The version in the header of the secret mutation is the value version the
write makes: 1 for a create, and the version after the newest for an
update. The header of every other mutation states the version of the
entity's last write. A node holds the value version of a secret, in the
`SecretRef` of the issued attempt, and not the other.

The engine seals the value. A `Secret` that a write states holds `value`
(field 5) and no `sealed`. Inside the operation, once the id of the secret
is known, the engine calls the seal of the secrets store
(`state.SecretSealer`, which `secrets.Manager` registers with
`Engine.SetSecretSealer`) and writes the secret with `sealed` and no
`value`. No event of the log and no row holds a stated value. The engine
changes what a write states in three places: the id of a create, the value
of a secret that it seals, and the sealed value it gives a secret whose
write states its place
([The value and the place of a secret](#the-value-and-the-place-of-a-secret)).

`Submit` checks on the goroutine of the caller: the shape (rule 90), the
headers, the name and the space of the secret (rule 91), and the
certificate (rule 92, `deployrules.CertificateLeaf`). The pathway then
checks, in the operation and in this order:

| Check | Refusal |
|---|---|
| The author is a node | `AccessRejection` with no item |
| The state holds the attempt, and the node is one of its answering nodes | `AccessRejection` naming the mutation |
| The node is the initiator | `AccessRejection` naming the mutation |
| The version the write states of the attempt is the one after the version the state holds | `Stale` |
| The attempt the state holds is open, and its state goes to `Issued` (`Requested` and `ChallengeReady` do, `ChallengePosted` does not) | `LawViolations`, the transitions of `AcmeIssuanceState` |
| The stated attempt is the held attempt with the state and the certificate changed | `GroupRejection`, rule 91 |
| The write creates the secret when the state holds none of that name, and updates the one it holds otherwise | `GroupRejection`, rule 91 |
| The version the write states of the secret is the value version it makes | `Stale` |
| The certificate of the attempt names the secret and that version | `GroupRejection`, rule 91 |
| The secrets store is unlocked | `GroupRejection`, rule 43 |

A node whose write is stale waits for the next frame of its projection and
builds the write again from the attempt that frame holds, as it does for a
report.

The primary deletes the attempts a certificate makes old. After the events
of every operation, in the events of the primary's node of the same block,
the engine looks at each attempt the operation wrote as `Issued`
(`Engine.attemptsSuperseded`) and deletes every attempt of its hostname but
the newest and the last issued (`state.SupersededAcmeAttempts`).

The secrets store reads every secret from the tables, so it opens a secret
the engine wrote like any other ([secrets.md](secrets.md)).

###### The request of a node for enrolment

A machine asks to join the cluster with one write: a create of its own
`Node` in the status `ENROLLMENT_REQUESTED`. A node invite authors the
write (`NodeInviteAuthor(inviteID)`, author kind 6). The write arrives on
`POST /v1/nodes/enrollments/request` with the token of the invite, and the
handler submits it as the invite ([Node enrolment](#node-enrolment)).
`POST /v1/write` does not take the group, because its author is a user.

The machine states the node whole, in the normal form of a request
(`enrollmentForm`):

- the status `ENROLLMENT_REQUESTED`;
- its identifier as its name, the role of a worker alone, and no enrolled
  time;
- the invite that authors the write, in `Node.invite`;
- no software wanted and no profile;
- an underlay address that is not an IPv4 address mapped into IPv6;
- a WireGuard public key in its canonical encoding;
- its host addresses in canonical form: unmapped, in order, none twice
  (`apigen.CanonicalAddresses`). A machine that could not list its
  addresses states none;
- the architecture and the capacity of the machine
  ([The capacity of a node](#the-capacity-of-a-node));
- the release of the agent the machine runs, in `reported.agent`
  ([The software of a node](#the-software-of-a-node)).

The last five are the normal form of what a node states of itself
(`reportedForm`), which the report of a node keeps too
([The report of a node](#the-report-of-a-node)).

The pathway checks, in this order. The checks from the author on run in the
operation:

| Check | Refusal |
|---|---|
| The write holds a mutation | `Malformed`, `NO_MUTATIONS` |
| The write is one create of a `Node` | `GroupRejection`, rule 100 |
| The header states no id and version 1 | `Malformed`, `HEADER` |
| The body is a node with no id | `Malformed`, `BODY` |
| The node is of its type and keeps its value laws | `Malformed`, `VALUE_TYPE`, or `LawViolations` |
| The node is in the normal form of a request | `GroupRejection`, rule 101 |
| The author is a node invite the state holds | `AccessRejection` with no item |
| The invite is open at the time of the block: not revoked, before its expiry, and with `uses` below `max_uses` | `GroupRejection`, rule 102 |
| No node has the identifier | `LawViolations`, `LawNodeNodeIdentifier` at `reported.identifier` |
| No node has the name | `LawViolations`, `LawNodeNodeName` at `operator.name` |
| The underlay address is of the address family of every member | `GroupRejection`, rule 103 |

- **One request for a machine.** The identifier of a node is the hash of
  the public key of the machine, and no two nodes have one identifier. A
  machine that asks again is refused and writes nothing. A node is never
  deleted, so a machine whose request was rejected, or whose node was
  evicted, is refused from then on. It asks again with a new key.
- **The invite counts the nodes it made.** After the events of the
  operation the primary updates the invite in its own event of the same
  block, with `uses` one higher (`Engine.invitesUsed`). `uses` is the
  number of nodes the invite created, whatever became of them: a rejection
  gives no use back, and a refused request spends none.
- **The certificate request is not part of the write.** The handler checks
  it before it submits, and nothing stores it.

###### The request of an agent for a session

An agent asks for a session of a user with one write: a create of an
`AgentSession` in the status `PENDING`. An agent session invite authors the
write (`AgentSessionInviteAuthor(inviteID)`, author kind 8). The agent
builds and signs nothing: it states the token of the invite on
`POST /v1/agent-sessions/request-start`, and the handler checks the token,
builds the write and submits it as the invite
([auth.md](auth.md#agent-session-invites)). `POST /v1/write` does not take
the group, because its author is a user.

Two entities carry this:

| Entity | Type | Tree path | What it holds |
|---|---|---|---|
| `AgentSessionInvite` | 36 | `sessions / <user> / agent_session_invites / <id>` (`[4, user, 4, id]`) | `label`, `user_id`, `link_key` (the key of its link, in the clear: the token is `ai_<id>.<link_key>`), `max_uses` (1 to 1000 at the create), `uses`, `expires_at` and `revoked_at` |
| `AgentSession` | 18 | `sessions / <user> / agent_sessions / <id>` | Since the invite, `invite` (field 9, optional): the id of the invite its request followed. A session a user created directly states none |

- An `AgentSessionInvite` is created by a write of the group of entity
  writes, in the form of a new invite (rule 12: a `link_key` of 32 to 128
  characters of the URL-safe base64 alphabet, a `max_uses` of 1 to 1000, no
  use, no revocation, a label with no space around it, and an expiry at
  most 366 days after the time of the block,
  `state.AgentSessionInviteMaxTTL`), and revoked by a write of the group of
  viewed updates. A recovery of its user revokes it when it is open, in the
  write that replaces the credentials (`users.replaceCredentials`). Its author is the user it names, outside an
  agent session; no grant gives or takes this, and a service account writes
  none ([Entity writes](#entity-writes),
  [Entities stated as a viewer holds them](#entities-stated-as-a-viewer-holds-them)).
- Its value laws: `expires_at` is stated (`states_its_expiry`), `max_uses`
  is at least 1 when stated, and `uses` is within `max_uses`
  (`uses_within_limit`). `user_id` is a reference to a user
  (`CoreEntity.References`). Its instance laws in the data model are that
  `user_id`, `link_key`, `max_uses` and `expires_at` are fixed, that
  `uses` only grows and that `revoked_at` is set once. The one update a
  user states is the revoke, which rule 131 holds to that change.
- The table `agent_session_invites` holds one row for each invite, with the
  entity as `data_blob` and `user_id` as a column
  (`pq/agent_session_invites.go`). The table and the column `invite` of
  `agent_sessions` are in the schema of storage format 7 and made no format
  step.
- Nothing deletes an invite, and nothing deletes a user.

The session a request states, in its normal form (`requestForm`):

- the status `PENDING`;
- a session id, which is the pickup secret, and an approval code;
- no approval time and no token;
- the invite that authors the write, in `AgentSession.invite`;
- the user of that invite.

The pathway (`Engine.agentSessionRequest`) checks, in this order. The
checks from the author on run in the operation:

| Check | Refusal |
|---|---|
| The write holds a mutation | `Malformed`, `NO_MUTATIONS` |
| The write is one create of an `AgentSession` | `GroupRejection`, rule 180 |
| The header states no id and version 1 | `Malformed`, `HEADER` |
| The body is an agent session with no id | `Malformed`, `BODY` |
| The session is in the normal form of a request and names the invite that authors the write | `GroupRejection`, rule 181 |
| The author is an agent session invite the state holds | `AccessRejection` with no item |
| The session is of the user of the invite | `GroupRejection`, rule 181 |
| The invite is open at the time of the block: not revoked, before its expiry, and with `uses` below `max_uses` | `GroupRejection`, rule 182 |
| No session has the session id | `LawViolations`, `LawAgentSessionAgentSessionId` at `session_id` |
| No other request of the user waits for an approval, where a request that is 10 minutes old (`state.AgentSessionPendingTTL`) does not count | `GroupRejection`, rule 183 |

After the events of the operation the primary writes, in its own event of
the same block, the count of the request: the invite with `uses` one higher
(`Engine.invitesUsed`, the rule that counts a node against a node invite).
`uses` is the number of requests the invite made, whatever became of them:
a rejection gives no use back, and a refused request spends none.

No write closes a request that has expired. Its status stays `PENDING`, and
the time of its create says that it is closed: rule 183 does not count it,
rule 133 refuses its approval, a poll answers `REJECTED` for it, and the
Sessions page shows it as expired. The same holds for an approved session
that was not collected in 15 minutes, which stays `APPROVED` with no token.
That a user has one open request is rule 183 and no law of the data model,
since it reads the time of the block.

The handler maps the refusals of the write: rule 182 to
`410 agent_session_invite_closed`, rule 183 to
`409 agent_session_request_pending`, and an invite that went between the
check of the token and the write to `401 agent_session_invite_invalid`.

###### The report of a node

`NodeReported` is what a node states of itself: its identifier, its
underlay address, its WireGuard public key, its host addresses, the
architecture and the capacity of its machine, and the release of the agent
that runs. It holds what a law, the projection or the write of another
author reads, and it changes with the machine. How the node stands against
what the state wants of it is no part of it
([The statuses of a node](#the-statuses-of-a-node)). The request for enrolment
states it first. After that the node writes it with
the group of the report of a node, over its cluster session, when what it
reads of itself differs from what its projection holds. The hello of a
session states no report.

The projection of a member holds its own entity and the version the state
holds it at, in the leaf `[3, node, 8]` (`NodeEntityLeaf`,
[the projection tree](networking.md)). The core of the node compares what
the reconciler last read (`NodeFacts` of [the node contract](#the-node-contract))
with that leaf, on each frame that changes the leaf and on each change of
the facts (`core.reporter`). When they differ it states one update of the
node as the leaf holds it, with the underlay address, the key, the host
addresses, the architecture, the capacity and the release of the agent it
read, at the version after the leaf's
(`apigen.NodeReportMutationOf`). A node that could not list its host
addresses states those the leaf holds, and a node whose reconciler has not
read the architecture and the capacity states those the leaf holds.

The core states one report at a version. It states another once the leaf
holds a later version, or once the primary refused that report. A stale
refusal comes from a write of the node that another author made since the
frame; the frame of that write states the report again at the next version.
Any other refusal is logged, and a later change of the facts states the
report again.

The pathway is `Engine.nodeReport` (`state/write_report.go`). It checks, in
this order. The checks from the author on run in the operation:

| Check | Refusal |
|---|---|
| The write holds a mutation | `Malformed`, `NO_MUTATIONS` |
| The write is one update of a `Node` | `GroupRejection`, rule 150 |
| The header states an id and a version above 1 | `Malformed`, `HEADER` |
| The body is a node with the id of the header | `Malformed`, `BODY` |
| The node is of its type and keeps its value laws | `Malformed`, `VALUE_TYPE`, or `LawViolations` |
| What the node states of itself is in its normal form (`reportedForm`) | `GroupRejection`, rule 152 |
| The author is a node | `AccessRejection` with no item |
| The node is the author, the state holds it and it is a member | `AccessRejection` naming the mutation |
| The version the write states is the one after the version the state holds | `Stale` |
| The update changes the node | `GroupRejection`, `UNCHANGED` |
| It changes the underlay address, the key, the host addresses, the architecture, the capacity and the release of the agent alone | `GroupRejection`, rule 151 |
| The underlay address is of the address family of every other member | `GroupRejection`, rule 153 |

###### The statuses of a node

A node is three entities. Each has one writer and one reason to change:

| Entity | Stream | Writer | What it holds |
|---|---|---|---|
| `Node` | core | A user (the status, the operator fields, the software, the profile) and the node (`reported`, [The report of a node](#the-report-of-a-node)) | What the node is to be, its lifecycle status and the facts of its machine |
| `NodeObservedStatus` (type 17) | reported | The primary, by its node | What the primary observes of the node: `is_connected`, `last_connected_at` and the remote address of its session or of its request for enrolment |
| `NodeReportedStatus` (type 32) | reported | The node | How the machine stands against the node entity, its software and its profile |

Both statuses are versions of the statuses of their node, as an instance
status is of its instance ([The version](#the-version)). A node has no
observed status until the primary observed something of it, and no reported
status until its first outcome.

**The observed status.** `nodes.Connected` writes it when a session of the
node is registered, with the address the session came from,
`nodes.Disconnected` when the session ends and for each node the state
holds as connected at a start, and `nodes.Requested` after a request for
enrolment, with the address of the machine (`domain/nodes/nodes.go`). The
scheduler, the placement rules and the ACME manager read `is_connected`
from it (`Queries.LatestNodeObservedStatus`, which gives a status with
nothing observed for a node that has none). The hello of a session states
the version and the protocol alone and writes nothing.

**The reported status.** `NodeReportedStatus` holds:

| Field | What it states |
|---|---|
| `node_version` | The version of the `Node` the outcome is of |
| `failures` | A `ReconcileFailure` for each part that failed, with the reason: `AGENT` (the install of the wanted release), `PROXY` (the proxy crashed, or its image could not be prepared), `PROFILE_SSH` (the SSH section of the profile), `PROFILE_SUDO` (the sudo section of the profile) |
| `proxy` | The last status of the instance of the proxy (`ProxyStatus`: the release it is of, its preparer and its runner) |
| `profile` | The profile the outcome is of (`AppliedProfile`: the id, the version and the accounts the machine does not have) |
| `runtime_versions` | The versions of the runtimes the machine has installed |
| `nvidia_driver_version` | The version of the NVIDIA kernel driver the machine has loaded. Empty on a machine with none |
| `nvidia_container_toolkit_version` | The version of the NVIDIA Container Toolkit the machine has installed. Empty on a machine with none |

- A node states a status once every part has an outcome against the last
  desired state: its agent runs the wanted release or failed to install it,
  its proxy runs the wanted release, crashed or could not be prepared, and
  the profile is applied or its SSH section failed. It states nothing while
  a part is in progress, so the latest status is the last outcome and never
  a step on the way. The reconciler builds it (`reconciler.reportNodeStatus`)
  and reports it to the core as a `ReconcilerStatus` when it is another one.
- The two NVIDIA versions are for information. No law and no scheduler reads
  them. The node reads them with its capacity, at its start and every ten
  minutes, and states a status again when one changed.
- **A write of the node is applied** once the latest status states
  `node_version` equal to the version of the node and lists no failure. The
  core hands the reconciler the version of the node's own entity as
  `DesiredState.node_version`, read from the leaf `[3, node, 8]`.
- A failure is of the state the status names. A failure of the agent is
  listed while the release it failed for is the wanted one, so a write of
  another release clears it. A status with a failure is replaced by one
  without when the part recovers: the proxy runs again, or a retry of the
  agent or of the profile succeeds.
- `profile` names its own version, since a write of a `NodeProfile` leaves
  the version of the node as it was. The profile is applied unless
  `failures` lists `PROFILE_SSH` or `PROFILE_SUDO`. The id is a number and no
  reference, since the profile may be deleted after.
- The status holds no time. The metadata of its write states when it was
  made.

The node writes it with the group of the status of a node (16), over its
cluster session (`core.nodeStatusSender`):

- A snapshot of the projection states the version of the latest status the
  primary holds of the node (`ProjectionFrame.node_status_version`, 0 for
  none; `projection.Fold.NodeStatusVersion`).
- The node stores the status the primary holds, with its version, under
  the `local_kv` key `node_status_held` (`state.Service.NodeStatusHeld`):
  it writes the pair when the primary makes a write of the status, and
  when the primary refuses one as the status it holds. It stores no
  earlier status.
- After a snapshot that states the stored version, the node knows the
  status the primary holds, and states one only when its current status
  is another. A primary that starts again, and a node that starts again
  and reconciles to the same status, state nothing.
- After a snapshot that states another version, or with nothing stored,
  the node states its current status once. This is the case for a node
  whose database is new, for a primary that was restored, and for the
  first session of a node of a release up to v0.0.645, which stored
  nothing.
- The node states one write at a time, at the version after the one the
  primary holds, and again whenever the reconciler reports another status.
- The primary refuses a status that is the one it holds as `UNCHANGED`. The
  node takes that refusal as held. Any other refusal ends the session, and
  the snapshot of the next one states the version to follow.

The pathway is `Engine.nodeStatus` (`state/write_node_status.go`). It
checks, in this order. The checks from the author on run in the operation:

| Check | Refusal |
|---|---|
| The write holds a mutation | `Malformed`, `NO_MUTATIONS` |
| The write is one create or one update of a `NodeReportedStatus` | `GroupRejection`, rule 160 |
| The header states an id and a version, 1 for a create and above 1 for an update | `Malformed`, `HEADER` |
| The body is a status with the id of the header | `Malformed`, `BODY` |
| The status is of its type and keeps its value laws | `Malformed`, `VALUE_TYPE`, or `LawViolations` |
| The status is in its normal form: the failures in the order of their parts with no part twice, the missing accounts in order with none twice | `GroupRejection`, rule 161 |
| The author is a node | `AccessRejection` with no item |
| The status is of the author, the state holds the node and it is a member | `AccessRejection` naming the mutation |
| The version the write states is the one after the version the state holds | `Stale` |
| The status is another one than the state holds | `GroupRejection`, `UNCHANGED` |

A browser is sent the latest of each status of a node it sees
(`viewscope`), and the Nodes page reads the software, the profile and the
runtimes of a node from the reported status
([frontend.md](frontend.md)). An eviction closes the observed status and
leaves the reported status as the node last stated it: an evicted node is
no member, so a later status of it is refused.

###### The capacity of a node

`NodeReported.architecture` and `NodeReported.capacity` are what the
machine of a node has: the architecture of the release binary (`amd64` or
`arm64`), the logical CPUs online (`/sys/devices/system/cpu/online`), the
memory (`MemTotal` of `/proc/meminfo`), the size of the filesystem that
holds the data directory, and its devices. A device is an NVIDIA GPU alone
for now (`DeviceKind`), with the UUID and the model the NVIDIA driver gives
under `/proc/driver/nvidia/gpus`, and the memory `nvidia-smi` gives, absent
when `nvidia-smi` is not there or fails. A machine with no NVIDIA driver
has no devices. The devices are in ascending order of kind and then id,
none twice (the value law `NodeCapacity.devices_sorted_unique`), and the
CPU count, the memory, the disk and the memory of a device are above 0.
`lib/nodecapacity` reads them.

- **The installer reads them first.** A fresh install reads the
  architecture and the capacity before it installs anything and stops on a
  machine it cannot read. It stops on a machine without cgroup v2 at the
  same point ([engine.md](engine.md#container-resources)). The installer of a primary gives them to the
  genesis, which creates the node of the primary with them
  (`pq.PrimaryNode`).
- **The request states them.** A worker reads them again for its request
  for enrolment, which carries its certificate request, so the node holds
  them from its create. A read that fails leaves the request unsent and the
  machine retries.
- **The reconciler reads them every 10 minutes** (`reconciler.Observer`,
  on each observe until a read succeeds), and the core states a report when
  they differ from what the leaf holds. A read that fails is logged; the
  reconciler keeps the values it last read and states no change, and the
  node keeps the values the state holds.
- **They are optional in the value and required by the groups.** A node of
  a release up to v0.0.643 holds neither until its first report, so the
  value of a node may leave them out, and a write that is no request and no
  report (a rename, the drain, the eviction) does not need them. Rules 101
  and 152 refuse a request or a report that leaves them out.

The web UI shows them in the inspector of a node (`lib/nodeCapacity.js`).

###### The resources of a container

`ContainerRuntime.resources` (field 12) is a `ContainerResources`: what
each instance of the deployment reserves and is limited to. The product
meaning is in
[deployments.md](../product/deployments.md#resources), and what a node sets
is in [engine.md](engine.md#container-resources).

| Field | Type | Meaning |
|---|---|---|
| `memory_bytes` (1) | optional `uint64` | The reservation and the limit |
| `cpu_millis` (2) | optional `uint32` | The reservation, in thousandths of a CPU |
| `cpu_limit_millis` (3) | optional `uint32` | The hard limit, in thousandths of a CPU |
| `devices` (4) | repeated `DeviceRequest{kind, count}` | Whole devices of a kind (`DeviceKind`) |

A runtime that states no field leaves the message out. The normal form of a
spec holds no empty `resources`.

**The value laws** (`apigen/value_laws_deployment_ext.go`):

| Law | It holds when |
|---|---|
| `ContainerResources@C60.1` | The message states at least one field |
| `ContainerResources@C60.2` | `memory_bytes` is at least 4 MiB |
| `ContainerResources@C60.3` | `cpu_limit_millis` is no less than `cpu_millis` |
| `ContainerResources@C60.4` | The devices are in ascending order of kind, no kind twice |
| `ContainerSpec@C16.5` | A spec that states a device states the `RECREATE` strategy |
| `Instance@R2.3` | An instance states `pending_resource` when its target is `PENDING`, and only then |
| `Instance@R2.4` | An instance states `ending` when its target is `FINALIZED`, and only then |

A `memory_bytes`, a `cpu_millis` or a `cpu_limit_millis` of 0 breaks the
built-in law that a quantity is above 0, and the schema refuses a device
with no kind or a count of 0.

**The global law** `Deployment@R1.26`
(`state.validateResourcesWithinCapacity`): a create of a deployment that
states resources, or an update that changes them, states no more than its
node has in total.

- The law reads the capacity the node states
  ([The capacity of a node](#the-capacity-of-a-node)): its memory, its CPUs
  as `cpu_count * 1000`, and the count of its devices of each kind. It does
  not take off the memory reserve, and it does not read what other
  deployments reserve.
- A node that states no capacity takes no deployment that states resources.
- An update that leaves the resources as they were is not checked, so a
  deployment on a node whose capacity fell can still be stopped or edited.
- The refusal names the field: the path of `resources` for a node with no
  capacity, and below it field 1 for memory, field 2 for CPU and the count
  of the device.

**What the scheduler does** (`state/scheduler.go`, `lib/noderesources`):

- **It counts before it makes an instance.** `short` sums what the
  instances on the node reserve (`pq.ListPlacedInstancesForNode`: every
  instance whose target is on the node, each by the deployment version it
  pins) and adds the new instance. It compares the sum with what can be
  reserved on the node (`noderesources.Placeable`): the capacity with the
  memory reserve taken off the memory.
- **An instance that does not fit is created `PENDING`**, with
  `pending_resource` as the first resource the node is short of, in the
  order memory, CPU, device. It names the node of its deployment.
- **An instance that fits is created as before**, and a pending one moves
  to `RUN_SERVING`, or to `RUN_STANDBY` when another instance of its
  deployment serves.
- **A pending instance is looked at again when its node may have room.**
  `reconcile` gathers the nodes a block freed: a node a mutation of the
  block wrote, and a node on which the pass finalised an instance. It runs
  the rules for every deployment with a pending instance on such a node
  (`pq.ListPendingDeploymentIDsForNode`), and repeats until no node is
  freed.
- **Nothing orders pending instances.** The order is that of the query.
- **A pending instance is finalised** when its deployment stops, is deleted
  or has a newer version. Its `ending` is `NEVER_PLACED`.
- An instance that states no resources always fits.
- The standby of a rollover counts beside the instance it replaces.

**A pending instance is not on its node** (`InstanceTarget.OnNode()`, false
for `PENDING` and `FINALIZED`):

- The projection fold gives it no leaf, so its node is not sent it
  ([networking.md](networking.md)).
- The node fetches none of its secrets, values or assets
  (`secrets.NodeRefs`).
- A status and an instance session the node states for it are refused, as
  for an instance of another node.

**What a node reports.** `RunnerStatus.devices` (field 9) is the ids of
the devices the run holds. `CrashReason` gained `OOM_KILLED` (6),
`NODE_OUT_OF_MEMORY` (7) and `DEVICE_UNAVAILABLE` (8).

**Storage.** The format stays 7.

- `scheduled_instances.pending_resource` is the enum number, 0 for none.
  The partial index `idx_scheduled_instances_node_live` holds the instances
  of a node that are not finalised.
- `scheduled_instance_status.runner_devices` and the same column of
  `scheduled_instance_status_history` hold the ids as a JSON list, and an
  empty string for none.
- An open adds the three columns to a database that was created without
  them (`pq.addColumns`, [Format version](#format-version)).
- The worker database holds `runner_devices` in its
  `scheduled_instance_status`, added by `migrations.sql`. Its format stays 5.

**The cluster protocol stays 21.** A worker of a release up to v0.0.646
decodes a deployment with `resources` and ignores the field: it sets no
limit, gives no device and reports no device, while the primary counts its
reservations. A protocol mismatch ends the session of a worker, and the
upgrade of its software arrives over that session, so the number was not
raised.

###### The software of a node

A node runs two parts of OpenDeploy: the agent, a host binary under systemd
(`opendeploy.service`), and the proxy, `opendeploy-net`, a container built
on the node from the same binary. Neither is a deployment
(`lib/nodesoftware`).

- **What a user wants** is `Node.software` (`NodeSoftware`): a
  `SoftwareRelease` for `agent` and for `net`, each a version and the
  SHA-256 of the release binary of the architecture of the node. A member
  that is not evicted states it, and a node that waits for an accept or was
  rejected states none. A write that states a release of another version
  than the node held, or where it held none, states its hash (rule 11,
  `laws.nodeSoftware`). A hash is absent only on a node the conversion to
  format 7 wrote ([Storage format 7](#storage-format-7)).
- **What the node runs.** The release of the agent is
  `NodeReported.agent` (`RunningRelease`): the version and the SHA-256 of
  the binary that runs, which the reconciler reads from the binary of its
  own process (`reconciler.RunningAgent`). The request for enrolment states
  it, an accept reads it for the software it states, and the node reports
  it again after an upgrade. The proxy is in the reported status of the
  node (`NodeReportedStatus.proxy`), with whether the node runs what it is
  told ([The statuses of a node](#the-statuses-of-a-node)).
- **The writes.** An upgrade is an update of the `Node` in the group of
  entity writes that changes `software` (`node:update`, with no permission
  of its own). The accept states the software of the node
  ([Accept and reject](#accept-and-reject)). The genesis states the release
  and the hash of the binary the installer installed as the software of the
  node of the primary, wanted and running (`pq.PrimaryNode.Release`). The
  versions a user may choose, with their hashes, come from
  [`/v1/releases`](#deployments).
- **The node** reads `software` from its own entity in the leaf
  `[3, node, 8]` of its projection, and from the tree it stored. The core
  hands it to the reconciler as `DesiredState.software`, on a snapshot and
  on a frame that changed the node. A state with no `software` leaves what
  runs. The reconciler upgrades the agent outside the instance engine: it
  fetches the binary of the wanted release, checks its hash, moves the link
  `/var/lib/opendeploy/bin/opendeploy` to it and restarts the unit with
  `systemd-run --no-block systemctl restart opendeploy.service`. A failure
  is an `AGENT` failure of the reported status, and the release is tried
  again after 5 minutes, or at once when another release is wanted. The
  core runs the proxy as deployment 1 and instance 1 of every node, from
  `software.net` ([engine.md](engine.md#the-software-of-a-node)). It states
  no instance status of instance 1: the status of the proxy is part of the
  reported status of the node.

###### The session of an instance

A deployment can run as a service account
([auth.md](auth.md#service-accounts)). An instance of it holds a session of
that account, which its node states for it. Two entities carry this:

| Entity | Type | Tree path | What it holds |
|---|---|---|---|
| `ServiceAccount` | 33 | `cluster / service_accounts / <id>` (`[1, 16, id]`) | `id` and `name`. The name is a label and unique (`ServiceAccount.service_account_name`) |
| `InstanceSession` | 34 | `cluster / instance_sessions / <id>` (`[1, 17, id]`) | `service_account_id`, `instance_id`, `node_id` and `secret_hash`, the SHA-256 of the secret of its token |

- A `ServiceAccount` is written through the group of entity writes with
  `create`, `update` and `delete` on the kind `service_account`. A delete of
  an account that a deployment runs as, or that a grant selects, breaks
  the reference law of `DeploymentSpec.service_account` or of
  `AuthzUserSelector.exact_service_accounts`.
- `DeploymentSpec.service_account` (field 3) is optional and names one
  account. A write of a deployment whose saved or proposed spec names an
  account needs `run_as` on it ([Entity writes](#entity-writes)).
- An `InstanceSession` is created by the group of the session of an
  instance (17) and by nothing else. It is never updated and never deleted.
  The table `instance_sessions` holds every session with the
  `WriteMetadata` of its create, whose `created_time` starts the 12 hours a
  session is valid for.

The pathway of group 17 (`Engine.instanceSession`), in the order of its
checks:

| Order | Check | Refusal |
|---|---|---|
| 1 | The write holds a mutation | `Malformed`, `NO_MUTATIONS` |
| 2 | It is one create of an `InstanceSession` | Rule 170 |
| 3 | The header states id 0 and version 1, and the body is a session with id 0 | `Malformed`, `HEADER` or `BODY` |
| 4 | The value laws of the session: the ids are at least 1, and the hash is 32 bytes | `LawViolations` |
| 5 | The author is a node | `AccessRejection` |
| 6 | The node of the author holds the instance, the instance is not final, and the version of the deployment it runs names an account that exists (`state.InstanceAccount`) | `AccessRejection`, `create` on `service_account` |
| 7 | The session states the node of its author and that account | Rule 171 |

- Checks 1 to 4 run in `Submit`, and the rest in the operation.
- The engine gives the session its id. The primary answers the node with
  the id in `NodeWriteReply.entity_ids`, which lists the entity of each
  mutation of a write that was made.
- The write is not a reference check on the instance: a session for an
  instance of another node is the same `AccessRejection` as one for an
  instance that does not exist.
- A request of the API with the token `s_<id>.<secret>` reads the session
  from its table and asks `state.InstanceAccount` again
  (`serviceaccounts.Session`), so a session ends with what its create was
  taken for. The write of a workload names the account as its author and
  the session in `EventSession.instance_session`.

###### The value and the place of a secret

The state holds a secret with its sealed value. No author holds the sealed
value: a browser is sent a secret without it, and the primary seals a value
with a key that only it holds. So a write of a secret states the secret in
another form than the state holds it in, and the group of entity writes,
whose mutation is the entity as the state will hold it, takes the delete of
a secret alone. A secret is created and changed through two groups. The
pathway of each brings the stated secret to the form of the state and then
runs the steps of an entity write on it (`Engine.writeEntities`, with the
steps of the group as a `forms`).

| Group | A stated secret holds | The pathway |
|---|---|---|
| Secret value (10) | `value` and no `sealed` | Seals the value once the secret has its id (`state.SecretSealer`), and writes the secret with `sealed` and no `value` |
| Secret placement (11) | No `value` and no `sealed` | Gives the stated secret the `sealed` the state holds, before any rule reads it |

A write of a secret value is one mutation of a secret, then any number of
updates of deployments:

- The secret is a create, which states `entity_id` 0 and version 1, or an
  update at the version after the one the secret is at. Its `value` is not
  empty.
- A write makes one value version: 1 for a create, and the version after
  the newest for an update. Stating the value a secret has makes a version
  too, since the seal of a value is never the same twice.
- An update can be followed by updates of deployments. A pin of a
  deployment of the write on the version the write makes resolves
  (`View.staged`), so one write states the next value of a secret and the
  deployments that move to it. The client chooses the deployments. A create
  is followed by no mutation.
- An update states the key and the directory too. A write of this group
  can change them.

A write of the place of a secret is one or more updates of secrets. Each
states the secret as the tree holds it with the key or the directory
changed. The secret keeps its value version, and no version of it is
sealed again: the event of the write holds the sealed value the state held.
An update that changes neither is refused by rule 4 (`UNCHANGED`). The
secrets store need not be unlocked.

`Submit` checks on the goroutine of the caller: the shape of the group
(rule 110 or 120, which is the refusal of a mutation of another type or
kind too) and the value laws of each mutation (the laws of a file name on
the key of a secret). The rest is the order of an entity write:

| Check | Refusal |
|---|---|
| The author may `view` the secret and `update` it, or `create` one in the space. A create needs `reveal` in the space too: an author that states a value knows it | `AccessRejection` |
| The secret is not of an internal name of space 0, before or after the write, unless the node of the primary is the author | `AccessRejection` |
| The permissions of each deployment update, as an entity write checks them | `AccessRejection` |
| Each mutation states the version after the one its entity is at | `Stale` |
| An update changes the entity | `GroupRejection`, rule 4 |
| The space of a secret is fixed | `LawViolations`, `Secret.fixed_after_creation` |
| The secrets store is unlocked (a write of a value) | `GroupRejection`, rule 43 |
| The key is free among the secrets and the plain values of its directory, the directory exists and is of the space of the secret, and the laws of each deployment | `LawViolations` |

- The value is sealed after the versions are checked and before the laws,
  so a write refused for a permission or a version seals nothing. A write
  refused for a law has sealed a value that nothing keeps.
- A secret of an internal name is the primary's own
  ([secrets.md](secrets.md#space-0)). The node of the primary authors its
  writes through the same group: `secrets.Manager.SetInternal` and
  `SetByName` state the value of a secret by its name, as a create when the
  state holds none of that name and as an update otherwise.
- The header of a secret mutation of these groups states the version of
  the entity's last write plus 1, as every entity write does. The group of
  the certificate of an ACME attempt states the value version there.

The move of a secret to another space is a write of a move group
([Space moves](#space-moves)), whose clone states no value: the pathway
seals the value of the secret again for the id of the clone. `POST
/v1/secrets/generate`, the keyslots and the root keys are writes of their
own and not of a group ([one-write-endpoint.md](../future-work/one-write-endpoint.md)). No
write deletes an internal secret.

###### Entities stated as a viewer holds them

Four entity types hold fields that no viewer receives (`apigen/hidden_ext.go`,
which `statetree.Public` and the writes both read):

| Entity | Fields no viewer receives |
|---|---|
| `Secret` | `sealed` |
| `User` | `authentication`, `password_hash` |
| `UserSession` | `token_hash` |
| `AgentSession` | `token.hash` |

An author never holds those fields, so it cannot state such an entity
whole. The group of viewed updates takes an update of three of these types
(a user, a user session, an agent session) and of the four links, each
stated as the tree holds it with one change. A link holds no hidden field
since its key is in the clear ([auth.md](auth.md#link-keys)). Its revoke
stays a write of this group, which holds it to the one change. The
pathway refuses an update that states a hidden field (rule 130), gives each
stated entity the hidden fields the state holds
(`CoreEntity.CarryHidden`, before any rule reads the entity), and then runs
the steps of an entity write. A secret has groups of its own
([The value and the place of a secret](#the-value-and-the-place-of-a-secret)).

Each type takes one change, and rule 131 refuses any other:

| Entity | The change | Who may write it |
|---|---|---|
| `User` | `name` | The user, outside an agent session |
| `UserInvite` | `revoked_at` from absent to present | A cluster admin, outside an agent session |
| `UserRecovery` | `revoked_at` from absent to present, on a recovery that is not redeemed | A cluster admin, outside an agent session |
| `NodeInvite` | `revoked_at` from absent to present | An author with `node:create` |
| `UserSession` | `revoked_at` from absent to present | The user of the session, outside an agent session |
| `AgentSession` | `status` from pending to approved with `approved_at`, from pending to rejected, or from approved to revoked | The user of the session. An agent session writes the revoke of itself alone |
| `AgentSessionInvite` | `revoked_at` from absent to present | The user of the invite, outside an agent session |

- The author states the time of the change (`revoked_at`, `approved_at`).
  The primary does not compare it with its clock. A time of a session is in
  whole seconds, since the session tables hold seconds (rule 132).
- An approval of an agent session is refused once the request is 10 minutes
  old (`state.AgentSessionPendingTTL`, rule 133), by the time of the block
  against the time the request was created.
- A name of a user is unique among the users (`User.user_name`), which the
  law index checks as it checks every name.
- An entity the author may not see is refused as an `AccessRejection`, as an
  entity that does not exist is.

`Submit` checks the shape and the form (rules 130 and 132) on the goroutine
of the caller. The rest is the order of an entity write, with rule 131 and
rule 133 after the versions and rule 4.

The group of user approval is the write of a cluster admin that makes a
locked user active. Its first mutation is the update of the user, stated as
the tree holds it with the status `ACTIVE`. Each mutation after it is the
create of a grant whose selector is `exact_users` with that user alone. A
user in recovery kept its grants and is given none. The pathway checks the
shape and the selectors on the goroutine of the caller (rules 140 and 141),
and in the operation that the author is a cluster admin outside an agent
session, that the user is locked and that nothing but the status changes
(rule 141). The grants are checked as an entity write checks a grant.

The rejection of a user is the other write of the group: one update of a
user in the status `UNAPPROVED_LOCKED`, stated as the tree holds it with
the status `REJECTED`, and no other mutation. Rule 141 refuses a rejection
of a user in any other status, a rejection with a grant and an approval of
a rejected user. The write deletes nothing: the user stays, with its
sessions, and no session of it resolves to a user any more
([auth.md](auth.md#user-model)). A rejected user holds no key of the law
index, so its name is free for another user (`laws.Keys`). The data model
states the two transitions and that no user is deleted as instance laws of
`User` (`rejected_from_unapproved`, `rejected_is_final`, `never_deleted`).

Three requests build a write of the group of viewed updates on the primary
(`Handler.viewedUpdate`) and submit it as the caller: `POST
/v1/account/rename`, `POST /v1/user-sessions/revoke` and `POST
/v1/agent-sessions/revoke`. An agent reaches the third with the ID of its
session alone. A browser of an active user states
every other write of these groups through `POST /v1/write`.

The rest of this section is the group of entity writes.

##### Entity writes

| Entity | Kinds |
|---|---|
| `Space`, `VaultDirectory`, `AssetDirectory` | create, update, delete |
| `NetworkPolicy`, `SpaceDomainPolicy`, `NodeAccessPolicy` | create, update, delete |
| `NodeProfile` | create, update, delete ([Node profiles](#node-profiles)) |
| `ServiceAccount` | create, update, delete ([The session of an instance](#the-session-of-an-instance)) |
| `AuthzGrant`, `AuthzGrantTemplate` | create, update, delete |
| `Deployment` | create, update, delete |
| `PlainValue` | create, update, delete |
| `Asset` | create, update, delete |
| `Secret` | delete. A create and an update are writes of the groups of a secret ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)) |
| `Node` | update (the name, a member between normal and draining, its software, its profile, its eviction, and the accept or the reject of a request for enrolment) |
| `NodeInvite` | create, in the form of a new invite (rule 9). Its revoke is a write of the group of viewed updates ([Entities stated as a viewer holds them](#entities-stated-as-a-viewer-holds-them)) |
| `AgentSessionInvite` | create, in the form of a new invite (rule 12), by the user it names outside an agent session. Its revoke is a write of the group of viewed updates |
| `SystemConfig` | update |

Every other type and kind is refused by rule 1 of the group
(`NOT_WRITABLE`).

The rules of a mutation:

- A mutation states the version it makes. An update or a delete of an
  entity at version n states n + 1, and is refused as `Stale` when the
  entity is at another version. A create states `entity_id` 0
  and version 1, and the primary gives it the next id of its type.
- A write has no state between its mutations. Its mutations are accepted
  together or not at all, and they are applied as one event of one block.
  The state is checked as the whole write leaves it.
- A write names an entity once.
- An update that leaves the entity as it is, is refused by rule 4 of the
  group (`UNCHANGED`).
- The primary changes no field of what a write states. A body that is not
  in normal form is refused by the law of the value that is not normal: a
  name or a key with surrounding space, a list of a policy that is not
  sorted and unique, a path of a spec that is not clean. Normal form has
  no refusal of its own.
- A field that is fixed after the create and that the write changes is
  refused. Every field of a node but its name and its status is a rule of
  the group (6), since other writers change them. The space of an entity, the `builtin` of a policy and the
  network prefix of the settings are instance laws.
- A refusal names the mutation by its position (`state.Refusal`), and the
  reply states the refusal as one class
  ([The reply of a write](#the-reply-of-a-write)).

The write runs in three phases:

| Phase | Reads | Rules | Where |
|---|---|---|---|
| 1, `shape` | The request alone | The header of each mutation, then the value check of each body (`CoreEntity.CheckValue`): a value that is not of its type, then the type and the kind the group takes, then every value law | In `Submit`, on the goroutine of the caller |
| 2, `before` | The entity before each mutation | The permissions of the author (`Type.Authorize`), the version, an update that changes nothing, the instance laws and the rules of the group on a change (`laws.Change`), and the normal form of a body that names another entity (`Type.Normal`) | On the engine's goroutine |
| 3, `check` | The state the write would leave | The ids of the creates, then the entity and global laws: the rules of a type that read other entities (`Type.Context`), and the laws for the keys the write made dirty | On the engine's goroutine |

Phases 2 and 3 run in one operation of the engine, so no other write falls
between them and no version is read twice. The permissions are of the
global level and are checked first in the operation, so a write of an
author who does not hold them is refused for that and for nothing that
reads more of the state.

The rules are in two places, by their [level](#laws):

| Level | Rules | Package |
|---|---|---|
| `value` | The entity a mutation states (`CoreEntity.CheckValue`) | `apigen` |
| `instance` | The entity before a mutation and the one it states (`laws.Change`). It switches on the type of the entity and calls the rule functions of `lib/authz`, `lib/deployrules` and `lib/laws` itself. It holds the rules of the group on a change beside the instance laws | `lib/laws/local.go` |
| `entity`, `global` | Other entities, the laws over the indexes and the permissions of the author | `storage/primarydb/state` |

`apigen` holds the entities, the value laws, the references of an entity
and the identity of every law. What the pathway holds for an entity type
beside its value and instance laws is a `state.Type`: the kinds it takes,
how to read it, and `Authorize`, `Normal` and `Context`.

The permissions of a write are read from its author, inside the engine
([Submit](#submit)).

The entity and global laws that have an index are checked against indexes
the engine holds beside the state trees (`lib/laws`, `state.Trees.Laws`).
The engine owns the index: it builds it from the tables at an open and
folds it from each applied mutation.

- `laws.Entries` gives the entries an entity contributes, as keys
  (`laws.Key`): a name, a vault key, an asset key, the identity, the volume
  and the placement of a deployment, and a reference to an entity. The
  references are the ones `CoreEntity.References()` states, for every
  type. The engine folds the index from each applied mutation and compares
  it with a fresh build where it compares the trees.
- A write lays its delta over the index (`laws.Delta`). A key whose holders
  the write changes is dirty, and a law is checked for its dirty keys
  alone. A law that reads a second input states the keys a change of that
  input makes dirty (`Law.Marks`).
- Two laws are written once for every type: a key has one holder, and an
  entity that is referred to exists.
- The second refuses the delete of an entity that another entity names,
  against the delete, as the `exists` law of each reference that names it
  (`View.stillNamed`). That covers a space, a directory, a grant template,
  a secret, a plain value, an asset, and a deployment that a network
  policy, an address of an environment or a cross-deployment mount names.
- It refuses a reference to an entity that does not exist, against the
  referrer, as an `AccessRejection` with the place of the reference. An id
  of 0 and an id no entity of the type can have are such references.
- The law of placements is checked for the keys of the `Placement` index,
  a node and a space. A change of a node access policy marks every key.
- The law of published hostnames and the law of the last cluster admin
  have one key each and no holders. A change of a space domain policy, or
  of a grant or a grant template, marks the key, and the check walks the
  state the write would leave.
- The rules of a deployment that read other deployments, the member nodes
  and the instances walk them with the write laid over them (`View.live`).
  They have no index.

What a type adds:

- A deployment has one function for each phase: `deployrules.CheckShape`
  and `deployrules.CheckChange` (`lib/deployrules`), and in
  `state/deployment_rules.go` `NormalDeployment`, `CheckDeploymentAmong`
  and `CheckDeploymentDelete`. The write checks the permissions a spec
  needs beside the ones of a deployment: host mounts, the host network,
  privileged ports, and `run_as` on the service account the saved or the
  proposed spec names (`state.SpecAccess`), and view on each value the
  write adds a reference to (`state.ViewOfAddedRefs`).
- The rules of a deployment read three things from the state that a caller
  handed them before. The listeners the cluster settings reserve on the
  node of the primary are derived from the settings entity
  (`View.reservations`), and a state with no settings entity reserves none.
  The existence of a secret, a plain value or an asset version is read
  from the tables. A delete asks whether the node of the deployment is
  connected, and reads the last status of the node in the reported stream
  (`nodeConnected`). The node of the primary is the engine's own
  (`Engine.Self()`).
- A deployment whose spec differs from the one before it in its workload
  version alone is taken as it is, so a certificate that expired since does
  not refuse a stop.
- A plain value is stated whole: the key, the directory, the space and the
  value. The reducer gives it the next value version when the write changes
  its value. A pin of a deployment names a value version the tables hold or
  the version the write makes, so one write sets a plain value and repins
  the deployments that name it. Each of those deployments is written by
  the rules of a deployment write, with its permissions.
- A plain value that a write creates has no id before phase 3, so a
  deployment of the same write cannot pin it.
- A grant and a grant template are checked by the rule functions of
  `lib/authz` over the grants the engine holds with the write laid over
  them (`authz.Held`, `View.held`).
- The cluster settings are stated whole, with every setting.
  `clustersettings.Validate` (`lib/clustersettings`) holds their rules. The installer writes the
  default of every setting (`systemconfig.DefaultSettings`). Four settings
  that a release after the install added may be absent in stored settings,
  and absent is their default (`apigen.FillClusterSettingDefaults`):
  `auth.password_login_enabled`, `auth.require_passkey`, `archive.enabled`
  and `archive.s3_path`. A write states them with the rest, so no setting
  is absent after the next write. A setting that holds a secret is optional.

###### The content of an asset

An `Asset` states `sha256`, `size_bytes` and `storage_key`. The bytes are
not in the write. A client writes content in two requests:

| Step | Request | Does |
|---|---|---|
| 1 | `POST /v1/assets/content`, the bytes as the body | Stores the bytes in the content store and answers with a `StoredAssetContent`: `storage_key`, `sha256` and `size_bytes`. It writes no entity and no block |
| 2 | `POST /v1/write`, a create or an update of the `Asset` | States the three fields of the answer. An update that states other content than the asset has makes the next value version |

- The uploader does not state a hash or a size before the upload. The body
  is streamed, with or without a `Content-Length`, up to `math.MaxInt32`
  bytes (`assets.MaxContentBytes`, a 413 above it). The primary hashes the
  bytes as it stores them. The uploader hashes them on its side and
  compares before step 2, so the asset it states names the bytes it sent.
  The browser does this in `lib/assetContent.js`.
- The storage key is random (a UUIDv7) and is what lets a write name the
  content. The store gives a key to a caller who sent the bytes, and an
  asset shows its key to the users who may view the asset, who may read
  its content too.
- Rule 5 of the group refuses a create, and an update that names other
  content, unless the content store holds a completed row of the storage
  key with the hash and the size the asset states (`contentStored` in
  `state/write_values.go`, the `Context` of the asset type). A row of an
  upload that has not finished holds no hash. The rule is the one check
  that a key, a hash and a size belong together.
- The content store (`asset_store`) is outside the write log, and the sweep
  of content that no asset names removes rows. `Handler.runWrite` holds the
  asset operation lock around a write that states an asset, as the sweep
  does, so a row the engine found is there when the block is written.
- An upload needs the `create` or the `update` permission on assets in at
  least one space (`Handler.canWriteAssetSomewhere`). The write of step 2
  needs the permission on the asset it states.
- Content the store already holds is not stored twice. The upload is
  answered with the key of the row that holds the hash, and the grace of
  the sweep starts again for that row. Content that no asset names is
  removed 24 hours after its last upload ([assets.md](assets.md)).
- The move of an asset reads the store too: rule 29 refuses a move while
  this machine does not hold the content.

###### Admission

A write is refused or made from the state alone, with two exceptions. The
first is the content of an asset: the engine reads the content store, a
table of the database of the primary that is outside the write log, for
rules 5 and 29 ([The content of an asset](#the-content-of-an-asset)). The
second is an update of the cluster settings, which the caller of `Submit`
checks beside the state before it submits. That check is admission. It
reaches a key, a lock and the sockets of the host, which the engine does
not hold, and the engine does not repeat it. An admission check is a rule
of the group, with a number from 42
([The reply of a write](#the-reply-of-a-write)): a precondition of the
operation that reads outside the state. A write it refuses is answered
with a `GroupRejection`, as a write the engine refuses is.
`Handler.runWrite` is the caller of a write of entities:

| Admission | For | Reads | Rules |
|---|---|---|---|
| `Handler.prepareSettingsWrite` | An update of the cluster settings | Under the asset operation lock, which `Handler.runWrite` holds until the write ends: the rules on the change that the asset store and the storage of both settings state (`systemconfig.Service.CheckSettingsChange`); a web TLS certificate that parses; the listeners the settings name, which it binds | 42 to 45 |

- Admission runs before the engine checks the write, so it checks a
  write only when the engine would not refuse it for its value or for the
  permissions of the author. `prepareSettingsWrite` does nothing for
  settings that do not validate (`clustersettings.Validate`), for a caller
  who may not update the cluster, and for a certificate secret that does
  not exist. The engine refuses each of those.
- An admission refusal is made before `Submit`. It is the answer of the
  write whatever the engine would have found in another mutation.
- A refused write gives the listeners back.
- After the write the handler does what follows it beside the state: the
  settings service reads the settings again (`Service.Reload`), and the
  secret manager drops what it holds of a deleted secret
  (`Manager.Forget`). The handler waits for the write with a context that
  is not the request's (`Handler.submit`), so a request that ends early
  does not skip them.
- Nothing depends on admission for the consistency of the state.

###### Checks beside a write

A write of a deployment reaches no repository and opens no secret. What a
deployment names outside the state can be wrong when the write is made,
and can become wrong after it: a branch is deleted, a token expires. So
the check of such a thing is not a rule of the write. It is a request of
its own that changes nothing, which a client makes before it writes, and
the node that prepares the deployment finds what is wrong then.

| Check | Request | Needs | Where a wrong one is found later |
|---|---|---|---|
| The repository of a Nix source holds the commit and the flake; an image is reachable | `POST /v1/repos/validate` | A signed-in user | The image stage of the preparation fails ([engine.md](engine.md)) |
| The secret an ingress route names as its certificate holds a certificate and its key, which covers the hostname and has not expired | `POST /v1/secrets/check-certificate` (`SecretCertificateCheckRequest{secret_id, version, hostname}`) | `reveal` on the secret, since the answer tells what the value holds | The inputs stage of the preparation fails for a value that is no certificate and key, and for a certificate that does not cover the hostname. An expired certificate is served as it is |

- `PostV1SecretsCheckCertificate` answers a `SecretCertificateCheck`: a
  `result` (`OK`, `NOT_A_CERTIFICATE_AND_KEY`, `HOSTNAME_NOT_COVERED`,
  `EXPIRED`) and the `not_after` of the certificate. The check is
  `deployrules.CheckCertificate`, which the node calls too.
- The browser makes both checks in the deployment editor
  ([frontend.md](frontend.md)). An agent makes them itself.
- A write made without them is a valid write.

The receipt holds the leaves of every entity the write touched, within the
scope of the caller (`Handler.writtenAll`). A deleted entity has no leaf in
it. The frame of the block on the stream states the removal.

A deployment is created and updated through the write, as every other
type is. The caller states the spec in normal form, and
`state.NormalDeployment` computes the form to compare with:

| Field of a spec | Normal form |
|---|---|
| The name of an env var | No space around it |
| `override_command` | Each argument without space around it, and no empty argument |
| The container path of the default volume, of a host mount, of a cross-deployment mount and of an asset mount; the host path of a host mount | No space around it |
| The extra names of an issued TLS mount | No space around a name |
| The hostname of an ingress route | Lower case, with no trailing dot |
| The path prefix of an HTTPS route | `/`, or a path that starts with `/` and does not end with one |
| An address of an ingress `listen` entry | A prefix with no bit set past its length |
| The flake of a Nix build | The clean path inside the repository |
| `readiness_signal` | Absent unless the upgrade strategy is rollover |
| The workload version | Empty in a stopped deployment whose version source changed: the repository and the flake of a Nix build, or the repository of an image |

The generated secret, the upload of the
content of an asset, which writes no entity, the eviction of a node, the
node invites, the answer to a request for enrolment and the endpoints of
sessions, users, invites and recoveries do not go through the write.

#### The engine and a write

`state.Engine` (`storage/primarydb/state`) holds the tables, the node
projection tree, the state trees and the scheduler. It has two ways in:

| Way in | The caller hands | The rules of the write are in |
|---|---|---|
| `Submit` | An `Operation`: an author, an operation group and mutations of whole entities | The engine: the pathway of the group |
| `QueueOperation`, `state.Write` | A `WriteOperation`: a function that validates and writes | The function, which a domain package holds |

`Submit` is the way in of [the one write](#the-one-write). Every other
writer, authored or observed, uses the second: the secret writes, the
sessions, users, invites and recoveries, the reports of a
node, the scheduler and the built-ins of a start.

##### Submit

```go
type Operation struct {
    Author    apigen.Author
    Group     apigen.OperationGroup
    Mutations []apigen.Mutation
}

type Receipt struct {
    BlockSeq int64
    Time     time.Time
    Applied  []apigen.Applied
}

func (e *Engine) Submit(ctx context.Context, op Operation) *Pending
func (p *Pending) Wait(ctx context.Context) (*Receipt, error)
```

- **The dispatch.** `Submit` switches on `op.Group` in its body and takes
  the pathway of the group. A group it does not take is refused as
  malformed (`ErrGroupUnknown`).
- **Before the queue.** A pathway first checks what the mutations alone
  decide, on the goroutine of the caller. An operation refused there is
  returned as a `Pending` that is already resolved, and the engine's
  goroutine never sees it.
- **In the queue.** The rest of the pathway is one operation of the queue
  below. It sets the group of the event (`b.Group`), validates, and applies
  with `b.Apply`.
- **The answer.** `Wait` returns once the block that holds the operation is
  on disk and published. The `Receipt` holds the number of that block, the
  time of the operation and each mutation as the log holds it
  (`apigen.Applied`): the id a create was given, the version, the metadata.
  A pathway that derives mutations states them in the order it applied
  them.
- **A refusal** is an `*OperationError`. It holds every reason the pathway
  found before it stopped (`Refusals []Refusal`), the group of the
  operation and the number of its mutations, and `Error()` is the first
  reason. A `Refusal` is the error, the position and the type of the
  mutation it is stated against, and the entities it names beside it.
  The error of a refusal is a typed error of `apigen` that says its
  class, and `Rejection()` states the refusal as the message a write
  answers with ([The reply of a write](#the-reply-of-a-write)).
  `Refusal.Kind()` is the coarser reading that the callers before the
  classes use: `KindDenied` for a permission (`ErrDenied`), `KindStale`
  for a version (`ErrVersion`), `KindInvalid` for a rule or a law.
  `Unwrap` gives the error of each refusal, so `errors.Is` finds a
  sentinel. An operation that is refused has touched nothing.
- **No failure of the store** is a kind of refusal. A storage error stops
  the process.
- **The context** of `Submit` withdraws an operation the engine has not
  taken yet. The context of `Wait` ends the wait and not the operation.
- **The permissions** of an operation are read from its author, in the
  operation, from the state before it. The groups of the public write read
  them with `Engine.accessOf`:

  | Author | Holds |
  |---|---|
  | A user | What its grants give. The engine keeps the rules of the grants and templates of the trees, and builds them again when a write changes one or a user becomes approved (`Trees.AccessGen`). A grant applies to approved users alone ([auth.md](auth.md#authz-layer-backendlibauthz-backendappprimarydomaingrants)): a grant for every user selects the users of `Trees.Approved`, the active ones and those in recovery. A user in an agent session holds what a grant gives a delegate. Space 0 keeps its own rule (`authz.SystemSpaceAllows`) |
  | The node of the primary (`Engine.Self()`) | Every permission |
  | Another node, the root key, an invite, a recovery | None: the operation is refused (`ErrAuthor`, which is `ErrDenied`), as an `AccessRejection` with no item |

  A group that a node writes reads them with `nodeAccessOf`
  (`state/write_statuses.go`). What a node holds is a function of the state
  and of no grant:

  | Author | Holds |
  |---|---|
  | A node, the node of the primary included | The status of an instance it runs (`nodeAccess.Runs`): the instance is placed on the node and is not finalised |
  | Any other author | None (`ErrAuthor`) |

  The group of the failure of an ACME attempt is written by the primary's
  node alone, and its pathway compares the author with `Engine.Self()`.

  The group of the reports of an ACME attempt is written by a node the
  attempt names: an answering node writes its ready entry, and the
  initiator writes the challenge and the failure. The pathway reads both
  from the attempt the state holds.

  The engine does not check that the user is active or that the session of
  the author is live. The route policy of the request decides both before
  the handler builds the author (`apigen.Context.Author()`). A delegated
  request always states an agent session.
- **A node is visible** to an author by a grant, or because the node may
  run a space the author sees. The engine derives the second from the node
  access policies and the spaces in the tables (`userAccess.NodeVisible`).
- **No reaction.** An operation has no hook the caller registers to run in
  the engine after it. What follows a write beside the state is done by the
  caller, after `Wait` ([Admission](#admission)).

`grants.Service` (`app/primary/domain/grants`) answers the same questions
for a read and for a route: it holds the rules as of the last write, and
its answers and the engine's come from the same rule functions
(`lib/authz`) over the same grants.

##### The queue

Every other primary writer hands the engine a write operation and names the
author of the write. A write that an internal component of the primary
triggers stays here and is not moved to `Submit`: the scheduling of
instances and the drain sweep, the create of an ACME attempt, a chunk
marked archived, what the primary observes of a node (its connection, its
address and versions, the block it applied), and the built-ins that a start
or the installer writes. The other writers of the queue are writes of a
request that have no pathway yet
([one-write-endpoint.md](../future-work/one-write-endpoint.md#writers-that-stay-operations-of-the-queue)
lists both).

```go
type WriteOperation func(q *pq.Queries, b *Block)

func (e *Engine) QueueOperation(author apigen.Author, op WriteOperation) <-chan error

func Write(e *Engine, author apigen.Author, op func(q *pq.Queries, b *Block) error) error
```

- **The queue.** `QueueOperation` sends the operation to the engine over a
  channel. One goroutine of the engine (`Engine.run`, started by `Open`)
  ranges over that channel and runs the operations one at a time, in the
  order it receives them. An operation does not run on the call stack of the
  request that made it.
- **The end of the queue.** `Close` closes the channel and waits for the
  loop to end. Nothing is queued after `Close`: a send on the closed channel
  panics. The running primary never closes its engine. It ends with the
  process. `Close` is for a command that opens a store and returns
  (`rebuild-tables`, the installer) and for tests.
- **The author.** Every write names its author, an `apigen.Author`. The
  mutations of the operation are logged as the events of that author (see
  [The author of a write](#the-author-of-a-write)).
- **The answer.** The channel answers once the block that holds the
  operation's events is on disk and published. An operation that wrote
  nothing is answered at once.
- **The error on the channel** is a failure of the store. It is never a
  rejection. A storage error stops the process (see below), so a caller
  receives `nil` today. The error stays in the signature for a failure that
  is reported and not fatal, such as a full disk.
- **A rejection** is a variable the caller captured. The engine does not see
  it. `state.Write` (`state/util.go`) is the helper the domain functions call.
  It is a function over the engine and not part of it: it takes an
  operation that returns an error, captures that error, waits for the answer
  and returns the rejection.
- **No context.** A queued operation runs whether or not its caller still
  waits. An operation uses the context it captured for its reads and for its
  log lines.
- **A check before the queue.** A caller that wants an advisory check before
  it queues makes it itself on `Engine.Queries()`. Nothing depends on it for
  correctness.
- **A panic in an operation** is a bug. It is not recovered, and since the
  operation runs on the engine's goroutine it stops the process.

The engine calls each operation with the queries of the block's transaction
and a `*state.Block`. `b.Seq()` is the number of the block the operation
writes in. `b.Now()` is the time of the operation.

An operation does two things, in this order:

1. **It validates.** It re-reads and checks everything the write depends on,
   on the queries of the block's transaction. A check against a concurrent
   write compares the block that last wrote the entity with the caller's
   `expected_block_seq`, and never the number of the last block. If the
   write is rejected, it sets the caller's error and returns having touched
   nothing.
2. **It writes.** It appends its mutations to the block and updates the
   state: the tables, the node projection tree and the state trees. Nothing
   after the first touch fails.

The contract of the second step is that the operation leaves the state
updated. How it does so is an implementation detail: the code of an operation
and the code of the engine are one body of internal code, with no boundary of
trust between them, and an operation that edited a tree itself would meet the
contract. Every operation today calls `b.Apply(ctx, mutations...)`:

- It appends the mutations to the events of the author in the block.
- It materialises exactly those mutations in the tables at once (see
  [The write log](#the-write-log)), so a later read in the same operation
  sees them.
- It edits the node projection tree.
- It returns each mutation with the metadata the entity holds after it
  (`[]apigen.Applied`).

The reducer marks the view state and the state trees take the mutations
when the operation returns and the engine closes its events.

An operation builds one `pq.Mutation` for each row through the per-entity
converters (`pq.DeploymentMutation`, `pq.NodeMutation`, `pq.SecretMutation`,
...), from the values it built and never by reading back. A converter takes
the kind of the change and the entity, and no metadata. An operation chooses
when it applies: once at its end, so its own reads see the state before the
write (`EvictNode` and the other writers that build several mutations collect
a `[]pq.Mutation` and apply it once), or as it goes, when its later reads
depend on the write (the scheduler's `schedulerPass.write`). A function that
an operation calls after its first apply has no error return
(`acmeattempts.NodeDisconnected`); its checks are made before the write, in
the operation.

##### The author of a write

An `apigen.Author` is a kind, an id and, for a user, a session: `UserAuthor(id)`
with `.InUserSession(id)` or `.InAgentSession(id)`, `NodeAuthor(nodeID)`, and
`UserInviteAuthor(inviteID)`, `UserRecoveryAuthor(recoveryID)`,
`NodeInviteAuthor(inviteID)`, `AgentSessionInviteAuthor(inviteID)`,
`RootKeyAuthor(rootKeyID)` and
`ServiceAccountAuthor(id)` with `.InInstanceSession(id)`. A node covers the primary. `Author.Header(at)` is the
header of the events the author writes. There is no author that stands for
"the system", and no signed integer that encodes an agent.

| Author | Writes |
|---|---|
| The user of a request, in the session of the request (`apigen.Context.Author()`). An agent is the user in an agent session | Every write a user's request makes |
| The user, with no session | The write of a sign-in that opens the session (`startUserSession`), and the update of a user by a passkey ceremony (`users.UpdateMatching`) |
| An invite | The create of the user who follows it, with the count of the use on the invite (`users.AcceptInvite`) |
| A node invite | The create of the node whose request for enrolment follows it (the group of the enrolment request) |
| An agent session invite | The create of the pending agent session an agent requests with it (the group of the request for an agent session) |
| A service account, in the session of an instance (`apigen.Context.Author()` for a request with the token of such a session) | Every write a workload makes through the API as the account its deployment runs as |
| A recovery | The new credentials of its user, the end of the sessions the user held, and the mark on the recovery (`users.RedeemRecovery`) |
| A root key, by the id of its `RootKey` (`secrets.Manager.VerifyRootKey` gives the id of the one a key opens) | The create of a cluster admin with its grant (`PostV1RootAdminsCreate`), the new credentials of a cluster admin (`users.RecoverWithRootKey`), and the machine keyslot of the installer's restore (`Manager.UnlockAsRootKey`) |
| The root key kind with id 0 | The genesis block of a cluster (`pq.CreateCluster`), which precedes the first `RootKey`. `Context.Author()` gives it for a request with no user |
| A node | What the node reported: an instance status (the group of instance statuses), its own addresses and keys (the group of the report of a node), the status of its reconciliation (the group of the status of a node), its reports on an ACME attempt: the challenge, its ready entry and the failure (the group of reports), and the certificate of an attempt with the internal secret that holds it (the group of the certificate) |
| The primary's node (`Engine.Self()`) | What the primary does of its own accord: the scheduler's rules, the sweeps, the connection status of a node, the chunk records of a node as its listing and its uploads give them (`chunks.Sync`, `chunks.markArchived`), the count of a node on the invite that made it, the count of a request on the agent session invite that made it and the rejection of the expired requests of its user, the remote address the primary observed of a machine that asked for enrolment, the pickup of an agent session and the close of a stale or uncollected one, the built-ins a start brings to the definition of the release, what the installer writes after the genesis (the keyslot of the primary, the first `RootKey`, the cluster TLS material, the settings), a `RootKey` the host command `opendeploy primary new-root-key` makes with the revocation of the one before it, the `RootKey` an open makes of the root key a cluster of a release up to v0.0.643 held as a keyslot, with the delete of that keyslot, an internal secret that no node states, the create and the deadline failure of an ACME attempt, the state `ChallengeReady` of an attempt, the delete of the attempts a certificate makes old, the archived mark of a chunk record |

- `Engine.Self()` is `NodeAuthor` of the node of this machine. The file
  `machine.id` in the data directory, next to `machine.key`, holds the
  identifier of that node. The installer writes the file
  (`primarybootstrap.Initialize`), and a restore writes it from the node of
  the restored database that has the primary role
  (`primarybootstrap.AdoptPrimaryNode`): a replacement host takes on that
  node. The identifier is also the CN of the primary's certificate, and
  nothing compares the two.
- `state.Open(dbPath, machineID)` finds the node with the identifier once
  and holds its id for the life of the engine. It panics when no node has
  the identifier: the installation or the restore is incomplete. Each
  caller reads the file first (`primarybootstrap.MachineID`): the server,
  `opendeploy primary new-root-key`, the installer and its restore.
- A data directory without `machine.id` does not start. v0.0.641 wrote the
  file once for a cluster that an earlier release installed, from the node
  that has the primary role. A cluster has one primary.
- The node of the primary reports itself as a worker does, over its
  session inside the process ([The report of a node](#the-report-of-a-node)).
  No start creates or writes the node.
- The genesis block is authored by the root key kind with id 0
  ([The write log](#the-write-log)). The block is written before the
  installer makes the first `RootKey`, so it names none. The genesis of a
  cluster that v0.0.640 or an earlier release installed is authored by node
  0, a node that does not exist. No release after it writes as node 0.
- An author states no time of its own. `Header` sets `author_time` to the
  time of the block.

##### A block

A `state.Block` is what the engine writes to disk at one cut: the events of
the operations that ran since the cut before. It holds its SQLite
transaction as a `*sql.Tx`, the `*pq.Queries` that run in it
(`pq.Queries.Begin` returns both) and the `pq.BlockWriter` of the block. The
loop in `Engine.run` holds one open block. It is built before the loop and
again after each cut.

On disk and in a publication a block is an `apigen.Block`:

```
Block        {block_seq, epoch, time, core ?StreamBlock, reported ?StreamBlock, seal BlockSeal}
StreamBlock  {events []WriteEvent}
WriteEvent   {header EventHeader, mutations []Mutation}
EventHeader  {author_kind, author, session ?EventSession, author_time, operation_group_id}
BlockSeal    {core StreamHead, reported StreamHead}
StreamHead   {write_seq, hash}
BlockMeta    {block_seq, epoch, time, seal BlockSeal}
```

- The first block is 1, and blocks are numbered with no gap.
- `epoch` is 1 (`pq.Epoch`). There is no elector.
- `time` is the primary's clock at the block, in epoch milliseconds: one
  reading, made when the block is opened. It is the time of every write of
  the block, so the header of an event states no time of the primary. The
  `acceptance.time` of an entity is the time of the block of its last write
  and `created_time` the time of the block of its first: both are copies in
  the write metadata, the same for every write of a block
  ([Write metadata](#write-metadata)). The time of a block is not compared
  with the time of the block before it: nothing keeps the clock from going
  back, and the log of a cluster that ran the conversions holds blocks
  whose time is before that of the block before them.
- A `BlockMeta` is a block without its events (`Block.Meta()`): the block a
  state is at. It identifies the checkpoint described in
  `datamodel/materialised/min_materialised_state.dm`.
- An event is the mutations of one author to one stream in a block. An
  author that writes both streams leaves an event in each. A stream the
  block does not write is absent, and its head in the seal repeats the block
  before.
- `author_kind` is `USER`, `NODE`, `ROOT_KEY`, `USER_INVITE` or `USER_RECOVERY`. `session` is the
  `user_session` or the `agent_session` a user's write was made in, by the
  id of the session entity.
- `Block.Events()`, `Block.Mutations()` and `Block.Has(type)` read a block
  (`apigen/model_ext.go`).

`Open` reads the last block from disk once, as a `BlockMeta` (`pq.LastBlock`,
one row of `blocks`), and the size of the log, and panics if a read fails.
The engine keeps them as its head:

```go
type Head struct {
    Block    apigen.BlockMeta // the last block on disk, which the state trees are at
    LogBytes int64            // the size of the log up to it
}

func (s *Engine) Head() Head
```

- `Head()` is the one read of where the log is. A caller reads it under the
  write mutex: in the read of `state.Subscribe`, in a subscription callback
  or inside `Engine.View`. There it is the block the state trees are at, so
  the trees and the head together are the state the data model states as
  `State {core, reported, block}`.
- The engine sets the head once a block is on disk, before it publishes the
  block. The size of the log is beside the block and not in it: it depends
  on the encoding of a file of blocks, and no hash is over it.
- The block after a cut is opened after the head
  (`q.OpenBlock(head.Block, time)`), with the number after it. No operation
  reads the number of the last block to find its own. The engine is the only
  writer of a block number.

For each operation the loop takes from the queue,
`Engine.processWriteOperation` runs these steps:

1. If the block has no transaction, the engine takes the write mutex, opens
   one, reads its clock and opens the block at that time. The first
   operation of a block does this.
2. `b.Now()` is that reading: the time of the block, for every operation of
   it and for the scheduler after each.
3. The engine opens the events of the author of the operation
   (`BlockWriter.Begin` with the header of the author) and runs the
   operation. The first mutation the author applies to a stream opens its
   event of that stream. An author that applies nothing leaves no event.
4. The engine closes the events of the author (`Block.endEvents`). The
   reducer marks the view state of what the events touched, and the state
   trees take the mutations.
5. The engine opens the events of the primary (`Engine.Self()`), runs the
   scheduler's rules on what the operation wrote (see
   [The scheduler in a block](#the-scheduler-in-a-block)), and closes them
   the same way. So the scheduler reads the rows the operation's mutations
   describe, and what it writes is a second event of the block, authored by
   the primary's node.
6. An operation after which neither author wrote, a rejected one or one that
   had nothing to do, is answered at once and does not wait for the cut
   (stated by the user on 2026-12-02). In a block of several operations its
   answer may rest on an earlier write of the block that is not on disk yet.
   That is accepted: a block is open for a short time, and waiting for the
   cut would not make the caller see the state its rejection was based on.
   Any other operation is left on the block to be answered at the cut.

The block of a user's deployment create therefore holds two core events: one
by the user with the deployment, and one by the primary's node with the
instance. Both are of the time of the block.

After each operation the loop asks `Block.shouldFinalise()`. When the block
is finalised:

1. If the block holds a mutation, the engine seals it (`BlockWriter.Seal`):
   the head of each stream the block wrote takes its new hash, and the row
   of the block is written.
2. The transaction commits. This is the sync.
3. The engine keeps the block as its head (`Head`), with the size of the
   log after it, and publishes the block to every subscriber as one
   `state.Commit` (see [Publication](#publication)).
4. The engine releases the write mutex and answers the channel of every
   operation of the block that was not answered already.
5. A new block takes its place.

`shouldFinalise` is the one place that decides a cut. It answers yes once
the block holds `cutAfter` operations that wrote, and `cutAfter` is 0 outside
tests. So a block is cut after every operation and holds the events of one
operation.

A block can hold the events of several operations. The log, the reducer, the
trees and the publication have no rule that a block holds one: each
operation adds its events to the open block, every operation of a block
writes at the number of the block, the callers are answered at the cut, and
the block is published once. The one change needed to have such a block in
production is the decision in `shouldFinalise`. It is not turned on. The
tests hold the cut through a test seam (`HoldCut` in
`state/export_test.go`), so the operations queued until it is released are
one block (`state/multi_operation_block_test.go`). They check that the
operations of such a block read one time and have each their own events,
that the log
reads back as it was published and verifies, that a replay gives the same
tables, and that a walk written with a block for each operation and with
blocks of several operations leaves the same events and the same rows, apart
from the number of the block. The clock of that walk stands still: a write
is of the time of its block, so the cut decides the time of a write.

Two properties of the loop bear on that decision:

- The loop asks `shouldFinalise` after an operation and at no other time. A
  rule that leaves a block open while the queue is empty holds the block
  open until the next operation arrives.
- The write mutex is held from the first operation of a block to its cut,
  and the callers of the block wait for the cut. An open block holds both.

Further points:

- A block with no mutation, from an operation that rejected or that had
  nothing to do, takes no number, writes no row of the log and publishes
  nothing. Its transaction commits, as every block's does. An operation that
  rejects has touched nothing, so there is nothing to undo.
- The one table an operation writes outside `b.Apply` is the id counter
  (`entity_ids`): `q.NextEntityID` takes an id by an update of its row.
  Since the transaction of an empty block commits, an id taken before an
  error would be skipped. So the rule for an id is the rule for every other
  touch: no error follows it. An operation has two ways to keep it:
  - It takes the id with `q.NextEntityID` once nothing can fail. Most
    creates do, and the session of a user reads the user before it takes
    its id.
  - It needs the id for a check or for a step that can fail, so it reads the
    id with `q.PeekEntityID`, which takes nothing. The reducer moves the
    counter past the id of every mutation it applies, so the apply of the
    create is what takes a peeked id. The two move operations (the checks
    name the clone), the create of a deployment (the volume holder check),
    the create of a secret and the first write of an internal secret (the
    seal is bound to the id) and the create of a grant template (the entity
    is built from the id) do.

  A peek serves one id of a type before its apply. An operation that takes
  several ids of one type before one apply (the grants of a new user) uses
  `q.NextEntityID`, and has no error after the first.
- `Block.Apply` does two things in order: it writes the mutations through
  the block writer (`pq.BlockWriter.Apply`), and it applies them to the node
  projection tree (`Engine.foldApplied`). The block writer reduces each
  mutation into the tables and appends it to the event of its stream, inside
  the block's transaction. The state trees take the mutations at the close
  of the events (`Engine.treesApplied`). The tables are part of the
  transaction and the trees are not, which is why nothing fails after the
  first apply. `pq` has no apply hook.
- `Block.Apply` returns no error and a block holds none. A storage error
  stops the process at the seam of `pq`, and `pq.BlockWriter.Apply` stops it
  for a mutation the reducer refuses, which is a fault of the writer.
- The engine holds the write mutex from the start of the first operation of
  a block to the end of the publication, so a reader of the trees never sees
  a write that is not on disk.
- There are no update triggers: an operation calls what follows from its own
  write.
- Operations are not retried. `pq` has no caches.
- `statetest.AssertBlockMatchesLog` checks in tests that a published block
  is the last block of the log, that it reads back from the log as it was
  published (`pq.Blocks`), and that the trees are the ones a start builds
  from the tables.

##### Publication

A block is published once, after it is on disk and before the write mutex is
released. Every subscriber receives one `state.Commit` for the block
(`Engine.publishLocked`):

```go
type Commit struct {
	Block      *apigen.Block
	LogBytes   int64
	Changes    []statetree.Change
	Projection projection.Changes
}
```

- `Block` is the block as the log holds it. `Block.Meta()` is what
  `Engine.Head().Block` is while the subscribers are called, and
  `LogBytes` is its `LogBytes`.
- `Changes` is the leaves of the state trees the block changed.
- `Projection` is what the block changed in the node projection tree, for
  each node that takes it.

There is one subscription function:

```go
func Subscribe[S, T any](e *Engine, read func() S, project func(*Commit) (T, bool)) (S, chan T, func())
```

- `read` runs once under the write mutex, as the subscriber is registered,
  so the snapshot it returns and the first commit the subscriber receives
  have no block between them.
- `project` runs under the write mutex for each block. It returns what the
  subscriber is sent and whether anything is sent.
- The channel holds `state.SubscriberBuffer` (1,000) values. A subscriber
  whose channel is full has it closed and is dropped. The other subscribers
  are not affected. The browser stream ends when its channel closes, and the
  browser opens a new stream with a snapshot.
- `state.SubscribeBlocks(e)` is the subscription of a subscriber that wants
  the block alone.

| Subscriber | What it takes from a block |
|---|---|
| The browser stream (`webuihandler/state_stream.go`) | `Changes` and the block, for one frame |
| `nodepublisher` | `Projection` and the number of the block |
| `instances.RunSweep` | A wake, when the block put an instance into draining |
| The ACME manager (`acmeissue/manager.go`) | A wake, when the block wrote a deployment, an instance, an attempt, a node or a node status |
| `clusterhandler.RunEvictionWatch` | The block (`SubscribeBlocks`), for a node it marks evicted |

##### The mutation contract

- A rejected operation has touched nothing. All validation comes before the
  first touch. SQL constraints are a backstop and not the check.
- After the first touch nothing fails. The scheduler and the calls an
  operation makes after its write have no error return.
- A failure in the block after that, in a reducer, in the log insert, in the
  seal or in the SQLite commit, stops the process (`Engine.fatal`). The next
  start rebuilds the trees from the tables.
- The engine cannot detect an operation that reports a rejection after it
  wrote. The write is kept and published, and the caller is told it was
  rejected. `TestAnErrorAfterApplyDoesNotUndoTheWrite` records this. The
  operations were read for it on 2026-12-02 with a syntax check (an error
  return after the first apply of a function); the two it found, in the
  internal secret write of the ACME manager, were changed.
- Tests cover the agreement of the tables and the trees:
  `Engine.CheckProjection` compares the trees with a set rebuilt from the
  tables, and `statetest.AssertBlockMatchesLog` calls it.

#### A storage error stops the process

Every statement of `pq` reaches SQLite through one type, `conn`
(`pq/open.go`). An error there calls `Engine.fatal`, which stops the process.
This holds for a read outside a block as well as for a write inside one.

| Error | What happens |
|---|---|
| No row (`sql.ErrNoRows`) | Returned. It is an answer |
| The caller's context ended, on a statement outside a transaction | Returned |
| A lock was not obtained within the busy timeout (`SQLITE_BUSY`, `SQLITE_LOCKED`) | Returned. The statement did not run |
| Any other error from a statement, a scan, a row iteration, the begin or the commit of a transaction | The process stops |
| An error after `Close` | Returned |

- A violated SQL constraint is such an error, so it stops the process.
- An error that an operation reports is therefore a rejection or a missing
  row.

#### The scheduler in a block

The scheduler is part of the store (`state/scheduler.go`,
`state/scheduler_instances.go`). `Engine` holds its state, and `Open` builds
it with the trees: the number of the last block and the time at the start,
and the two maps of the barrier. There is no start of the scheduler and no
`started` flag.

- **The rules run after every operation.** `Engine.processWriteOperation`
  calls `reconcile` on one fixed line, after the operation returned and its
  events are closed. `reconcile` takes the deployments the mutations of the
  operation name (a deployment, an instance, the status of an instance) and
  those the operation marked with `Block.Schedule(ids...)`, and runs every
  rule for each until nothing changes. An operation that names none costs
  one pass over its mutations. It then runs the rules for the deployments
  with a pending instance on a node the block gave room
  ([The resources of a container](#the-resources-of-a-container)).
- **What the rules write is an event of the primary.** The engine opens the
  events of `Engine.Self()` before `reconcile` and closes them after it. The
  instances the rules write are therefore a second event of the block,
  authored by the primary's node, whoever authored the operation. The event
  states the time of the operation (`b.Now()`).
- **The other rules of the primary run in the same event**, before
  `reconcile` and in this order. Each reads the mutations the operation
  wrote, and `nodeEvicted` reads the entity writes of the operation with the
  entity before each (`Block.changes`, which the pathway of entity writes
  records):
  - `challengesReady` moves an ACME attempt to `ChallengeReady`
    ([The reports of an ACME attempt](#the-reports-of-an-acme-attempt)).
  - `invitesUsed` counts a created node on the invite that made it
    ([The request of a node for enrolment](#the-request-of-a-node-for-enrolment)).
  - `attemptsSuperseded` deletes the ACME attempts a certificate made old
    ([The certificate of an ACME attempt](#the-certificate-of-an-acme-attempt)).
  - `nodeEvicted` takes away what a node held when a write moved it to
    `MEMBER_EVICTED` ([Nodes](#nodes)): it finalises every instance on it
    with the ending `NODE_EVICTED` and a closing status, closes the status of the node, deletes its secret
    keyslots, releases its chunk records, and settles the ACME attempts that
    wait for it (`state.NodeDisconnected`). It marks each deployment it
    touched for `reconcile`. The receipt of the eviction holds the node
    alone.
- **A mark with no write** is how an operation has the rules look at a
  deployment it does not write. Three kinds of operation do, and each is an
  ordinary queued operation:

  | Operation | Marks | Queued by |
  |---|---|---|
  | `instances.ScheduleAll` | Every active deployment and every deployment that still has an instance | The primary, once at its start (`runtime.start`) |
  | `instances.SweepDraining` | Every deployment with a draining instance | `instances.RunSweep`: every 2 seconds, and after every block that put an instance into draining |
  | `Engine.RecordApplied`, `Engine.ForgetNode` | Every deployment with a draining instance | A node's report of the map it applied, and the end of a node's session |

- **The barrier is engine state.** A drain decision is in force once every
  node whose routes changed at or after its block has applied that change.
  The engine holds the two inputs:
  - `routeChanged`: for each member node, the number of the last block that
    changed its routes. The engine takes the changes of the projection fold
    at the cut of each block (`Fold.Take`) and stamps the nodes. At `Open`
    every member is stamped with the number of the last block.
  - `applied`: how far each reporting node has applied, as a block number.
    `RecordApplied` and `ForgetNode` are queued operations, authored by the
    primary's node, so the maps are edited on the engine's goroutine alone.
- **The publisher receives the changes.** The engine takes the fold's
  changes once, and hands them to subscribers in `Commit.Projection`.
  `nodepublisher` reads them there and does not call `Fold.Take`.
- **A drain decided in a block is judged in a later one.** The stamps of a
  block are set at its cut, after the rules ran. A decision that changed no
  route is in force at once, and the sweep that `RunSweep` queues after the
  block ends it.
- **Tests hold the rules.** `Engine.HoldScheduler(true)` stops `reconcile`
  from running, so a test can write instances by hand, as the state a start
  would find. It is a test seam in production code, as `OnFatal` is. The
  scheduler tests, the cluster helper of the publisher tests and other
  tests use it.
  `Engine.RouteChanged` and `Engine.DecisionInForce` read the barrier, and
  only tests call them.

A reader of the tree holds the write mutex: it is inside a `Subscribe`
callback or inside `Engine.View`.

Subscriptions are `state.Subscribe(store, read, project)`, described under
[Publication](#publication). The stream handler reads its opening snapshot
in `read`, so no block can fall between the read and the first frame.

The scheduler reads current desired, target and observed rows through the same
transaction and appends immediate target changes there. Startup recovery is
synchronous; acknowledgements and drain deadlines start later transactions.
A drain wait derives from the block and the time in the metadata of the
draining instance (`acceptance.block_seq`, `acceptance.time`), with a fresh
conservative timeout for drains found at startup. The projection tree is edited
inside the transaction; pruning, map assembly and network delivery remain outside it. Sidecars retain independent locks and streams.

#### Snapshot and observed state

Space 0 plain values and assets never reach a client:
`authz.SystemSpaceAllows` refuses every plain value and asset request in
space 0, so no scope takes those lists, and a deployment can neither be
created in space 0 nor reference a space 0 value. A secret of space 0 is sent to a user with
`secret:view` at the cluster level, without its value. That is where
OpenDeploy keeps its own key material, under the name prefix `internal.`,
beside the cluster admin's own secrets (see [secrets.md](secrets.md#space-0)).

An `AcmeIssuanceAttempt` (type 27) is under no space. A user sees the
attempts of a hostname when the user holds a deployment whose current version
has an ACME route for it. The index of the trees holds the hostnames of each
deployment (`DeploymentFacts.AcmeHostnames`), and a deployment write computes
each scope again, so a user who gains a route for a hostname receives its
attempts in the frame of that write.

Pins are typed pairs of the stable entity id and `value_version`
(`SecretRef`, `PlainValueRef`, `AssetRef`); reveal and content download address
the same pair. Inside the backend the three share `apigen.ValueRef{ID,
Version}` (`Ref()` on each typed ref) as a cache key and parameter type; it
is never a wire message. The header of a
deployment mutation states the version the write makes, so a consumer of the
log needs nothing but the mutation to know the version of a deployment. The
value version of a value is not in the log: the reducer counts it from the
contents ([The value version](#the-value-version)). A removal is a delete
mutation in the block, a row of kind 3 in the log, and a removed path in a
frame. The state the tables hold (`pq.SnapshotAll`) and the view state
(`pq.ViewSnapshot`: every version of a value that is not deleted, the
versions and the instances of a deployment that its marks select, including
those of a deleted deployment while an instance of the view state pins them)
are functions of the log; the `state` tests hold both equal to those of a
rebuild from the log.

The status collections hold one row per parent in
`scheduled_instance_status`, `node_observed_status` and
`node_reported_status`. An observed write is a write
operation like any other. A status is a version of the statuses of its
parent ([The version](#the-version)): the reducer writes it as the row of
its parent, whatever the row held, and the row carries the `WriteMetadata`
of the write, with the node that reported it as the author. `updated_at` is
the time the node observed the status, in nanoseconds. The reducer orders
nothing by it. The reported tree holds the row as the version it is, so a
browser takes each status leaf as it arrives and compares no clock.

The node that runs an instance numbers its statuses, and the primary takes
them as writes of that node ([Status reports](#status-reports)). The
node of the primary states them the same way
([The node of the primary](#the-node-of-the-primary)).

Every status an instance or a node had is state. The reducer copies the row
it wrote into `scheduled_instance_status_history` or `node_status_history`
under the version of the write as its number `n`. The numbers of a parent
run from 1 with no gap, and the last row of a history is the latest
status. `ListInstanceStatusHistorySince`,
`ListInstanceStatusHistoryOfDeployment` and `ListNodeStatusHistorySince`
read these tables, and no rule prunes a row of them. An empty
payload with a fresh clock clears the visible status, and the browser holds
no status for a leaf with nothing observed.

A status belongs to its instance. A report for an instance that is not in
the tables at the close of its event is not state and leaves no row
(`reduction.close`), and a delete of an instance removes its statuses. An
operation checks that the instance exists before it writes a report, and
v0.0.641 removed from the log of an earlier format each report that gave
its parent no status
([A log that a conversion wrote](#a-log-that-a-conversion-wrote)). So no log of this
format holds a write of a status that is in no history table. The reported
tree holds a status only for an instance the core tree holds.

A status is taken for an instance that is not finalised (`nodeAccess.Runs`
reads the instance with `GetInstance`). Every such instance is in the view
state, so a frame carries the status.

#### Sidecars, grants, and visibility

Backup, ingress diagnostics, and secrets status publish through their owning
components, without the core lock or a block number. Each sidecar message replaces
that component's value. The stream sends the sidecars in its first message,
before the snapshot. The first block frame of a connection keeps the
client's sidecars unless the message holds a replacement.

Node access is the one sidecar derived from core state. `NodeAccessList`
holds, for every node the viewer may see, the visible spaces the node may
run under the [node access policies](../product/deployments.md#node-access-policies).
Space 0 holds no deployment, so no node runs it (`nodeaccess.RunSpaces`). It exists because the
policies themselves are gated by `access:view` while anyone who places a
deployment needs their outcome. The stream computes it for each connection
(`viewscope.NodeAccess`) and attaches it to the opening message and to the
message of each block that can change a scope. A list equal to the last one
sent is left out. A message may hold `node_access` and no block frame.

Agent sessions and user sessions are entities of the core tree, not
sidecars. Every create, approval, token claim, status change, and revocation
is a write operation that writes the session's latest document as an
`AGENT_SESSION` or `USER_SESSION` mutation, whose entity id is the id of the
session's row. The row carries the `WriteMetadata` of its last write. A session is under its user
in the tree, and a scope takes the viewer's own branch. The token hash is
cleared by `statetree.Public`. No write deletes a session: the tree holds
every session and grows unbounded, deliberately. Up to v0.0.643 the
rejection of a user deleted the user and its sessions, and the log of a
cluster of such a release holds those deletes.

#### The write log

The log is a sequence of blocks (`pq/blocks.go`, the same in storage
formats 5 and 6). A block
is what one cut wrote: the events of each stream it writes, and the head of
every stream after it. Today a block holds the events of one operation. The
types are `Block`, `StreamBlock`, `WriteEvent`, `EventHeader`, `Mutation`,
`StreamHead`, `BlockSeal` and `BlockMeta` of `api-contract/model/events.proto`
([A block](#a-block)), which follow `datamodel/block/block.dm`.
The storage that is to replace SQLite is discussed in
[event-log-storage.md](../future-work/event-log-storage.md).

| Table | Holds |
|---|---|
| `blocks (block_seq, epoch, time, core_write_seq, core_hash, reported_write_seq, reported_hash)` | One row for each block: a `BlockMeta`. `time` is the primary's clock at the block. The four columns after it are the seal: the head of each stream after the block |
| `core_write_events` and `reported_write_events` `(write_seq, block_seq, author_kind, author, session_kind, session_id, author_time, operation_group)` | The events of one stream, numbered by `write_seq` from 1 with no gap. An event holds no time of the primary: its block does |
| `core_write_event_mutations` and `reported_write_event_mutations` `(write_seq, idx, entity_type, entity_id, kind, version, source_id, payload)` | The mutations of an event, with the primary key `(write_seq, idx)` |

The log tables have no foreign keys. A row is never updated or deleted, and
there is no compaction.

- **Streams.** The stream of an entity type is fixed (`pq.StreamOf`). The
  reported stream holds the instance statuses, the node statuses and the
  three chunk records. The core stream holds every other type, the user
  sessions and agent sessions included. A sessions stream is not built:
  the user decided on 2026-12-02 that sessions are part of core.
- **The block number.** `block_seq` is the number of a block and the one
  number of a write: the `block_seq` in the metadata of an entity, of a
  frame and of a node projection. The first block is 1 and the numbers have
  no gap, in a converted log as in a new one. `pq.LastBlock` is the last
  block without its events and `pq.LastBlockSeq` its number. There is no
  counter table.
- **The epoch** is 1 in every block (`pq.Epoch`).
- **The genesis** is block 1 of a cluster: the two built-in spaces, the
  built-in node access policies, the built-in grant templates and the
  built-in grant, the default space domain policy and the
  node of the primary (its identifier, name, underlay address, WireGuard
  public key and the primary role; node 1), as one event authored by the
  root key. `pq.CreateCluster(dbPath, primary)` creates the database and
  writes it, with no engine, and refuses a file that holds a database. The
  installer is its one caller outside the tests. `pq.Open` writes no block.
  Every other write of the installer goes through the engine, which is the
  node of the genesis from its first operation.
- **A stream a block does not write** has no event row for the block, and
  the seal repeats the head of the block before.
- **An event** is the mutations one author wrote to one stream in one
  operation. `write_seq` numbers the events of a stream. A `StreamBlock`
  does not state it: the first event of a block takes the number after the
  head of the stream in the seal of the block before, and each event takes
  the next.
- **`idx`** is the position of a mutation in its event.
- **`kind`** is the `MutationKind` (1 create, 2 update, 3 delete, 5 clone),
  `version` the version the write makes, `payload` the encoded
  `CoreEntity` (NULL for a delete), and
  `source_id` the source of a clone (0 on every other row). Decoding a row
  is an error when the kind is none of the four, and when a row that is not
  a clone names a source (`decodeStoredMutation`).
- **The header of an event** is the header of its author
  ([The author of a write](#the-author-of-a-write)). `author_kind` is 1 for
  a user, 2 for a node, 3 for the root key, 4 for a user invite, 5 for a
  user recovery, 6 for a node invite, 7 for a service account and 8 for an
  agent session invite. `author` is the id of the user, the
  node, the invite, the recovery, the account or the `RootKey`, and 0 for the root key of
  the genesis block and for every event of the root key that a release up to
  v0.0.643 wrote. `session_kind` is 0 for a write
  made in no session, 1 for a user session and 2 for an agent session, and
  `session_id` is the id of the session entity. An event the conversion
  made from the write of an agent has `session_kind` 2 and `session_id` 0:
  the old log did not record the session. `author_time` equals the time of
  the block.
- **The hash of a stream** is SHA-256 over three levels:
  `mutation = H(H(header), H(body))`,
  `event = H(header, the hash of each mutation, H(signature))` and
  `stream = H(the stream hash before the block, the number of the stream's
  field in Block, block_seq as 8 bytes, the time of the block as 8 bytes,
  the hash of each event)`. The time of a block is so under the hash of
  each stream the block writes. A header
  is the encoding of its message (`EventHeader`, `MutationHeader`), a body
  is the payload as stored, and the signature of an event, which is not
  built, is the empty byte string. The head before the first block is
  `write_seq` 0 and 32 zero bytes. The version of a mutation is in its
  header, and the operation group of a write is in the header of its
  event, so both are inside the hash. A group of 0 is not encoded, so the
  header of an event written before groups has the bytes it had. Format 5
  held the place of a signature in each mutation
  (`mutation = H(H(header), H(body), H(signature))`,
  `event = H(header, the hash of each mutation)`), and the conversion to
  format 6 in v0.0.641 wrote every seal again
  ([Format version](#format-version)). Format 6 held the time of the
  primary in the header of each event, as its field 1, and no time in the
  hash of a stream beside it; the conversion to format 7 moves it to the
  block and writes every seal again
  ([Storage format 7](#storage-format-7)).
- **What the log does not hold**: a state root, a signature and a protocol
  version. Nothing outside the database holds a hash yet, so a later
  conversion can compute the hashes again.

The block writer (`pq.BlockWriter`) writes a block inside one transaction,
with the entity rows:

| Function | What it does |
|---|---|
| `q.OpenBlock(last, time)` | Opens the block after `last`, a `BlockMeta`, at `time` on the primary's clock |
| `Begin(header)` | Names an author. The first mutation the author writes to a stream opens its event of that stream |
| `Apply(ctx, mutations...)` | Reduces each mutation into the entity tables and appends it to the event of its stream. It returns each mutation as the log holds it, with the metadata its entity holds after it (`[]apigen.Applied`) |
| `End(ctx)` | Closes the events of the author: the reducer closes |
| `Empty()` | Reports whether the block holds no mutation |
| `Seal(ctx)` | Sets the hash of each stream the block wrote, writes the row of the block and returns the `apigen.Block`. It refuses a block with no mutation |

The readers:

| Function | Reads |
|---|---|
| `pq.Blocks(after, upTo)` | The log as the stream of blocks, each with its events and its seal |
| `pq.StreamBlocks(stream, afterWriteSeq, limit)` | One stream alone: for each block that writes it, its events and the head of the stream after the block. It reads the event tables of no other stream. A block is returned whole, so the last one may hold events past the limit |
| `pq.LastBlock()` and `pq.LastBlockSeq()` | The last block without its events (`BlockMeta`), and its number. A log with no block is at 0 with the empty seal |
| `pq.LatestMutation(type, id)` | The newest logged mutation of one entity, through the `(entity_type, entity_id, write_seq)` index of its stream |
| `pq.VerifyLog()` | Every block against its seal: the blocks and the events of each stream numbered with no gap, and each hash chained from the first block. Nothing calls it at start. The tests call it |
| `pq.LogBytes()` | The size of the log, from the table `log_size` |

The size of the log is the bytes of every block, each as a record of a
file of blocks before compression ([backup.md](backup.md#the-file-format)):
the size of one file that holds the whole log.

- The table `log_size` holds it in one row. The write of the row of a
  block adds the size of the block in the same transaction
  (`pq.insertBlock`, which `Seal` and `AppendBlocks` call), so a restore
  counts each block it appends.
- `state.Engine` reads the size at a start and adds the size of each block
  it seals (`Engine.Head().LogBytes`). A `state.Commit` carries it as
  `LogBytes`, and the event stream sends it to a cluster admin in each
  block frame.

The entity tables hold the state trees: a row for every entity that is not
pruned ([State trees](#state-trees)). They are a function of the log, and a
replay of the blocks builds them again. Production code reads the log
tables in three places: a replay (`RebuildFromLog`), the backup
(`WriteBlocks`, [backup.md](backup.md)), and the read of the last block at
start (`LastBlock`). `pq.Blocks`, `pq.StreamBlocks`
and `pq.LatestMutation` have no other caller but the tests. No write path
and no read endpoint reads the log tables: what a rule or a page needs of
the past is state, in a table.

The prune rules are part of the fold:

| Entity | Pruned |
|---|---|
| A deployment, each version of it, an instance, a status of an instance | Never. A deleted deployment has no current row. Its versions stay, and the last is the version that deleted it |
| A node, a status of a node | Never. Eviction is a status of the node |
| A status reported for an instance or a node that is not in the tables at the close of the event | At once. It leaves no row |
| A secret, a plain value or an asset | By its delete, with every version of it |
| An entity of any other kind | By its delete |

A prune rule states its condition by the **class** of an entity. The
classes are part of the protocol with the rules. The fold puts every
entity, and every version of one, in one class, and the count leaves of
the trees state how many each class holds ([State trees](#state-trees)).
A class in italics is what the fields of the count leaf leave of its
total. No rule prunes by a class today.

| Entity | Class | What is in it |
|---|---|---|
| A deployment | `reconciling` | A deployment that is not deleted |
| | `deleted` | A deleted deployment |
| A version of a deployment | `reconciling` | The current version of a deployment that is not deleted, and each version an instance that is not final runs |
| | *history* | Any other version of a deployment that is not deleted |
| | `deleted` | Any other version of a deleted deployment, the version that deleted it included |
| An instance | `reconciling` | An instance that is not final |
| | `finalised` | A final instance of a deployment that is not deleted |
| | `deleted` | A final instance of a deleted deployment |
| A status of an instance | `latest` | The latest status of an instance that is not final |
| | *history* | An earlier status of an instance that is not final |
| | `finalised` | A status of a final instance of a deployment that is not deleted |
| | `deleted` | A status of a final instance of a deleted deployment |
| A node | `reconciling` | A node that is not evicted |
| | `evicted` | An evicted node |
| A status of a node | `latest` | The latest status of a node |
| | *history* | An earlier status of a node |
| A secret, a plain value or an asset | `reconciling` | A value that has a pinned version |
| | *unreferenced* | A value no version of which is pinned. Its delete prunes it at once with its versions, so it has no class `deleted` |
| A version of a secret, a plain value or an asset | `reconciling` | A version that is pinned |
| | *unreferenced* | Any other version, the latest included |
| A grant | `reconciling` | A grant that is not disabled |
| | *disabled* | A disabled grant |
| A grant template | `reconciling` | A template that a grant which is not disabled applies |
| | *unused* | Any other template |
| The system config, a network, space domain or node access policy, a space, a store reset | `reconciling` | Every one |
| An entity of any other kind | *held* | Every one. Nothing is reconciled against it |

Every type also has the class `pruned`: what a prune rule removed.

- An instance of a deleted deployment that is not final is `reconciling`,
  and so are the version it runs and its latest status (`latest`): a node
  still runs it.
- A version of a value is pinned when a deployment version of the class
  `reconciling` names it, or the cluster settings do. A pin of an older
  deployment version that no instance runs does not count.
- No rule may prune a value because nothing references it.
- The instances of the view state are the class `reconciling`, and the
  statuses of the view state of an instance are the class `latest`. A
  `finalised` instance is in the tables alone.
- The count of what a rule removed is kept in `pruned_counts`
  ([State trees](#state-trees)).

A deleted secret keeps no row, and its sealed bytes stay in the blocks that
wrote them. Removing them from the blocks, or destroying the key that
unseals them, is not built.

`asset_store` is not state of a tree: it is node-local placement state
reconciled from the asset root and S3, and asset content itself lives
outside the database.
The `entity_ids` counters are maintained by the reducer too, and they are
state: a rule that asks whether a cluster ever held an entity of a type
reads the counter (`PeekEntityID`). The log is
never updated, deleted from, or compacted. The conversions of the storage
format up to v0.0.644 wrote it again at an upgrade (see
[Format version](#format-version)). Payloads evolve under one rule: a
`CoreEntity` field is never renumbered or retyped, a removed field reserves
its tag, and an added field takes its default from the reducer when an older
payload lacks it (the reducer may read a reserved old tag during a
transition). The log is the only durable truth. `pq.Open` checks the format
version before it applies the schema (see [Format
version](#format-version)), so a refused database goes back to the release
it came from unchanged. Every read of an entity, of its versions and of
its history comes from the entity tables.

Every entity type is a **reduced type**: its tables are maintained by the
reducer (`reduction` in `pq/materialise.go`, dispatching to a `reduce<Type>`
per table beside its reader), the one place that maps a payload to columns.

- **One mutation.** `reduction.reduce` refuses a mutation with no kind, a
  clone whose source is 0 or its own id, and a change with no payload. It
  reads the metadata of the row before the write, counts the version of a
  write that states none ([The version](#the-version)), writes or
  removes the rows, and returns the `WriteMetadata` of the write. It moves
  the `entity_ids` counter past the id of the mutation. A status has the id
  of its parent and moves no counter.
- **The close of an event.** `reduction.close` runs at the end of each
  event. It marks the view state of each deployment the event touched
  (`markDeploymentView`), and it removes the statuses of an instance or of
  a node that is not in the tables. The marks are not set inside an apply.
- **A live write and a replay run the same code.** The block writer closes
  the events of an author when the engine ends them, the core event and the
  reported event together. A replay (`pq.RebuildFromLog`) takes the blocks
  in order, and in each block the events of the core stream and then the
  events of the reported stream, and closes after each event.
- **`RebuildFromLog`** empties every materialised table and the `entity_ids`
  rows of the reduced types, and replays every block in pages. The tests
  assert that it reproduces the live tables
  (`TestARebuildFromTheLogGivesTheTablesTheWritesMade`,
  `statetest.AssertRebuildReproducesSnapshot`). `opendeploy primary
  rebuild-tables` runs it as an operator repair while the primary is
  stopped.

The writers of a reduced type return mutations only. A converter takes the
kind of the change and the entity (`pq.SecretMutation(kind, id, secret)`,
`pq.SpaceMutation(kind, space)`, `pq.UserMutation(kind, user)`,
`pq.NetworkPolicyMutation(kind, id, policy)`,
`pq.SpaceDomainPolicyMutation(kind, id, policy)`,
`pq.NodeAccessPolicyMutation(kind, id, policy)`,
`pq.AuthzGrantTemplateMutation(kind, template)`, `pq.AuthzGrantMutation(kind,
id, grant)`, `pq.DeleteMutation(type, id)`, ...). A writer allocates ids
through `pq.NextEntityID` (`entity_ids (entity_type, next)`, which the
reducer also moves forward so an id is never reused; builtin template ids 1
and 2 are fixed and seeded first), and `b.Apply` materialises its mutations
as it appends them to the log.

Shape for the values: an identity row per live entity (`secrets`, `configs`,
`assets` with `space_id`, `directory_id`, `key`, the newest `value_version`
and `metadata`, the `WriteMetadata` of the last write, whose `created_time`
the reducer keeps across every later write), a version row per value write
(`secret_versions`, `config_versions`, `asset_versions`, primary key
`(entity id, value_version)`, each with the metadata of the write that made
it; an existing pair is never rewritten), one row per directory
(`value_directories`, `asset_directories`), and two namespace tables
(`value_keys`, `asset_keys`: indexed by `(space_id, parent_id, key)`,
unique `(kind, id)`) that resolve a sibling key across secrets, plain
values, and directories. Sibling uniqueness is a law the writers check and
no table constraint: it holds at the end of a write event and not between
its mutations. A delete removes the identity, its
versions, and its key; pinned references to a deleted value no longer
resolve, which the delete guards (reference-in-use checks) already prevent.
The snapshot emits a value as one entry per version row in version order
carrying the identity's current name, directory, and space with that
version's value; the newest entry carries the metadata of the identity row,
older entries the metadata of their version row.

Shape for the latest-only reduced types: one row per live entity keyed by
its id (`spaces`, `users`, `network_policies`, `space_domain_policies`,
`node_access_policies`, `authz_grant_templates`, `authz_grants`,
`node_profiles`, `service_accounts`, `instance_sessions`) holding the payload's facts as columns (a document blob
where the payload nests one: the `UserAuthentication`, the `NetworkPolicy`,
the `SpaceDomainPolicy`, the `NodeAccessPolicy`, the
`AuthzGrantTemplateSpec`, the whole `AuthzGrant`, the whole `NodeProfile`)
plus `metadata`, the `WriteMetadata` of the last write; the payloads carry
no author, so the author of a row is the author of the event that wrote it.
The snapshot emits each as one entry. `GetSpace`, `GetUserRow`,
`GetNetworkPolicy`, `GetAuthzGrantTemplate`, and `GetAuthzGrant` return
`sql.ErrNoRows` for a deleted entity. A delete prunes an entity of these
types. Nothing writes one of them again at a start that the genesis or a
user wrote: the default domain policy is in the genesis, so one an operator
deleted stays deleted. The built-in node access policy, grant templates and
grant are in the genesis too, and no start writes them: up to v0.0.643 a
start brought each to the definition of its release, and a release that
changes a definition now brings a migration.
`pq.NetworkPolicyEvent` is the backend's row view of a live policy: the
`WriteMetadata` of its last write plus the payload.

The chunk records (`LogChunk`, `DeploymentMetricsChunk`, `NodeMetricsChunk`,
entity types 24 to 26) are latest-only reduced types in `log_chunks`,
`deployment_metrics_chunks`, and `node_metrics_chunks`. Every write
of a record is authored by the primary's node: the sync of what a node
listed (`chunks.Sync`) and the archived mark (`chunks.markArchived`). They are
the one entity class no browser receives: `Snapshot` leaves them out,
`SnapshotAll` includes them for the rebuild checks, and no scope takes their
lists of the reported tree. Evicting a node releases its records in the
block of the eviction. The records and their writers are described in
[chunk-archive.md](chunk-archive.md).

#### Sessions, resets, keyslots, root keys, and the system config

Sessions, Nix store resets, keyslots, root keys, and the system config are reduced
rows too: `agent_sessions` and `user_sessions` keyed by an id from
`entity_ids` with `session_id` unique (the id inside the token; the payload
carries both as `id` and `session_id`), one row per
session whose `status` or `revoked_at` the writer rewrites in place inside
a write operation, where the state-machine guards live (a pending agent session is
approved once, an approved one claims its token once, a revoked one stays
revoked), with the column `invite` of `agent_sessions` holding the agent
session invite a request followed, 0 for none; `agent_session_invites`
keyed by an id from `entity_ids`, one row for each `AgentSessionInvite`
(entity type 36) with the entity as `data_blob` and its `user_id` as a
column; `nix_store_resets` keyed by an id with `repo` unique, a repeat
request an update of the same row; `secret_keyslots` keyed by an id from
`entity_ids` with `(kind, node_id)` unique, the payload's `wrapping`
(`machine_key{node_id}`, or `former_root_key{kdf_salt}` in the log of a
cluster of a release up to v0.0.643) stored as the `kind`,
`node_id`, and `kdf_salt` columns, with node eviction emitting a delete per
slot of the node (`NodeSecretKeyslotDeletes`); `root_keys` keyed by an id
from `entity_ids`, one row for each `RootKey` (entity type 35, at `cluster /
root_keys / <id>`, `[1, 10, id]`) with the entity as `data_blob`, the
revoked ones included, since a rotation revokes a root key and nothing
deletes one ([secrets.md](secrets.md#the-root-key));
`system_config`, a single row with id 1 (`SystemConfigEntityID`) whose
revision is the block of its last write (`pq.SystemConfigRevision`). None of
these rows is garbage collected. Every mutation keeps the whole document, so
the write log alone replays each entity's history. The id of a session row
is what the header of an event names as its session (`EventSession`).

#### Nodes, deployments, and instances

`nodes` is one row per node keyed by its entity id (`NextEntityID`), with
the operator and reported facts as columns (`roles` and
`host_addresses` as JSON lists, `underlay_address`, `wg_public_key`,
`enrolled_time`, `invite`, `architecture` as its enum number with 0 for
none, `capacity` as the encoded `NodeCapacity` or NULL, `reported_agent`
as the encoded `RunningRelease` or NULL, `software` as the encoded
`NodeSoftware` or NULL, `profile` with 0 for none, `metadata`) and
`identifier` unique. The schema creates the table in this form, and so does
the conversion to format 7 ([Format version](#format-version)).
`CurrentNode` is the row
joined with `node_observed_status`. A writer states the whole node with
`pq.NodeMutation(kind, node)` (`pq.NewNode` allocates the id of a create);
nothing is written until `b.Apply` reduces it, so a writer that needs the new
row after building it uses the value it built rather than re-reading, with
the metadata `b.Apply` returned. `invite` is the node invite the request of
the node followed, and 0 for the node of the primary and for a node of a
release before invites. `node_invites` is one row for each node invite, with
its token hash, its limit, the count of the nodes it made, its expiry and
the time it was revoked (`pq/node_invites.go`).

- A node holds no time of a request. Releases up to v0.0.643 held the
  time of the open request and the time of the newest request on the node
  (`enrollment_requested_at` and `last_enrollment_requested_at`, fields 3
  and 6 of `Node`). A request is now the create of its node, so the time of
  the request is the created time of the node.
- The conversion to format 7 drops the bytes of fields 3 and 6 from every
  payload of a node the log holds.
- A cluster is assumed to hold no open request when it is upgraded. A
  machine that waited on the enrollment listener of the old release is
  installed again with a node invite.
`pq.NodeEvent` is the backend's row view (`WriteMetadata` plus `Node`).
`node_observed_status` and `node_reported_status` hold the latest status
of each kind, and `node_observed_status_history` and
`node_reported_status_history` every status the node had
([Snapshot and observed state](#snapshot-and-observed-state),
[The statuses of a node](#the-statuses-of-a-node)).

`deployments` is the current row of a deployment that is not deleted
(`space_id`, `name`, `version`, `metadata`) and
`deployment_versions` holds one row for every version of every deployment
(`(deployment_id, version)` primary key, the `Deployment`
blob, each row with the metadata of its own write, never rewritten). The
version of a row is the version the write made, which the reducer counts
(`authorship.version`: a new deployment is version 1 and every later write
adds one), so a payload never carries it. The header of the logged mutation
states it. No rule prunes a version. A deleted deployment has no current
row and keeps every version, and the last is the version that deleted it:
a row with an empty document and `deleted = 1`. The column `in_view` marks
the versions of the view state: the current version, each version an
instance that is not final pins, and the version that deleted a deployment
while another version of it is in the view state. Every read goes through
`deployment_versions` and returns a
`DeploymentRecord` whose metadata is the row's
(`scanDeploymentRecord`): `GetDeploymentVersion` for any version,
`GetLatestDeployment` and `ListActiveDeployments` joined with `deployments`
(both return nothing for a deleted deployment, which callers already
treated as absent), `ListViewVersionsOf` and `ListViewDeploymentVersions`
for the view state. `ListDeploymentVersions` is every version of one
deployment in order, with the version that deleted it as the last one,
`deleted` set and the document it removed, and
`ListDeletedDeployments` is the last version with a document and the version
that deleted it (`pq.DeletedDeployment`) for each deleted deployment, newest
deletion first. Writers build a document and no record:
`pq.DeploymentMutation(kind, deployment)` for a create, `q.DeploymentUpdate`
for an update (it reads the current row and returns the document of the next
version, or `ErrDeploymentUnchanged` when no facet differs), and
`pq.DeleteMutation` for a delete;
`pq.BuildDeploymentUpdate` serves the reference rewrite. The record of a
write is what `b.Apply` returned (`Applied.DeploymentRecord()`).
`Deployment` is
`{id, name, space_id, spec, scheduling, volume_id?}` and carries no counter; the
version is in the metadata on the wire, and every change bumps it. The name,
the space and the scheduling are fixed at creation; an update changes the
spec, the running flag or the restart generation.

`scheduled_instances` is one row for every instance a deployment had
(`deployment_id`,
`deployment_version`, the payload's `deployment{deployment_id, version}`,
`node_id`, `instance_ordinal`, `state`, `pending_resource`, `ending`,
`metadata`) with the `(deployment_id, instance_ordinal, id)` and `node_id`
indexes and the partial index of the instances of a node that are not
finalised. No rule
prunes an instance, and its latest status and the statuses it had stay with
it. The instances of the view state are those that are not final, so an
instance has no mark. `ending` is how a final instance ended
(`InstanceEnding`), stated by the write that finalises it:

| `ending` | The write |
|---|---|
| `CONFIRMED` | The scheduler finalises an instance at `TERMINATE` whose node reported that the runner stopped (`finalizeStopped`) |
| `NEVER_PLACED` | The scheduler finalises a pending instance, or an eviction finalises one |
| `NODE_EVICTED` | An eviction finalises an instance its node was given (`evict`). Nothing confirmed that it stopped |

The reducer writes `CONFIRMED` for a write that finalises an instance and
states no ending, which is every such write of a release up to v0.0.650
(`reduceInstance`). Nothing ends an instance at `TERMINATE` whose node does
not report: it stays at `TERMINATE`, with its share of the capacity of the
node, until the node reports or is evicted.

The reducer marks the versions of the view state at the close of an event,
once per deployment the event touched (`markDeploymentView`): a version
that is neither current nor pinned by an instance that is not final leaves
it. No version returns to
the view state, and no row is removed. The marks at the close of an event
are a function of the marks before it and the rows after it, so a replay
that closes after each event, as a live write does, gives the same marks.
The scheduler builds an instance in memory (`newInstance`; the id comes
from `NextInstanceID`) and writes a create or a change of state as
`pq.InstanceMutation(kind, instance)`. `ListAllInstances` is every row,
`ListNonFinalInstances` and `ListNonFinalInstancesForDeployment` are the
view state,
`ListInstancesOfDeployment` is every instance of one deployment, and
`ListInstancesForNode` is every instance a node was given. `GetInstance`
returns any instance, so the subscriber of a block that finalizes an
instance reads the row the block wrote. The node publisher
(`app/primary/nodepublisher`, the feed behind the cluster sessions) does not
read the tables for it: the projection fold in the store holds the pinned
deployment version while any live instance pins it and removes the instance's
leaf from the node's branch of the projection tree. The node derives a
`FINALIZED` row from the leaf it held, so the worker hears that the instance ended and drops
its ingress routes. A session receives one `NodeProjection` at its head, complete, and one
for each block that changed a path of the tree its node takes,
carrying only what changed; a status write advances the publisher's applied block and
the status version the fold holds for the instance, and sends nothing. `pq.InstanceEvent` is the backend's row view (`WriteMetadata` plus
`Instance`); the message of that name is gone.

The snapshot (`pq.SnapshotAll`, `pq/snapshot.go`) reads every type from its
tables in a fixed type order, as `apigen.EntityRow` values: a deployment as
one entry per version row in version order, each with the metadata
of that row, and with `Deleted` set on the row that deleted a
deployment; a value
as one entry per version row; an instance, node, the latest status, and every
latest-only type as one entry with the metadata of the row. Tests compare it
with the state the log rebuilds. `pq.ViewSnapshot` is the same reading of
the view state, and the state trees are seeded from it (`Trees.seed`). The
`<db>.pre-materialise` and `<db>.pre-datamodel-conversion` copies that
releases before v0.0.616 left beside the file can be deleted.

#### Format version

The storage format is recorded in the `format_version` table (one row,
id 1; `pq.DataModelFormatVersion` is 7). `pq.Open` checks it before
applying the schema (`pq/format_version.go`). The schema files create every
table in its final form: there is no `migrations.sql`, and a change of the
form of a table is a conversion of the storage format. A table that a later
release of the same format adds is created by the open, with no step of the
format. A column that a later release of the same format adds, with a
default that every existing row takes, is added by the open as well
(`pq.addedColumns`: `pending_resource` of an instance and `runner_devices`
of a status, since v0.0.647, and `ending` of an instance, since the release
after v0.0.650). An added column can state a fill, which the open runs once
when it adds the column: the fill of `ending` states `CONFIRMED` on every
final instance the database holds.

The open of the release after v0.0.650 also removes
`scheduled_instances.in_view` with its index
(`pq.dropInstanceViewMarks`), in one transaction: a version that only a
final instance held in the view state leaves it, and then the column goes.
It is the one change of the form of a table that is made with no step of
the format. A release up to v0.0.650 does not start on a database that
this open changed: its schema makes an index on the column that is gone.

| What the database holds | What the open does |
|---|---|
| No tables | The open panics: the installer creates the database of a cluster (`pq.CreateCluster`, which applies the schema files, stamps 7 and writes the genesis block) |
| Tables and no row, or a row below 7 | The open panics and names v0.0.644 as the release to start first |
| A row of 7 | It is opened |
| A row above 7 | It was written by a newer release. The open panics and says so |

v0.0.644, v0.0.641 and v0.0.638 are required releases: every cluster
starts each once, in order, before it starts a later release. v0.0.641
converts a database of format 4 or 5 to format 6 and a worker database to
format 4, and it writes `machine.id`. v0.0.644 converts a database of
format 6 to format 7 and a worker database to format 5. The code for a
database or a node that never started a required release is removed in the
release after it ([Required release v0.0.644](#required-release-v00644),
[Required release v0.0.641](#required-release-v00641),
[Required release v0.0.638](#required-release-v00638)). A database from
before v0.0.616 starts v0.0.614, v0.0.615, v0.0.616, v0.0.638, v0.0.641,
v0.0.642 and v0.0.644 in turn. v0.0.642 is in the list for a cluster that
ran Litestream ([backup.md](backup.md#what-litestream-left)).

The secondary keeps its own version, 5, under the `local_kv` key
`format_version` (`sq/format_version.go`). Its open refuses a value below
5, naming v0.0.644, and a value above 5, and takes an empty database to 5.
Format 4 keys `scheduled_instance_status` by instance and `version`
([Status reports](#status-reports)). Format 5 has no cache of instances
(`local_scheduled_instance_cache`) and holds the id of the node under the
`local_kv` key `node_id`. A release after v0.0.645 adds the `local_kv` key
`node_status_held` with no format step
([The statuses of a node](#the-statuses-of-a-node)). The instances a node runs are held in memory by its reconciler and come
from the first snapshot
([The node of the primary](#the-node-of-the-primary)).

The cluster protocol is 21 (`apigen.ClusterProtocolVersion`): a node
states its statuses as writes of versions, and a snapshot states the
version of the latest status the primary holds in place of its time. On 20
a node sent the versions as a `status_batch` that the primary did not
answer. On 19
a node sent one `InstanceStatus` in `status_write` (field 1 of
`MsgToPrimary`, now reserved) and the primary ordered the reports by
`updated_at` (see [Cluster transport](#cluster-transport-mtls-listener)).

What each format brought:

| Format | Written by | What it brought |
|---|---|---|
| 3 | v0.0.636 to v0.0.638, by conversion | A grant is an entity that selects its users, and the global rule is gone (entity type 14 and entity ref target 11 are retired) |
| 4 | v0.0.636 to v0.0.638 | A deployment, a secret, a plain value and an asset have one space in every logged payload. The space of an instance (`Instance.space_id`, field 5) and the spec version columns are gone |
| 5 | v0.0.639, v0.0.640 | The log as blocks, with a table of events for each stream ([The write log](#the-write-log)). The metadata of a write as one `metadata` column of every entity row ([Write metadata](#write-metadata)). The author of every write as a kind, an id and a session. The delete of a deployment as its next version. The entity position of a rule limited to deployments. The reason of a crash in the status row of an instance. A status on a user, no kinds of a user session and no master password ([auth.md](auth.md)), with the user invite (28) and the user recovery (29) as new entity types |
| 6 | v0.0.641 to v0.0.643 | See below |
| 7 | v0.0.644 | No system deployment, and the time of the primary in the block in place of the header of each event ([Storage format 7](#storage-format-7)) |

Format 6 does these things:

- It prunes no version of a deployment, no instance, no status and no
  deleted deployment. Format 5 removed from the entity tables a version
  that nothing pinned, a final instance that a newer one replaced, the
  instances of a deleted deployment, and the status of each such instance.
- It marks the rows of the view state (`in_view` on `deployment_versions`
  and `scheduled_instances`). The marked rows are the rows format 5 kept.
- It holds every status an instance or a node had
  (`scheduled_instance_status_history`, `node_status_history`).
- It holds a status as a version. The write of a status states its version,
  the first one as a create, and the version is the number of its row in the
  history table. The version of a chunk record is counted.
- It held the time of a node's newest enrolment request on the node
  (`last_enrollment_requested_at`). The column went with the enrollment
  listener ([Nodes, deployments, and instances](#nodes-deployments-and-instances)).
- It holds the operation group of a write in the header of its event (the
  column `operation_group` of both events tables), and it holds the place
  of a signature in each event and not in each mutation
  ([The write log](#the-write-log)).
- It holds what a delete pruned as counts (`pruned_counts`,
  [State trees](#state-trees)).

The files `<db>.pre-format-3` to `<db>.pre-format-7`, which the
conversions of earlier releases left beside the database, can be deleted.

#### Storage format 7

Format 7 holds no system deployment. Up to v0.0.643 every node ran two
deployments in space 0, `opendeploy` (the agent) and `opendeploy-net` (the
proxy). From format 7 the agent and the proxy are the software a node
states (`Node.software`, [Nodes](#nodes)), no deployment is in space 0
(the value law `Deployment.not_in_space_zero`), and deployment 1 and
instance 1 are the proxy of every node, which is no entity: the ids of
deployments and of instances start at 2 (`firstEntityID` in
`pq/materialise.go`).

Format 7 also states the time of the primary once for a block. In format 6
the header of every event held it (`EventHeader.time`, field 1, and the
column `time` of both events tables). In format 7 `Block.time` and the
column `blocks.time` hold it, the header of an event holds none, and the
time of a block is an input of the hash of each stream it writes
([A block](#a-block), [The write log](#the-write-log)).

v0.0.644 converted a database of format 6 once, at its first open, and no
later release holds the conversion
([Required release v0.0.644](#required-release-v00644)). What it left in
the log of a cluster is in
[A log that a conversion wrote](#a-log-that-a-conversion-wrote).

#### A log that a conversion wrote

The conversions are gone, and the log of a cluster that ran them keeps what
they wrote. v0.0.639 to v0.0.641 converted the log of format 4 to blocks,
and v0.0.641 restated the reported stream and sealed every block again.
v0.0.644 removed the system deployments from the whole log, moved the time
of the primary from the header of each event to its block, and sealed every
block again.

- **Block numbers.** Block n is the n-th write event of the old log that
  held a mutation. It is not the sequence number the write had in v0.0.638.
- **What was left out.** A write to a user session that was a link or a
  root session is not in the log, and an event whose every mutation was
  left out became no block. A user is logged with the status `ACTIVE` and
  without the time of its activation, a user session without the fields of
  a link, and the settings without the hash of the master password. Every
  other body is the bytes the old log held.
- **Authors.** The old log held one signed integer for each write event,
  and the author of an old write is derived from it:

  | Old actor | Author |
  |---|---|
  | A user id | That user, with no session |
  | The negative of a user id, an agent of that user | That user in an agent session with id 0. The old log did not record the session |
  | 0, on an instance status | The node of the instance, or the primary's node when the log had not created the instance yet |
  | 0, on a chunk record | The node of the chunk, or the primary's node when neither the payload nor a row named it |
  | 0, on every other mutation, a node status included | The primary's node. It is node 0 for a write made before the row of the primary's node existed, the genesis among them |

  A write made with the master password is authored by the primary's node:
  the old log did not tell the two apart.
- **Status reports.** A status that an early conversion placed in the log
  before the create of its instance, and a report with an older clock than
  the status before it, were removed from the log by v0.0.641 and are in no
  table. One cluster lost 346 such reports of 5,331. The versions of the
  reported stream were counted by that conversion and written into the
  headers.
- **An event with no mutation.** A log read (`storedEvents`) returns an
  event that holds no mutation, and the hash of an event takes any number
  of mutations. Only a converted log holds such an event.
- **Old headers and payloads.** The header of an event written before
  operation groups states group 0, which is not encoded. A stored
  deployment spec may hold the bytes of `AssetEnv.key`, a field that is
  gone: a decoded value keeps the bytes of a field it does not know. An old
  system config payload lacks the settings later releases added, and its
  readers fill the defaults (`FillClusterSettingDefaults`). A rule logged
  with a removed target of `AuthzEntityRefTarget` decodes with no target.
- **Enrolment requests.** A node that a release up to v0.0.643 logged
  stated the time of its open request and of its newest request (fields 3
  and 6 of `Node`). The conversion to format 7 dropped their bytes from
  every payload, and restated an expired request as cancelled.
- **System deployments.** The conversion to format 7 removed every write of
  the system deployments (every deployment of space 0) and of what went
  with them: their instances, the statuses of those instances, their log
  and metrics chunk records, the built-in node access policy `SYSTEM`
  (builtin 1) and every network policy that named one. Every block, every
  event and every `block_seq` and `write_seq` kept their numbers, so an
  event that lost every mutation stays as an event with no mutation. A
  node that was a member states `software` with no hash in every payload
  the conversion wrote, and the payloads of a grant that named a system
  deployment no longer name it. The upgrade history of the agents and the
  proxies is not in the log.
- **Ids given again.** A counter is the highest id in the log plus one, so
  the ids of the newest removed instances were given again after the
  conversion. The conversion of the worker database deleted the statuses a
  node held of the removed instances.
- **The statuses of a node.** A status of a node that a release up to
  v0.0.643 logged is what the primary observed, so every one of them is a
  `NodeObservedStatus` (type 17) without the bytes of `opendeploy_version`
  and `runtime_versions` (fields 6 and 7). The log holds no
  `NodeReportedStatus` from before the conversion.
- **The time of a block.** The conversion moved the time of the events of
  each block to the block. Blocks of a converted log may state a time
  before the block that precedes them.
- **The settings.** A payload of the settings holds no address of the
  enrolment listener.
- **Outside the log.** The logs and the metrics of the proxy of v0.0.643
  stay on each node under the id of its removed deployment until retention
  removes them, and no page reaches them. The objects of the removed
  deployments in the archive bucket stay, with no chunk record that names
  them.

#### The links of a release up to v0.0.644

A user invite, a recovery, a node invite and an agent session invite of a
release up to v0.0.644 hold the SHA-256 of the secret of their token as
field 3 and no `link_key` ([auth.md](auth.md#link-keys)). The storage
format is unchanged: the entity tables hold each link as its encoded
message, and the reducer reads an old payload as a link with no key.

- A link with no key matches no token, so it cannot be followed.
- v0.0.645 revokes every such link that is not revoked,
  and every such recovery that is neither revoked nor redeemed, at each
  start of the primary (`users.RevokeLinksWithoutKey`, called from
  `runtime.start`). It is one queued write of the primary's node. A start
  that finds none writes no block.
- The step can be removed once every cluster has started v0.0.645.

#### Required release v0.0.644

Stated by the user on 2026-12-07: every cluster passes through v0.0.644, so
the code for a database or a node of an earlier release is removed in the
release after it. Every node of the cluster starts v0.0.644, the primary
last, and holds a session with the primary on v0.0.644 before any of them
starts a later release. The table lists what was removed and what stands in
its place.

| Removed | Why v0.0.644 covers it | A database or node that skipped v0.0.644 |
|---|---|---|
| The conversion from format 6 (`pq/convert_format7.go`), with the hash rule of format 6, the copy `<db>.pre-format-7`, the helpers that dropped the bytes of removed fields from a node, a status of a node and the settings, and the fixture `pq/testdata/format6.sql` | v0.0.644 writes format 7 at its first open | The primary's open panics and names v0.0.644 |
| The measurement of a log with no row in `log_size` (`measureLog` in `pq.Open`) | Every release since v0.0.643 keeps the row, and the conversion of v0.0.644 measured the log again | Cannot happen: the format gate refuses the primary first |
| The worker's conversion to format 5 (`convertFormat4` in `sq/format_version.go`) | v0.0.644 writes the worker format 5 at its first open | The node's open panics and names v0.0.644 |
| The move of the root key from its keyslot into a `RootKey` when the secrets store is opened (`secrets.promoteFormerRootKey`) | v0.0.644 moves it at every start, right after it opens the database, and the move needs no key | Only a first start of v0.0.644 that stopped between the conversion and the open of the secrets store leaves the keyslot. The cluster then holds no `RootKey`, so the root key the operators hold is refused, and a cluster admin makes a new one from the dashboard. The keyslot stays as a row nothing reads |
| The database of the primary's node made from the primary's tables (`runtime.seedLocalNode`, `workerstate.Seed`) | v0.0.644 is the first release in which the node of the primary is the runtime of a worker, and its first start makes the file | Cannot happen: the format gate refuses the primary first |
| The removal of a running proxy container of an earlier release in the foreign container sweep (`oldProxy` in `runner/sweep.go`) | A node on v0.0.644 removes it once its first snapshot arrives and logs `removed the proxy container <id> of an earlier release` | The old proxy is a foreign container with a running task, which the sweep logs and leaves. It holds the ports of the proxy, so the proxy of the node does not start. Remove the container on the node |
| The `resolv.conf` of an adopted container written again in place | A node on v0.0.644 writes it when it adopts the containers an earlier release started, and the address of the proxy of a node has not changed since | A container started by v0.0.643 keeps the address of the old proxy as its resolver until it is started again |
| The read of an ACME attempt stored with no version (`acmeAttemptsBare` in `lib/projection`) | The worker conversion of v0.0.644 deleted the stored projection, and a tree stored since holds every attempt with its version | Cannot happen: the format gate refuses the worker first |

A node that started v0.0.644 and held no session with a primary on v0.0.644
has run neither the sweep nor an adoption: both follow its first snapshot.
The rollout of v0.0.644 gives every node that session before the next
release is started, and the upgrade log says how to check it.

Not removed, because v0.0.644 does not end what the code is for:

- Everything [Required release v0.0.641](#required-release-v00641) lists as
  not removed.
- What a converted log holds
  ([A log that a conversion wrote](#a-log-that-a-conversion-wrote)): an
  event with no mutation, and the keyslot of a former root key
  (`KeyslotWrapping.former_root_key`, the `kind` 2 of `secret_keyslots`),
  which the reducer and a replay still read.
- The software of a node with no hash. The conversion wrote the release of
  each proxy with none, and a node runs it until a user upgrades the proxy
  to a release with its hashes.
- The architecture and the capacity of a node as optional in the value. A
  node that has not reported since v0.0.643, an evicted one among them,
  holds neither.
- An agent session with no link (`AgentSession.invite` absent), which the
  pages show with a dash.
- The delete of the directories of older formats in the backup bucket
  (`deleteOlderFormats`), which is not of one release.

#### Required release v0.0.641

Stated by the user on 2026-12-04: every cluster passes through v0.0.641, so
the code for a database or a node of an earlier release is removed in the
release after it. The table lists what was removed and what stands in its
place.

| Removed | Why v0.0.641 covers it | A database or node that skipped v0.0.641 |
|---|---|---|
| The conversions from formats 4 and 5 (`pq/convert_format5.go`, `pq/convert_format6.go`, `pq/restate_reported.go`), with the readers of the format 4 tables, the hash rule of format 5, the replay that counts the versions of the reported stream, and the fixture `pq/testdata/format4.sql` | v0.0.641 writes format 6 | The primary's open panics and names v0.0.641 |
| The one write of a missing `machine.id` (`primarybootstrap.MachineID`) | v0.0.641 writes the file at its first start, from the node that has the primary role | The primary does not start: `reading machine.id` fails with no such file |
| The worker's conversions to formats 3 and 4 (`sq/convert_format3.go`, `sq/convert_format4.go`) | v0.0.641 writes the worker format 4 | The node's open panics and names v0.0.641 |
| The number given to a status that has none (version 0, the last status of an instance as format 3 held it) when the primary holds no status of the instance | A node on v0.0.641 numbers the last status of each assigned instance at its first session | See below |

A worker that started v0.0.641 and held no session with the primary before
it started a later release keeps a row of version 0 for each instance. An
instance with a status on the primary is numbered as for a node that is
behind ([Status reports](#status-reports)). The row of an instance with no
status on the primary is not sent, and the next status of the instance is
version 1. A row of version 0 also stays for each instance that was no
longer assigned at the upgrade. Nothing sends it.

Not removed, because v0.0.641 does not end what the code is for:

- Everything [Required release v0.0.638](#required-release-v00638) lists as
  not removed, but the conversion from format 4.
- What a converted log holds
  ([A log that a conversion wrote](#a-log-that-a-conversion-wrote)).
- A node whose last status is numbered below the version the primary
  holds: a replaced database, an eviction and a restore make one.

v0.0.642 removed what Litestream left, and no other release holds that
code ([backup.md](backup.md#what-litestream-left)).

#### Required release v0.0.638

Stated by the user on 2026-12-02: every cluster passes through v0.0.638, so
the code for a database or a node of an earlier release is removed. The
table lists what was removed that day and what stands in its place.

| Removed | Why v0.0.638 covers it | A database or node that skipped v0.0.638 |
|---|---|---|
| The conversions to formats 3 and 4 (`pq/convert_format3.go`, `pq/convert_format4.go`) | v0.0.638 writes format 4 | The primary's open panics and names v0.0.638 |
| Every statement in `sql/migrations.sql` of `pq`, `sq` and `logdb` | The statements ran at every start up to v0.0.638, and the schema files hold the result | A statement that reads a missing column or writes a removed one fails, and the storage error stops the process |
| The rename of the internal secrets from `opendeploy.<name>` and `acme_account_key` to `internal.<name>` at `secrets.Open`, and the reservation of the old names in space 0 | The rename ran at every start since v0.0.637 | The primary does not find its cluster CA and its other internal secrets under their names |
| The carry-over of a certificate the primary obtained with its own ACME account (`acme.cert.<hostname>` in the default space) | The manager of v0.0.637 and v0.0.638 carried over the certificate of every claimed hostname once the secrets store was unlocked | A node orders a new certificate for the hostname. The old secret and the primary's account key stay as secrets nothing reads |
| A worker's read of the cluster prefix from the network map an earlier release cached (`worker_cluster_net_map`), and the delete of that key and of `acme_state` | A worker stores its projection tree since v0.0.634 and reads the prefix from it | A worker with no stored tree stops at start with `reading the cluster prefix: no projection is stored`. It needs a session with the primary on v0.0.638 first |
| The manifest written for a node metrics file that was sealed before manifests existed (`backfillManifests`) | Every file is sealed with a manifest since v0.0.632, and the maintenance loop of the releases up to v0.0.638 described the older ones | The file is read by queries and is not listed as a chunk, so it is not archived |

A worker that upgraded from v0.0.638 after one start may keep the
`worker_cluster_net_map` row: v0.0.638 deletes it at the first start that
finds a stored tree. Nothing reads the row.

Not removed, because v0.0.638 does not end what the code is for:

- The conversion from format 4, with the readers of the format 4 tables
  inside it. It went with v0.0.641
  ([Required release v0.0.641](#required-release-v00641)).
- The version an old log row states, which the conversion keeps in the
  header of the mutation, and the defaults filled into an old system config
  payload: the payloads are in the log for good.
- A placement found by its deployment and instance alone, whatever version
  the container id carries (`placementContainers`): a container started by
  v0.0.635 or earlier may still run.
- The fallback for ingress claims stored before a claim was a set
  (`ingressplan`): a stored deployment spec is not rewritten.
- A run metrics file sealed before files were split by deployment, which is
  read and never listed, and the `spec_version` column name in the parquet
  rows: the files stay for 90 days.
- The installer's handling of a node that ran the agent unprivileged (the
  `opendeploy` account, the sudoers file, the refusal of a data directory
  that root does not own): that is the state of a host, and no release
  converts it.
- `--password-login` and `auth.password_login_enabled`, accepted and
  ignored.

Grants are `AUTHZ_GRANT` entities whose payload (`AuthzGrant`) holds the id,
the name, the `disabled` and `builtin` facts, the user selector, and the
template with its bindings or the direct rule, with the writing operator as
the author of the event; the snapshot holds the latest live grants, an edit
or a disable is an update mutation and a revocation is a delete mutation.
A write of a grant is refused when `exact_users` names a user who followed
an invite and was not approved, rejected or not, as a violation of the law
`AuthzGrant.AuthzUserSelector.exact_users_approved` with the place of the
user in the selector. The check reads the user as the write leaves it, so
the approval of a user states its grants in the same write.
The store publishes each block as one `state.Commit`, with no internal
routing wrapper.

The stream handler holds a scope for each connection and sends the part of
each block inside it (`treeFollower` in `webuihandler/state_stream.go`; see
[Scope](#scope)). An entity keeps one space for life, so a
[space move](#space-moves) reaches a viewer as the element of the clone, the
removal of the old object, both, or neither, by what the viewer may see.
Overflow closes the browser subscription and forces a reconnect; internal
typed adapters resubscribe and reconcile from a fresh read, including missed
deletes and finalized placements.

### Deployments
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/deployments/recently-deleted` | `RecentlyDeletedDeploymentsRequest` | `RecentlyDeletedDeployments` | ANY_OF full |
| POST | `/v1/deployments/history` | `DeploymentHistoryRequest` | `DeploymentHistory` | ANY_OF full |
| POST | `/v1/deployments/versions` | `DeploymentVersionsRequest` | `DeploymentVersions` | ANY_OF full |
| POST | `/v1/releases` | `ReleasesRequest` | `Releases` | ANY_OF full |
| POST | `/v1/deployments/log-query` | `LogQueryRequest` | `LogQueryResponse` | ANY_OF full |
| POST | `/v1/deployments/run-report` | `DeploymentRunReportRequest` | `DeploymentRunReport` | ANY_OF full |
| POST | `/v1/deployments/prepare-output` | `PrepareOutputRequest` | stream `PrepareOutputChunk` | ANY_OF full |
| POST | `/v1/repos/validate` | `RepoValidateRequest` | `RepoValidateResponse` | ANY_OF full |

`/v1/deployments/history` and `/v1/deployments/recently-deleted` return
deployment versions as `DeploymentWrapper{metadata, deployment}`, the leaf
the stream sends for a version. They return what the descriptors of a
frame count and the frame does not carry: every version, every instance
and every status of a deployment, and the deleted deployments
([State trees](#state-trees)). They read the entity tables
(`pq.ListDeploymentVersions`, `pq.ListInstancesOfDeployment`,
`pq.ListInstanceStatusHistoryOfDeployment`, `pq.ListDeletedDeployments`).

- A history entry is a version or a status, newest first. Two versions of
  the same millisecond are ordered by version.
- A delete is the next version of the deployment: the entry after the last
  write, with the `metadata` of the delete and no `deployment`.
- `DeploymentHistory.instances` lists every instance the deployment had,
  oldest first, each as its last write left it, so a caller can name the
  node and ordinal of an instance that has left the view state.
- A recently deleted item is `DeletedDeployment{last, deleted}`: the last
  version that holds a document, and the `WriteMetadata` of the delete,
  whose version is the one after.
- The browser reads both through `historyRecords` and `deletedRecord` in
  `lib/deployment.js`, which give the record shape of `state/tree.js`. The
  version that deletes reads as the document of the version before it with
  `meta.deleted` set.

A deployment create or update that adds a reference to a secret, a plain
value or an asset requires `view` on that kind in the space of the value
(`requireViewOfAddedRefs`). A reference the saved spec already holds stays,
at any version. Without the rule a user allowed to update one deployment of
a space could bind any secret of that space.

A deployment is created, updated and deleted through [the one write](#the-one-write), whole. There is no partial update: a caller reads the deployment, changes it and states all of it. A new version of the workload is a change of `spec.workload.value.container.version` with `scheduling.running` true, a stop or a start is a change of `scheduling.running` that keeps the version, and a restart is `scheduling.restart_generation` plus one and nothing else. The version of the mutation is the concurrency check. No write changes the space: an update that carries another `space_id` is refused with `400 deployment_space_fixed`, and a move to another space is a write of the deployment move group (see [Space moves](#space-moves)). An update that changes nothing is refused (`400 write_unchanged`).

`/v1/releases` lists the last 50 releases of OpenDeploy a node may run, in
the order GitHub lists them, or the one release `version` names. Each `SoftwareReleaseInfo`
holds the version, the label, the author, the time and the SHA-256 of the
binary of each architecture (`ReleaseBinary`), read once from the
`sha256sums.txt` of the release
(`versionprovider.GithubReleaseVersionProvider`); a release with no such
file holds no binaries. A write that changes the software of a node states
the hash of the architecture of the node ([Nodes](#nodes)). The read is a
check beside a write, and needs no permission beyond the session.
`/v1/deployments/versions` no longer answers for the software of a node.

`/v1/deployments/log-query` is a one-shot structured log search over a single deployment's stored logs (parquet archive plus WAL tail): it returns the newest matching parsed records (capped at 5,000), a per-level histogram over the full range, the total match count, and per-field sampled value stats (top-10 values, coverage, and an other bucket over the newest 5k matched records — this feeds the sidebar with no extra request), all in one response. The primary proxies the request over the cluster session to the node hosting the deployment; the node builds the complete response and sends it back as a single message. A query names a deployment, or a node and one of its components: `node_component` (`NodeComponent`: `AGENT` or `NET`) with `target_node_id` and `deployment_id` 0 reads the log of the agent or of the proxy of that node, and is authorized as `view_logs` on the node. The node stores the log of its agent as deployment 0 and of its proxy as deployment 1, so the primary sets that number in the query it sends the node (`logQueryTargetNode` in `webuihandler/deployments.go`); the numbers stay inside the storage of a node. A query with `deployment_id` 0 and no component is refused. A deleted deployment is queried by its id and routed as described under [Reading a deleted deployment](#reading-a-deleted-deployment). The endpoint does not tail live output. The storage and query engine behind it are in `docs/engineering/log-storage.md`.

`/v1/deployments/run-report` summarizes one run of an instance: placement identity (deployment version, node, instance ordinal), started/stopped times, the container's exit code, and the last 20 log lines. Runs have no stored entity — the report is reconstructed from the statuses the instance had (`scheduled_instance_status_history`), for any instance of a deployment the caller may read, in the view state or not: a run's rows are those with `number_of_restarts = run - 1`, its start is `last_restart_at`, and its stop is the `updated_at` HLC of the run's first STOPPED/CRASHED row, which also carries `exit_code`. `crash_reason` is the reason on the run's latest CRASHED row that has one, and is set only when the agent ended the container itself or could not start it (`docs/product/deployments.md`, RunnerStatus). The exit code is absent when the runner never observed the exit (rows written before the field existed, pre-spawn failures, or an exit during an agent restart); the stop time is the status-write time, so it lags the true exit in the agent-restart case. Log lines are fetched only for finished runs, via an internal log query bounded to the run's time window, filtered by run and instance ordinal, and routed to the instance's node (which can differ from the deployment config's node during a cross-node move). Log fetch failures and gaps are reported in `warnings` rather than failing the request. Authorized with the same view-logs verb as `/v1/deployments/log-query`.

`/v1/deployments/prepare-output` streams raw prepare/build output chunks for one version of a deployment. The request names the deployment and a `version` (field 3), the deployment version of the instance that prepared. `version=0` asks for the latest: the version of an instance that is preparing, or else of the newest instance that has a preparer status, and on the primary the current version when no instance has one. The stream tails while that preparation is still active. `spec_version` (field 2) is removed and reserved. Output written by a release up to v0.0.635 is stored under the spec version and is not served.

`/v1/deployments/recently-deleted` lists deleted deployments, each as its last version and the write that deleted it, newest deletion first. A deleted deployment is state: its versions stay in `deployment_versions`, and the list is read from that table. The caller sees the deleted deployments of the spaces it may view deployments in. The request carries three fields:

- `limit` is the page size. A value of 0, below 0 or above 200 is the default of 25; no rule prunes a deleted deployment, so the list grows and a page stays bounded.
- `offset` is the number of deployments to skip from the newest deletion. A value below 0 is 0.
- `space_id` is optional and keeps the deployments whose last record is in that space. Absent means every space the caller may view.

The response carries the page in `items` and, in `total`, the number of deleted deployments the caller may view under the space filter over all pages. A deleted deployment never leaves the list, so a later page only shifts when a new deletion arrives.

#### Reading a deleted deployment

A delete removes the current row of the deployment. Its versions, its instances and their statuses stay in the entity tables, and the last version is the one that deleted it. Five read endpoints answer for a deleted deployment: `/v1/deployments/history`, `/v1/deployments/versions`, `/v1/deployments/log-query`, `/v1/deployments/run-report` and `/v1/metrics/query`. Each resolves the deployment id to its last record with a document (`readableDeployment` in `webuihandler/deployments.go`, `pq.GetDeletedDeployment`) when no deployment that is not deleted has the id. The access check uses the space of that record with the verb the endpoint uses for a deployment that is not deleted: `view` for history and versions, `view_logs` for the other three. A caller without `view` gets not found, as for a deployment it may not see.

- History returns every version, with the version that deletes as its newest version, and every instance.
- Versions reads the source of the last record.
- A log query goes to one node: the node of the deployment's newest instance, or the placement node of the last record when it had no instance.
- A metrics query fans out to every node an instance of the deployment ran on, and to the placement node of the last record. A node that does not answer becomes a warning, as for a deployment that is not deleted.
- A run report reads its instance from the table. Its `deployment_version` is the version the instance pinned, and its log lines come from the instance's node.

The nodes keep logs and metrics by deployment id and apply no liveness check, so a query returns what the node still holds: 30 days of logs and the retained metrics days. A node that has left the cluster or is not connected answers as it does for a live deployment. The archive bucket is not read.

Every other endpoint treats a deleted deployment as not found. That covers the write endpoints and `/v1/deployments/prepare-output`. `/v1/metrics/latest` reports running containers and volume directories and drops entries of a deployment that is not live.

An upgrade of OpenDeploy is a write of `Node.software` for each node ([The software of a node](#the-software-of-a-node)). The Web UI's upgrade overlay on the Nodes page orchestrates the rollout client-side: it writes the software of one node at a time, workers first and the primary last, waits until the reported status of the node is of the version of the node that write made, and halts when that status lists a failure of the agent or of the proxy ([The statuses of a node](#the-statuses-of-a-node)). There is no server-side bulk-upgrade endpoint.

### Metrics
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/metrics/query` | `MetricsQueryRequest` | `MetricsQueryResponse` | ANY_OF full |
| POST | `/v1/metrics/latest` | `MetricsLatestRequest` | `MetricsLatestResponse` | ANY_OF full |
| POST | `/v1/metrics/nodes/query` | `NodeMetricsQueryRequest` | `NodeMetricsQueryResponse` | ANY_OF full |
| POST | `/v1/metrics/nodes/latest` | `NodeMetricsLatestRequest` | `NodeMetricsLatestResponse` | ANY_OF full |

`/v1/metrics/query` returns one deployment's container resource metrics rolled up onto an aligned time grid. The request carries the deployment, a `[time_start, time_end)` range (default the last hour, capped at 92 days), an optional `step_ms` (the server picks a step from a 10 s to 24 h ladder targeting about 300 buckets when it is 0 or below the 10 s sampling interval), optional `instance_id` / `deployment_version` / `run` scope, and the metric names wanted (empty = all 56). The response is a `MetricsSeries` per (run, metric): counters (`cpu_*_usec`, `io_*`, `net_*`, `mem_oom*`, `psi_*_total_usec`) come back as per-second rates, differenced between consecutive raw samples of the same run and averaged into each bucket weighted by overlap, so a counter reset drops one pair rather than producing a negative rate; gauges and kernel averages are the bucket mean; `volume_bytes` and `volume_inodes` are held readings (`kind` 3), returned as one series per deployment and node with the run fields zero, carrying the last reading forward and ignoring the instance, version and run scope; a bucket with no data is `NaN` on the protobuf wire and `null` in the JSON rendering (`encoding/json` rejects NaN, so `MetricsSeries` carries a hand-written marshaller in `apigen/metrics_ext.go` that maps NaN to `null` and back). The primary pins the step, fans the request out to every node that holds an instance of the deployment (the configured node plus any node still carrying one during a move), and concatenates the series; a node that fails becomes a warning unless it was the only one. For a deleted deployment the nodes are those its logged instances ran on ([Reading a deleted deployment](#reading-a-deleted-deployment)). Authorized with the same view-logs verb as `/v1/deployments/log-query`. A query of the proxy of a node states `node_component` `NET` with `target_node_id` and `deployment_id` 0, needs `view_logs` on the node, and is sent to that node alone as deployment 1, which is how the node samples its proxy (`metricsQueryNodes` in `webuihandler/metrics.go`). The agent is not sampled as a container; the node metrics cover it. Storage and the raw sample schema are described in `docs/engineering/metrics.md`.

`/v1/metrics/latest` is the live overview: the last sample per running container on every connected node, each with the per-second rate of every counter against the previous sample of that run. The primary fans out to all connected workers with a 5 s budget, folds a failed node into `warnings`, and filters entries to deployments the caller may view logs for; a container whose deployment is unknown (deleted) is dropped. An entry of deployment 1 is the proxy of the node that sampled it, and is kept for a caller with `view_logs` on that node. `volumes` lists the last measured size of every volume directory on those nodes (`deployment_id`, `node_id`, `time`, `bytes`, `inodes`, `walk_ms`), whether or not the deployment is running, under the same filter; the primary stamps `node_id` with the node it asked.

`/v1/metrics/nodes/query` returns one node's host metrics on the same aligned grid. The request carries `node_id`, the `[time_start, time_end)` range and optional `step_ms` with the defaults of `/v1/metrics/query`, and the metric names wanted (empty = all). The response is one `NodeMetricsSeries` per metric with the same `kind` values and the same JSON `null` for an empty bucket. The names are the columns of `NodeMetricsSample` (`cpu_*_usec`, `cpu_count`, `load1`/`load5`/`load15`, `mem_*`, `swap_*`, `psi_*`, `net_*`, `io_*`, `fs_data_*`) plus four gauges derived at read time: `mem_used`, `swap_used`, `fs_data_used_bytes` and `fs_data_inodes_used`. The caller must be able to see the node: view on the node, or a visible space the node may run. An unknown or hidden node answers `node_not_found`. The primary asks the node over its cluster session, its own node included, with a 20 s budget; a node that is not connected answers `secondary_not_connected` with 502.

`/v1/metrics/nodes/latest` is the live node overview: the last `NodeMetricsSample` of the primary and of every connected secondary the caller can see, each with the per-second rate of every counter against the sample before it. The sample carries the data filesystem as `fs_data_*` and any other filesystem under an OpenDeploy root in `extra_filesystems`, keyed by mount point. The primary fans out with the 5 s budget of `/v1/metrics/latest` and folds a failed node into `warnings`. It stamps every entry with the node it asked, so a node cannot report under another node's id. A node that is not connected has no entry.

### Archive
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/archive/status` | `ArchiveStatusRequest` | `ArchiveStatusResponse` | ANY_OF full |

`/v1/archive/status` counts the chunk records of every node by chunk type: records whose file the node still holds, records the archive bucket holds, and records still to send, each as a count and a byte total, with the time of the newest archive confirmation. `enabled` is true while both the backup bucket and the archive setting are on. The caller needs view on nodes in every space. The records are described in [chunk-archive.md](chunk-archive.md).

### Nodes
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/nodes/exposure` | `NodeExposureRequest` | `NodeExposure` | ANY_OF full |
| GET | `/v1/node-invites/cluster-ca` | — | `ClusterCaFingerprint` | ANY_OF full |
| POST | `/v1/nodes/enrollments/request` | `NodeEnrollmentRequest` | `WriteReply` | NO_AUTH |
| POST | `/v1/nodes/enrollments/certificate` | `NodeCertificateRequest` | `NodeCertificateReply` | NO_AUTH |

Which node may run which space's deployments is decided by the node access policies, not by the node entity. A node's visibility for a space-limited viewer follows from them (`nodeVisibleIn` in `webuihandler/node_access.go`).

A node access policy is written through [the one write](#the-one-write) (`NodeAccessPolicy`). A create, an update and a delete need the matching verb on the `access` kind. An update of a built-in may only change `disabled`. Each is refused with `409 node_access_policy_placements_in_use` when the result would leave a placed deployment on a node that may no longer run it. `POST /v1/nodes/allowed-spaces` was removed with the per-node list. See [Deployments](../product/deployments.md#node-access-policies) for the model.

The name, the draining and the software of a node are updates of the `Node` through [the one write](#the-one-write) (`node:update`), and so are the accept and the reject of a request for enrolment ([Accept and reject](#accept-and-reject), `node:create`). The profile of a node (`Node.profile`) changes in the same updates, and a change of it also needs `update` on the cluster ([Node profiles](#node-profiles)). No other field of a node is written there. A change of the software is an upgrade of the node ([The software of a node](#the-software-of-a-node)). An update of the status moves a secondary between `NORMAL` and `DRAINING`. Draining is a placement cordon only: the node stays a member, its workloads keep running, and creating a deployment on it or moving a running workload onto it is rejected with `node_draining` (`409 Conflict`). Updates to a deployment already on the node that leave its workload stopped still go through.

The eviction of a secondary is an update of the `Node` through [the one write](#the-one-write) that moves it from a member status to `MEMBER_EVICTED`, and needs `node:delete`. The block of the eviction holds two events: the update of the node by its author, and what the node held taken away by the primary's node ([The scheduler in a block](#the-scheduler-in-a-block), `nodeEvicted`): every non-final instance on it is finalized with the ending `NODE_EVICTED` (`NEVER_PLACED` for a pending one) and a closing status, its observed status is closed, its secret keyslots are deleted and its chunk records released. A deployment placed on the node refuses the eviction by rule 10 of the group (`NODE_HAS_DEPLOYMENTS`), whose rejection names those deployments. There is no force: a user deletes them or places them on another node first, and a deployment whose node has no connection is deleted without being stopped (rule 8). A write that changed the node since the browser read it is refused as `Stale`. The primary cannot be drained or evicted (the value law `Node.primary_not_drained`, and rule 7). The scheduler never places on an evicted node, the netmap omits it, and every cluster endpoint authorizes only member statuses, so an evicted node's still-valid client certificate buys it nothing. A cluster that a release up to v0.0.643 evicted with force can still hold a deployment of a user placed on an evicted node, which stays stopped until a user places it elsewhere. Eviction is irreversible: the node keeps its identifier, so a request for enrolment with that identifier is refused from then on, and the certificate read answers it `REJECTED`. The only way back is a reinstall, which generates a new key and therefore a new identifier.

`/v1/nodes/exposure` (`node:delete`) reports what an evicted or member node has ever been given, computed from every instance the node was given (`pq.ListInstancesForNode`; no rule prunes an instance, so the list is whole): the deployments that ran on it, the secret and plain value versions their env referenced, the deployments whose issued TLS material it held, the hostnames it published that have an issued ACME certificate (read from the issued attempts), and whether it was handed the GitHub token. It is the rotation checklist for a machine that is no longer trusted.

The `Node` payload splits lifecycle (`status`), operator fields (`operator`),
reported facts (`reported`: `identifier`, `underlay_address` as an
`IpAddress`, `wg_public_key`, `host_addresses` as `IpAddress[]`,
`architecture` and `capacity` ([The capacity of a node](#the-capacity-of-a-node)),
and `agent`, the release of the agent that runs ([The software of a node](#the-software-of-a-node));
field 5, `host_addresses_unknown`, and field 9 are reserved), `invite`, the node
invite its request followed, `software`, the software a user wants it to run,
and `profile`. `NodeObservedStatus` contains connection information, the remote
address and a monotonic nanosecond `updated_at`. Its
fields 6 and 7, the release of the agent and the versions of the runtimes,
are reserved: the agent a node runs is `reported.agent`, and the runtimes
are in `NodeReportedStatus`
([The statuses of a node](#the-statuses-of-a-node)). The
request for enrolment states `reported` first, and the node writes it
after that with the group of the report of a node
([The report of a node](#the-report-of-a-node)). A node that cannot list its
host addresses states those its projection holds; a successful empty list
clears them. A report that changes nothing is not stated, so an accepted
node whose facts are those of its request writes no report.

#### Node profiles

A node profile (`NodeProfile`, entity type 31, `model/node_profiles.proto`,
`datamodel/entities/core/node_profile.dm`) is the configuration of the machine that a
node applies when it references the profile. [engine.md](engine.md#node-profiles)
says what a node does with it.

- **The entity.** An id, a name (a `Label`, unique among the profiles), and
  two sections, `ssh` and `sudo`. A section that is absent is not managed.
  The profile creates no account. A profile is in no space.
- **The SSH section** (`SshServer`): whether sshd accepts passwords, a mode
  (`SshKeysMode`), and its groups (`access`, each an `SshAccess`). A group is
  a list of keys and the accounts of the machine that accept them (`users`).
  An account that several groups list accepts the keys of each. A key is an
  `AuthorizedKey`: an OpenSSH public key line as the type and the key, and a
  comment. In `ADDED` mode the keys of the profile are accepted beside the
  keys in the account's own `~/.ssh/authorized_keys`. In `EXACT` mode they
  are the only keys sshd accepts, and an account the profile lists in no
  group accepts none.
- **The sudo section** (`Sudo`): `passwordless_users`, the accounts that run
  any command with sudo without a password. It takes nothing from an account
  that another file of the machine gives it to.
- **A group was one account** up to v0.0.647: the message was `SshAccount`
  and its field 1 one string, `user`. `users` is a list in the same field,
  and a list of one name is the same bytes, so the log of a cluster that
  wrote a profile with that release reads as one group for each account
  (`TestAnSshAccountOfV647ReadsAsAGroupOfOneUserAndWritesTheSameBytes`). An
  agent of v0.0.647 reads the last name of a longer list alone, so every node
  runs a later release before a profile lists two accounts in a group.
- **The value laws** of `SshServer`: an `EXACT` section that refuses
  passwords lists a group (`exact_needs_a_way_in`). Law 1 of it, no account
  twice, is retired. Those of `SshAccess`: a group lists a user
  (`has_a_user`); each is a POSIX account name, a lowercase letter or an
  underscore and then lowercase letters, digits, underscores or hyphens, at
  most 32 in all (`user_is_an_account_name`), which also makes it a file
  name; no user is listed twice in a group (`users_unique`); no key is
  listed twice in a group, compared by the type and the key with the comment
  left out (`keys_unique`); a group lists a key (`has_a_key`); no key and no
  comment holds a line break or another control character
  (`keys_one_line`), since each key is one line of a file sshd reads. Those
  of `Sudo`: each user is a POSIX account name (`user_is_an_account_name`),
  which keeps a rule of sudo to one account, and no user is listed twice
  (`users_unique`).
- **The writes.** A profile is created, updated and deleted in the group of
  [entity writes](#entity-writes), with the matching verb on the `cluster`
  kind. A second profile with the name breaks the entity law
  `NodeProfile.node_profile_name`. A delete of a profile that a node
  references breaks the reference law of that node,
  `core.global.Node@R3.profile@9.exists`, and so does an update of a node
  that names a profile that does not exist. Both are `LawViolations` in the
  reply of the write. The Nodes page names the two for a user
  (`PROFILE_NAME_TAKEN` and `PROFILE_REFERENCED` in `lib/nodeProfiles.js`).
- **The reference.** `Node.profile` names one profile or none. A change of `Node.profile` needs
  `update` on the cluster beside `update` on the node, because the profile
  decides who can sign in to the machine as root. Another update of a node
  needs `update` on the node alone.
- **Who sees it.** A profile is the leaf
  `cluster / node_profiles / <id>` of the core tree, which a viewer with
  `cluster:view` takes. Its count leaf is an `EntityCounts`.
- **The node.** The projection of a node holds the profile it references,
  whole and with its version, as a `DesiredProfile` in the leaf
  `[3, node, 9]` of its exclusive branch (`projection.ProfileOf`). The leaf
  is absent while the node references none. The fold puts it again when the
  profile or the reference changes (`fold.refreshProfile`). The core hands it
  to the reconciler as `DesiredState.profile`, which every desired state
  carries.
- **The outcome.** A node states the profile it applied in its reported
  status ([The statuses of a node](#the-statuses-of-a-node)):
  `profile` (`AppliedProfile`) is the id and the version of the profile the
  outcome is of, with `missing_accounts`, the accounts the profile lists
  in either section that the machine does not have, sorted. A `PROFILE_SSH`
  failure states the reason the SSH section could not be applied, or could
  not be removed, and a `PROFILE_SUDO` failure the same of the sudo section.
  A missing account is no failure: what the profile states of it is written
  and gives nothing until the account exists, and the node states the list
  again when it changes. `profile` is absent while the node applies none.

#### Node enrolment

A machine joins the cluster in three steps, and each is its own request:

1. **A user makes a node invite.** The invite is a link. One link serves
   many machines, and it is revoked when the machines are added or when the
   link may have leaked.
2. **A machine that holds the link asks.** Its request creates a `Node` in
   the status `ENROLLMENT_REQUESTED`. The invite gives no membership.
3. **A user accepts or rejects the node.** An accepted node is a member, and
   the machine then fetches its certificate.

There is no enrollment listener and no stream. The machine uses two routes
of the public front-end that take no session, and after that the cluster
listener over mTLS.

##### Node invites

`NodeInvite` (entity type 30, `model/nodes.proto`): `label`, `link_key`,
`max_uses`, `uses`, `expires_at` (absent: until it is revoked) and
`revoked_at`.

- A node invite is created by a write of the group of entity writes
  (`node:create`), in the form of a new invite (rule 9: a `link_key` of 32
  to 128 characters of the URL-safe base64 alphabet, a `max_uses` of 1 to
  1000, no use, no revocation and a label with no space around it). The
  author makes the key of the link and states it as `link_key`, which the
  state holds in the clear ([auth.md](auth.md#link-keys)). The browser
  makes 32 random bytes and writes them in URL-safe base64
  (`lib/userLinks.js`, `newLinkKey`). It checks that an expiry is 1 to
  365 days from now. The primary does not.
- A node invite is revoked by a write of the group of viewed updates
  (`node:create`), which sets `revoked_at`
  ([Entities stated as a viewer holds them](#entities-stated-as-a-viewer-holds-them)).
  The nodes the invite made, and the requests that wait, are not changed.
- `GET /v1/node-invites/cluster-ca` (`node:create`) answers with the
  fingerprint of the cluster CA, which the link holds.
- A viewer with `node:view` and `node:create` is sent the invites whole,
  with `link_key`, and the Enrollments tab copies the install command and
  the link of an open invite again from its row. A viewer with `node:view`
  alone is sent no invite: it sees the requests that wait and the nodes,
  and the tab lists no invite for it.
- **The link** is `<web origin>/node-invite/<token>?ca=sha256:<hex>`
  (`lib/enrollment/link.go`). The token is `n_<invite id>.<link key>`, with
  the id the write gave the invite. `ca` is
  the SHA-256 of the public key of the cluster CA. The origin is where the
  machine reaches the web listener, with `https` or `http`. The page that
  shows the link states the origin of the browser, and a machine that
  reaches the primary at another address is given the link with that
  address in place.
- No page is served at the path of the link. The installer reads the link,
  and a worker reads it from `OPENDEPLOY_NODE_INVITE` in its env file.

##### The request

`POST /v1/nodes/enrollments/request` carries `NodeEnrollmentRequest`: the
token, a `WriteRequest` of the group of the enrolment request, the
certificate request of the machine (a PEM CSR), the cluster protocol
version. The release of the machine is `reported.agent` of the node it
states, and field 5, which held it up to v0.0.643, is reserved. The handler
checks, in this order,
and answers a failure as an API error:

| Check | Error |
|---|---|
| The token is of an invite the state holds | `401 node_invite_invalid` |
| The cluster protocol version is the one of this release | `400 enrollment_protocol_mismatch` |
| The write states the group of the enrolment request | `400 enrollment_write_group` |
| The certificate request is signed by its key, its CN is the identifier the node states, and the identifier is the SHA-256 of its public key | `400 enrollment_invalid_csr` |

It then submits the write with the invite as author
([The request of a node for enrolment](#the-request-of-a-node-for-enrolment)).
The reply is a `WriteReply` with status 200: a receipt with the leaf of the
node, or the refusal of the engine. A second write of the handler, by the
primary's node, states what the primary observed of the machine: its remote
address, in the `NodeObservedStatus` of the node with `is_connected` false
(`nodes.Requested`). It is a block of its own.

- The route is limited for each client address to a burst of 5 and one
  request every 5 seconds. With the limit of the invite this bounds how
  many nodes a holder of the link can create.
- The requesting address shown to a user is the TCP peer address. Forwarded
  headers are ignored.

##### The certificate

`POST /v1/nodes/enrollments/certificate` carries the certificate request
alone, and writes nothing. The identifier is the hash of the key of the
request, and the reply states the node of that identifier
(`NodeEnrollmentState`):

| State | The node | What the machine does |
|---|---|---|
| `UNKNOWN` | No node has the identifier | Sends its request |
| `PENDING` | `ENROLLMENT_REQUESTED` | Asks again later |
| `ACCEPTED` | A member | Takes the certificate |
| `REJECTED` | Rejected, expired or evicted | Stops, and does not start |

- An `ACCEPTED` reply holds `NodeEnrolled`: the id and the name of the node,
  the certificate of the cluster CA and the certificate of the node. The
  primary signs the certificate request with the cluster CA key on each such
  read (`pki.SignSecondaryCertificateRequest`). It stores no certificate.
  While the secrets are locked the reply is `503
  enrollment_signing_not_configured`.
- The route takes no token. A certificate is signed for the key of the
  request, and only the holder of that key can use it. A caller without the
  key learns whether an identifier is a node and in which state.
- The route is limited for each client address to a burst of 40 and 10
  requests a second.

##### Accept and reject

The accept and the reject are updates of the `Node` through [the one
write](#the-one-write), in the group of entity writes. Each needs
`node:create` (`nodeType` in `state/write_nodes.go`): the node it answers
is one the cluster did not hold as a member.

- An accept moves the node from `ENROLLMENT_REQUESTED` to `MEMBER_NORMAL`,
  states its name, the time it was enrolled and its software. An accept with
  no time is refused by rule 7, an accept with no software by rule 11, and
  an accept that changes another field by rule 6. The browser states the
  release of the agent the request reports, with its hash, for both the
  agent and the proxy (`acceptEnrollment` in `state/write.js`).
- A reject moves the node to `ENROLLMENT_CANCELLED`. The node stays, so its
  identifier is refused from then on. A request that was answered is not
  answered again: an accept or a reject of a node in another status is
  refused by rule 7.
- Each states the version after the one the browser holds. A request that
  changed since then, or that another user answered, is refused as `Stale`.
  A name another node has breaks the law of the node name.
- The accept creates no deployment. The first session of the worker gives
  it its projection, whose leaf of its own node holds its software, and the
  node starts its proxy from it
  ([The software of a node](#the-software-of-a-node)).

##### What a worker does

`secondary.Enroll` runs when the worker has no cluster CA, certificate or
key on disk:

1. It reads the link from `OPENDEPLOY_NODE_INVITE`. A worker with no link
   does not start.
2. It generates its TLS private key, writes it to
   `/var/lib/opendeploy/tls/node.key`, and derives its identifier from it:
   the lowercase hex SHA-256 of the SubjectPublicKeyInfo of the key, 64
   characters. It logs the identifier, so an operator can compare it with
   the pending request in the UI. Every retry and every restart uses the
   same key.
3. It asks for its certificate. On `UNKNOWN` it sends its request, and then
   asks again: every 2 seconds for a minute, every 15 seconds for another
   minute, then every 30 seconds (`enrollmentPollDelay`).
4. On `ACCEPTED` it checks the reply itself (`checkEnrolled`): the CA
   certificate has the fingerprint of the link, the node certificate is
   signed by that CA, its CN is the identifier, and it is of the key of
   this machine. A reply that fails a check ends the enrolment with an
   error and stores nothing.
5. It stores the id of its node in `secondary.db`, then writes
   `/var/lib/opendeploy/tls/ca.crt`, `node.crt` (`0644`) and `node.key`
   (`0600`). It then connects as a member over the cluster listener, and
   its first session gives it its projection. Until that first snapshot
   its reconciler does nothing on the machine.

- **The worker does not authenticate the web listener.** It has no trust
  root before it is enrolled, and the web certificate may be of a private
  CA or self-signed. What it takes from that listener it checks against the
  fingerprint in the link and against its own key, and it takes the state
  of the cluster from its session on the cluster listener, whose
  certificate the cluster CA signed. An attacker on the path to the web listener can read the token
  of the invite and the certificate request, and can refuse service. It
  cannot give the worker a certificate the worker accepts.
- **A closed enrolment parks the worker.** A token the primary does not
  hold (401), an invite that is revoked, expired or used up (rule 102) and
  a `REJECTED` answer end the enrolment. The worker logs the reason and
  waits without starting. For a closed invite the operator sets
  `OPENDEPLOY_NODE_INVITE` in `/etc/opendeploy/env` to the link of another
  invite and restarts the service. A rejected or evicted machine is
  reinstalled, which gives it a new key.
- There is no reset or re-enrolment path for a member. A member that loses
  its TLS material is reinstalled as a fresh worker and enrols under the
  identifier of its new key. Nodes enrolled before identifiers were
  key-derived keep their UUID identifiers and certificates.
- The CSR CN, the CN of the node certificate and `Node.reported.identifier`
  are the identifier. Deployment placement, authorization, lookup, and
  duplicate detection use the id of the node. The name is display metadata
  that a user may change.

### Spaces

A space is written through [the one write](#the-one-write) (`Space`). The name of a space is unique. A delete is refused while an entity is in the space or names it (`409 space_in_use`, with the count of each type).

### Space moves
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/write` | `WriteRequest` of a move group | `BlockFrame` | ANY_OF full |
| POST | `/v1/moves/preview` | `MovePreviewRequest` | `MovePreview` | ANY_OF full |

A deployment, a secret, a plain value and an asset keep one space for life.
A move to another space is one operation that writes three things in one
event, in this order:
a [clone](#clone) of the object in the destination under a new id, an update
of every deployment and network policy that names the old object, and the
delete of the old object. Each part is validated as the ordinary operation it
is, and the move is refused as a whole when one part is refused.

#### What a move writes

| Kind | The clone | Rewritten in the same block |
|---|---|---|
| Deployment | The current definition with the destination `space_id` and `volume_id` set to the volume the source resolves to. It is version 1 and stopped | Address env vars (deployment and space) and cross-deployment mounts of other deployments; network policy peers that name the deployment |
| Secret | The current value alone, as value version 1, sealed again under the new id | Env var pins and ingress `cert_source.secret` pins |
| Plain value | The current value alone, as value version 1 | Env var pins |
| Asset | The current content alone, as value version 1, with the same `sha256`, `size_bytes` and `storage_key`. No content is copied | Asset mounts and asset env vars |

- A rewritten pin names the clone at version 1. A rewritten deployment gets a
  new version, so a running referrer is replaced
  through its upgrade strategy.
- History, older value versions, logs, metrics and grants stay with the old
  id. No grant is carried to the clone.
- The node keeps the volume: the `live` leaf of the node changes from the pair
  of the old deployment and the volume to the pair of the clone and the same
  volume in one frame. A second move copies the same `volume_id`.
- `update_referencing_deployments` of a value set is unchanged: it rolls env
  var pins alone. One rewriter serves both (`state/references.go`), and the
  move asks it for every reference kind.

#### Requests

The move of a deployment, a secret, a plain value or an asset is a write of
its operation group ([Operation groups](#operation-groups)). The write states
exactly the mutations the move makes:

| Position | Mutation |
|---|---|
| First | The clone: kind `CLONE`, `entity_id` 0, `version` 1, `source_id` the object that moves. The body is the object as it is, with id 0 and the destination. A deployment states `space_id` and `volume_id`, the volume the source resolves to. A plain value or an asset states `space_id` and `fs.directory_id`, the directory of the destination or absent for its root |
| Between | One update of each referrer, at the version after its current one: each deployment that references the object, and for the move of a deployment each network policy that names it. The body is the referrer whole with every reference rewritten to the clone |
| Last | The delete of the object, at the version after its current one |

- A referrer names the clone by a placeholder id, `2^52` plus the position
  of the mutation that creates it (`apigen.PlaceholderID`). The clone is the
  first mutation, so the placeholder is `2^52`. An address env var of a
  rewritten deployment names `{deployment_id: placeholder, space_id: the
  destination}`, a cross-deployment mount and a network policy peer name the
  placeholder, and a pin of a value names `{placeholder, version 1}`.
- The pathway is in the engine (`Engine.deploymentMove`,
  `Engine.valueMove`). It reads the shape in `Submit` (`readMove`,
  `400 move_malformed`). In its operation it derives the mutations of the
  move, checks the permissions of the author, and checks the laws a move
  can break. `state.Stated.Check` then requires the stated mutations to
  equal the derived ones, with the placeholder resolved to the id of the
  clone: the same entities, kinds and source, each version the one after
  the current, and each body equal byte for byte
  (`400 move_mutations_differ`, `409 version_conflict`).
- The move of an asset holds no asset operation lock. The clone names the
  storage key of the source's current version in the block that deletes the
  source, so a version names the key before the move and after it, and the
  sweep of content that no version names lists it in neither.
- A stored deployment can hold the bytes of the removed `AssetEnv.key`. The
  move drops them from the clone and from each rewritten referrer
  (`Deployment.DropRemovedFields`), so a body a client states can equal it.
- The clone of a secret states its key, its destination and no `value` and
  no `sealed`. No author holds the sealed value, and the value of a secret
  is sealed to the id of its secret, so the clone cannot keep the sealed
  value of its source. The pathway reads the id the clone will be given and
  asks the secrets store to seal the value again for that id
  (`state.SecretResealer`, which `secrets.Manager` registers), and the
  comparison of the stated clone with the derived one leaves the sealed
  value out. A clone that states a value or a sealed value differs from the
  move (`400 move_mutations_differ`). The move needs the secrets unlocked
  (rule 43), and a secret of space 0 does not move (rule 30).
- A move of a plain value or an asset to another directory of its own space
  is an update through the group of entity writes, and that of a secret is
  a write of the group of secret placement.
- A directory keeps refusing a move to another space
  (`value_space_move_unsupported`, `asset_space_move_unsupported`).

#### Response

The receipt of a move group holds the leaves of every entity the move
touched, cut to the scope of the caller as every receipt is: the clone, at
version 1, and each rewritten referrer. The new id is the `entity_id` of
the leaves of the moved type. A caller that may not view the destination
receives no leaf of the clone.

#### Permissions

| Check | On |
|---|---|
| `view` | The object. Without it the answer is the kind's not-found error |
| `delete` | The object, in its space (`403 move_delete_denied`) |
| `create` | The kind, in the destination space (`403 move_create_denied`) |
| Host permissions | A deployment: the host permissions its spec needs, in the destination space and with no deployment id, as a create asks for them (`403 move_host_access_denied`, the message names the permission). A grant scoped to the old deployment id does not reach the clone |
| `update` | Each rewritten deployment, with the host permissions of its saved spec, and each rewritten network policy as a policy update checks it, read with the moved peer in the destination space (`403 move_referrer_update_denied`, naming each referrer the caller may not update) |

The permissions are checked in the operation, from the author and the
state the move reads (`moveAccessRefusals`). No write falls between the
check and the move.

#### Refusals

A refused move writes nothing and takes no id: it reads the id of the clone
without taking it.

The write of a move group answers a refusal in its reply, as one class
([The reply of a write](#the-reply-of-a-write)). The preview states every
refusal with its code.

| A refusal of the table below | As the reply of a write |
|---|---|
| The four denied codes | `AccessRejection`, with the verb `delete`, `create` or `update` and the kind |
| An object, a destination space or a destination directory that does not exist | `AccessRejection`, with the verb `view` |
| `move_malformed` | `GroupRejection`, rule 20 |
| `move_mutations_differ` | `GroupRejection`, rule 23 |
| `version_conflict` | `Stale` |
| The four codes of the referrers | `GroupRejection`, rule 22, with the referrers as its entities |
| `move_same_space` | `GroupRejection`, rule 21 |
| `move_references_outside_space` | `LawViolations`: `pinned_values_in_reach`, `address_refs_in_reach` or `mount_sources_in_reach` of a deployment |
| `move_pins_old_version` | `GroupRejection`, rule 27, with the deployments as its entities |
| `move_referenced_by_settings` | `GroupRejection`, rule 28 |
| `deployment_move_not_stopped` | `GroupRejection`, rule 26 |
| `deployment_move_system_space` | `GroupRejection`, rule 24 |
| `asset_content_missing` | `GroupRejection`, rule 29 |
| `value_space_move_unsupported` of a secret of space 0 | `GroupRejection`, rule 30 |
| `secrets_locked` | `GroupRejection`, rule 43 |
| A taken key | `LawViolations`: the sibling key law of the type |
| Another code of a create or of an update | The class its rule gives a write of entities |

An access refusal of a move names no mutation: its items state the
mutation 0.

| Code | Status | Refused when | Entities named |
|---|---|---|---|
| `move_delete_denied`, `move_create_denied`, `move_host_access_denied`, `move_referrer_update_denied` | 403 | See [Permissions](#permissions) | The referrers, for the last |
| `move_malformed` | 400 | The mutations of a move group are not a clone, updates of referrers and the delete of the source | |
| `move_mutations_differ` | 400 | A stated mutation differs from the one the move derives: another entity, kind or source, or another body | |
| `version_conflict` | 409 | A stated version is not the one after the current version of its entity | |
| `invalid_referencing_deployments`, `invalid_referencing_network_policies` | 400 | The updates of a move group name a referrer twice | The ids |
| `referencing_deployments_changed`, `referencing_network_policies_changed` | 409 | The updates of a move group miss a referrer or name an entity that is not one | The ids |
| `move_same_space` | 400 | The destination is the object's space (a deployment; a value in its own space is a directory move) | |
| `move_space_not_found` | 404 | The destination space does not exist | |
| `move_references_outside_space` | 400 | A referencing deployment is not in the destination space, unless the destination is the global space | The deployments |
| `move_pins_old_version` | 409 | A deployment pins a version of the value that is not the current one | The deployments |
| `move_referenced_by_settings` | 409 | A cluster setting names the secret or the plain value. The message lists the settings | |
| `deployment_move_not_stopped` | 409 | The deployment is not stopped, or one of its instances has not reported `STOPPED` | |
| `deployment_move_system_space` | 400 | The destination is space 0 or above `network.MaxSpaceID` | |
| `value_space_move_unsupported`, `secrets_locked` | 400, 503 | The secret is in space 0, where every secret of a reserved name is; the secrets store is locked, so the value cannot be sealed again | |
| `asset_content_missing` | 409 | The asset's current content is not stored yet | |
| The codes of a create | | The clone is refused as a create in the destination: a taken name or key (`duplicate_deployment`, `secret_name_exists`, `plain_value_name_exists`, `asset_key_exists`), a directory that is not in the destination space (`vault_directory_not_found`, `asset_directory_not_found`), a node that may not run the space (`node_space_not_allowed`), a reference of the clone outside the destination and the global space, a domain the space may not publish | |
| The codes of an update | | A rewritten deployment or network policy is refused as the update it is, for example `network_policy_redundant` when the move puts both peers of a policy in one space | The referrer |

An unknown or unviewable object is an error of the request, not a refusal:
the preview answers it as an error too.

#### Preview

`POST /v1/moves/preview` takes `MovePreviewRequest{entity_type, entity_id,
space_id, directory_id}` and answers what the move would do now. The preview
of a deployment, a plain value or an asset is a read (`Engine.PreviewMove`):
it runs the code of the move under the read lock of the engine, up to the
point where the move would apply. The preview of a secret is a write
operation that stops before its first apply. The referrers and refusals of
both are the ones the move derives. A preview writes nothing and takes no id
and no block number. `entity_type` is `CORE_ENTITY_DEPLOYMENT`,
`CORE_ENTITY_SECRET`, `CORE_ENTITY_PLAIN_VALUE` or `CORE_ENTITY_ASSET`
(`400 move_preview_type_invalid` otherwise). `directory_id` is the destination
directory of a value or an asset.

`MovePreview` holds:

- `referencing_deployments` and `referencing_network_policies`: the
  referrers the move rewrites, with the block of the last write of each,
  ordered by id. A
  referrer the caller may not view is listed by id.
- `refusals`: every `MoveRefusal{code, message, entities}` that would stop the
  move, permission refusals first. `entities` is a list of
  `EntityRef{entity_type, entity_id}`. A list mismatch is never among them,
  because the preview takes no list. An empty list means the move would be
  accepted now.
- `grant_ids`: the grants that name the old object, by an entity reference in
  a rule or in a template argument, and that the caller may view. A caller
  with `access:view` may view all of them, and any caller may view a grant
  that selects it.
- `hidden_grants`: the number of such grants the caller may not view.

### Secrets
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/secrets/generate` | `SecretGenerateRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/reveal` | `SecretRevealRequest` | `SecretRevealResponse` | ANY_OF full |
| POST | `/v1/secrets/check-certificate` | `SecretCertificateCheckRequest` | `SecretCertificateCheck` | ANY_OF full |
| POST | `/v1/secrets/unlock` | `SecretUnlockRequest` | `SecretsStatusResponse` | ANY_OF full |

Plain values and encrypted secrets are immutable versioned rows. Setting an existing secret appends value version `vN`. A write of a plain value that changes its value appends `vN`; settings and deployment env refs pin exact values with typed pairs of the stable entity id and value version: `SecretRef{secret_id, version}` (an env var's `secret.secret`, a secret-valued setting, an ingress `cert_source.secret`) and `PlainValueRef{plain_value_id, version}` (an env var's `plain_value.plain_value`, a string or bool setting's `value.plain_value_ref`). A rename writes an update with the new key and the same value, so the value version stays. Delete writes a delete mutation and removes the identity row, its version rows and its key, so the name is free again; the log keeps the history. It is rejected while any setting or deployment config still references the entity (`reference_in_use`, the law of references of [the one write](#the-one-write)). A plain value is created, set, renamed, moved inside its space and deleted through the one write as entity writes. A secret is created, set, renamed and moved inside its space through the one write too, as writes of the groups of secret values and secret placement ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)), and deleted as an entity write. `/v1/secrets/create`, `/v1/secrets/set` and `/v1/secrets/rename` are removed, and `/v1/secrets/move` moves a secret to another space alone.

One write rolls deployment env refs to a new value version: it states the secret or the plain value with its next value, and each deployment that moves to the version the write makes. The client chooses the deployments, and the write is refused as stale when one of them changed since the client read it.

`POST /v1/secrets/reveal` is the only user-facing API that returns decrypted secret plaintext. It takes `SecretRevealRequest{secret_id, version}`, the same pair a reference pins, for exact-version reveal; list/state APIs return metadata only.

`SecretGenerateRequest` carries `system_space`. When it is set the secret is created in the root of space 0 and `space_id` and the directory are not read. It needs `secret:create` at the cluster level, and a name under `internal.` is refused with `secret_reserved_name`. Every other secret endpoint refuses an internal secret with the same code, after the access check in space 0, and a write of a secret refuses one as an `AccessRejection` (see [secrets.md](secrets.md#space-0)). A write that creates a secret in space 0 states `space_id` 0.

`POST /v1/secrets/generate` writes a secret value the caller never sees. It supplies a key and a generator specification, never a value, and receives only metadata, so a caller holding `secret : create` and nothing more — an agent session, under the builtin templates — can wire a fresh credential into a deployment without the plaintext reaching anywhere it can observe. It is create-only: an existing key is rejected, so it can never bury a value the caller cannot read back.

### Plain values

A `PlainValue` is written through [the one write](#the-one-write), and moved
to another space by a write of its move group ([Space moves](#space-moves)).

### Vault directories

The shared secrets/plain values folder tree; see [secrets.md](secrets.md). A `VaultDirectory` is written through [the one write](#the-one-write).

### Assets
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/assets/content` | `asset_id` and `version` query params | raw content bytes | ANY_OF full |
| POST | `/v1/assets/content` | raw content bytes, with or without a declared length | `StoredAssetContent` | ANY_OF full |

Assets are versioned file blobs stored as an identity row plus one row per content version (`assets`, `asset_versions`), surfaced on the stream as `Asset` payloads with `fs`, `space_id`, `sha256` (32 bytes), `size_bytes`, and `storage_key`. The stream's value history provides the space and content facet revisions. Content is written in two requests ([The content of an asset](#the-content-of-an-asset)): `POST /v1/assets/content` stores the bytes and writes no asset, and a create or an update of the `Asset` through the one write names them. An update that names other content makes the next content version. An update that changes the key or the directory alone keeps the content, the value version and existing pins, and is refused for a destination key that is taken. The stream carries only `Asset` metadata; content bytes are streamed exclusively by `GET /v1/assets/content?asset_id=N&version=V`, the same pair a spec pins. Every asset payload also carries the content's `storage_key`, the name of its local file and S3 object. Content of every size uses local primary storage while Backup is disabled and S3 while Backup is enabled; changing Backup starts an asynchronous placement transition. Storage placement is transparent to these asset endpoints. Workers stream required asset blobs on demand over the mTLS cluster asset endpoint during preparation. See [Assets](assets.md) for storage modes, transition status, retention, restore, and compatibility.

### Asset directories

The per-space asset folder tree; see [Assets](assets.md). An `AssetDirectory` is written through [the one write](#the-one-write).

### Cluster transport (mTLS listener)
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/cluster/github-credentials` | — | `GithubCredentials` | NO_AUTH |
| GET | `/v1/cluster/asset?asset_id=<id>&version=<n>` | query params | raw asset bytes | NO_AUTH |
| GET | `/v1/cluster/secrets` | `ClusterSecretsRequest` | `ClusterSecretsResponse` | NO_AUTH |
| GET | `/v1/cluster/configs` | `ClusterPlainValuesRequest` | `ClusterPlainValuesResponse` | NO_AUTH |
| GET | `/v1/cluster/issued-tls` | `ClusterIssuedTLSRequest` | `ClusterIssuedTLSResponse` | NO_AUTH |
| GET | `/v1/cluster/renew-certificate` | — | `ClusterRenewCertificateResponse` | NO_AUTH |
| POST | `/v1/cluster/chunks/sync` | `ClusterChunksSyncRequest` | `ClusterChunksSyncResponse` | NO_AUTH |
| POST | `/v1/cluster/chunks/upload-work` | `ClusterChunksUploadWorkRequest` | `ClusterChunksUploadWorkResponse` | NO_AUTH |
| POST | `/v1/cluster/chunks/uploaded` | `ClusterChunksUploadedRequest` | `ClusterChunksUploadedResponse` | NO_AUTH |
| POST | `/v1/cluster/connect` | stream `MsgToPrimary` | stream `MsgToSecondary` | NO_AUTH |

The three chunk calls are unary. A node lists its sealed log and metrics files, asks which to send to the archive bucket, and reports what it sent; the primary identifies the node from its certificate and touches only that node's records ([chunk-archive.md](chunk-archive.md)). They did not change `apigen.ClusterProtocolVersion`: a primary that predates them answers 404 and the node tries again an hour later.

Cluster secrets and plain values requests carry `SecretRef` and `PlainValueRef` lists. The primary authorizes a secret pair against the dependents of the requesting node's projection (`secrets.NodeRefs`: the secrets of the deployments assigned to the node and the certificate of the last issued attempt of each hostname it publishes) and a plain value pair against the deployment refs allowed for the worker. It decrypts/fetches only those values, and the worker keeps the plaintext values in memory and in its encrypted `local_runtime_inputs` cache.

There is no read of a projection outside a session. A worker that was just
accepted takes its first projection from its first session
([Node enrolment](#node-enrolment)).

`/v1/cluster/connect` is the long-lived bidirectional worker session. HTTP/2
request and response bodies contain unsigned-varint-length-prefixed protobuf
frames. The primary sends the node's pruned projection tree as a snapshot at
session start and an update for each block that changes a path the node
takes. Workers send `NetMapStatus` on the request stream: the block of the
frame they stored (`persisted_block_seq`), and the block whose network they
programmed (`applied_block_seq`) or the error that stopped them.

#### Status reports

A worker states the statuses of its instances as writes of the operation
group of instance statuses
([Operation groups](#operation-groups)). A write travels as
`MsgToPrimary.write`, a `NodeWrite{seq, write}` whose `write` is the
`WriteRequest` of [the one write](#the-one-write): the group and the
mutations. A mutation is one status with the version the node states for
it in its header: a create of the `InstanceStatus` for version 1, an update
for a later version, with the id of the instance as the id of the entity
(`apigen.InstanceStatusMutationOf`). A write holds statuses of any number of
instances, those of one instance in order of version.

The worker numbers a status when it writes it
(`storage/secondarydb/state`). Its table `scheduled_instance_status` is
keyed by instance and version, and the next status of an instance takes the
version after the last. The worker deletes no row. The sender reads a status
from its row, so the row holds every field of `InstanceStatus`,
`crash_reason` included. `TestAStoredStatusIsTheStatusThatWasWritten` states
every field and fails for a field a row does not return.

A snapshot frame carries, for each instance that has a status on the
primary, the version of the latest one (`ProjectionFrame.status_watermarks`,
read by the node as `NodeInstance.status_version`). The projection fold
holds it, from the header of each status write. A frame that is an update
carries none. A snapshot also carries the version of the latest status the
node stated of its reconciliation (`ProjectionFrame.node_status_version`,
[The statuses of a node](#the-statuses-of-a-node)).

The writes of a session share one numbering (`outbox.stateWrite` in
`app/secondary/core/session.go`): the node numbers each write it states,
whoever states it, and the primary answers each with its number. The
session of the primary submits one write at a time, in the order it reads
them. Two parts of a node state writes. The sender of the statuses is one
of them, and the other is the reports on an ACME attempt
(`SessionWrites.Write`, which waits for the answer of its write), see
[The reports of an ACME attempt](#the-reports-of-an-acme-attempt).

The statuses of a session have one sender (`statusSender`).
It states nothing before the first snapshot of the session. For each
instance it holds the version the primary holds, which starts at the
version the snapshot states, and at 0 for an instance that arrives in a
later frame, and which moves with each write the primary made. It states
one write at a time: the next is stated once the primary has answered the
last, and holds every status above the held version of every instance
that has one.

| The node's last status of an instance at a snapshot | What the node does |
|---|---|
| A version above the one the primary holds | It sends every status above the primary's version |
| The version the primary holds | Nothing |
| A version below the one the primary holds | It gives its last status the version after the primary's (`Service.AdoptStatusVersion`) and sends it |
| No status | It counts on from the primary's version: its first status takes the version after it |

- The statuses a snapshot leaves to state are one write, for all instances.
  A status written later is stated when the store publishes it, or once the
  write before it is answered, with every status of that instance the
  primary does not hold.
- A node is behind when its database was replaced, or when the primary wrote
  a status of the instance: an eviction and a restore write one
  (`nodes.Evict`, `nodes.InvalidateNodeRuntimeState`).

The session of the primary submits the write to the engine with the node as
its author (`Session.handleWrite`, `Engine.Submit`), and the engine decides
everything. The write is one block and the scheduler runs once, after the
last status. A standby that ran and then stopped inside one write is not
promoted. The primary answers with `MsgToSecondary.write_reply`, a
`NodeWriteReply{seq, refused, entity_ids}`: `refused` is absent for a write
that was made, and is the `OperationError` of [the reply of a write](#the-reply-of-a-write)
otherwise. A refused write wrote nothing. `entity_ids` lists the entity of
each mutation of a write that was made, in the order of the mutations. A
node reads it for the id of a session it created
([The session of an instance](#the-session-of-an-instance)).

| Refusal | When | What the node does |
|---|---|---|
| `AccessRejection`, with the position of each mutation | The node does not run an instance the write names: the instance is finalised, is placed on another node or does not exist | It states the write again without the statuses of those instances, and states no status of them again in the session |
| `Stale` | The first version the write states of an instance is not the one after the version the primary holds | It ends the session. The snapshot of the next session states the versions the primary holds |
| `GroupRejection` rule 60, rule 1, `Malformed` | The versions of one instance do not follow each other, a mutation is no status, a header and its body disagree | It ends the session |

The primary skips no version. A node states the versions above the one the
primary holds, which it knows from the snapshot and from the replies.

#### The node of the primary

The node of the primary is the runtime of a worker, run in the process of
the primary (`secondary.RunLocal`, started by `primary.Run`). It differs
from a worker in the connection alone.

The runtime of every node is two parts in one process: a core
(`app/secondary/core`), which holds `secondary.db`, the session, the
projection, the statuses and the data component, and a reconciler
(`app/secondary/reconciler`), which programs and reads the machine. The
core hands the reconciler a desired state and takes statuses back
([The node contract](#the-node-contract)). The reconciler does nothing on
the machine until its first snapshot: the primary's, or, when none arrived
after 15 seconds, the one the core reads from the tree it stored. See
[The first step](../future-work/node-core-and-reconciler-split.md#the-first-step)
of the split.

##### The node contract

The core and the reconciler meet through the messages of
`api-contract/model_node_contract.proto`, which `datamodel/reconciliator_contract/`
defines. They are values the core derives from the projection tree, not the
tree: the reconciler imports neither `lib/projection` nor the store of the
core, and the core imports nothing that programs or reads the machine
(`secondary.TestTheCoreAndTheReconcilerMeetThroughTheContractAlone`). The
two run in one process and hand each other the Go values; the protobuf
encoding is there for when they are separate processes.

| Message | Direction | What it holds |
|---|---|---|
| `DesiredState` | core → reconciler, `reconciler.Apply` | What changed since the last one: the block, whether it is a snapshot and whether the core read it from the stored tree, the id of the node and the cluster prefix on a snapshot, the instances (`InstanceState`, each with its latest status on a snapshot; the instance of the proxy among them), the live deployments, the network (`NodeNet`), the ACME attempts (`DesiredAcme`), the end of a session, the Nix store resets, the eviction, the software the node wants (`NodeSoftware`, on a snapshot when the state holds it and otherwise when the frame changed it), the profile and the version of the node's own entity (`node_version`) |
| `NodeNet` | inside `DesiredState` | The network of the node as the core derives it (`projection.ReadNet`): its WireGuard port, its peers with their underlay addresses, the routes to the prefixes other nodes host, the policy rules, the ingress publish set and the DNS catalogue. The reconciler turns it into the kernel intent (`network.RemoteOf`) and `netproxy` reads it from `netmapstate` |
| `ReconcilerStatus` | reconciler → core, `Config.Report` | One of: the status of an instance (`InstanceStatus`), the network applied for a block or the error that kept it (`NetApplied`), the facts of the node (`NodeFacts`), the status of the reconciliation of the node (`NodeReportedStatus`, once every part has an outcome) |
| `NodeFacts` | inside `ReconcilerStatus` | What the core states of the node in its request and its report: the underlay address once its route resolves, the WireGuard key, the host addresses or that they could not be listed, the architecture and the capacity once read, and the release of the agent that runs (`RunningRelease`) |

A field the core leaves out of a `DesiredState` is unchanged. A `NodeNet`
is checked by the core before it is handed over, so a network the
reconciler cannot convert is an error of the core, and the reconciler
reports it as the error of that block.

- **The connection** takes no socket and no certificate.
  `clusterserver.ServeLocal` serves the cluster mux on a listener of
  `lib/inproc`, as HTTP/2 without TLS over an in-memory pipe, and returns
  the client the node uses for the session and for every cluster call.
  The connection is the identity: `clusterhandler.VerifyLocalNode` states
  the identifier of the primary's node for every request on it, with no
  certificate and no remote address. The cluster handler holds the
  session as it holds a worker's.
- **What the node is given** in place of what a worker reads from its
  enrolment (`secondary.Local`): its identifier (`machine.id`), its id
  (`Engine.Self()`) and the underlay address. The prefix and its software
  come from its first snapshot, as on a worker.
- **Its database** is `secondary.db` in the data directory of the primary,
  beside `primary.db`: the statuses of its instances with the versions it
  numbered, the projection it last received and the runtime inputs,
  encrypted under the machine key. The node reads the machine key
  of the primary and never establishes one (`heldMachineKey`).
- **It is not enrolled**, renews no certificate, and is never evicted: no
  write evicts the primary's node.

What a session gives a worker, it gives the primary's node:

| What | How it reaches the primary, for every node |
|---|---|
| The status of an instance | A write of the group of instance statuses |
| The underlay address, the WireGuard key, the host addresses, the architecture, the capacity and the release of the agent | A write of the group of the report of a node, when they differ from the node's own entity in its projection |
| How the node stands against its software and its profile, the status of its proxy and the versions of the runtimes | A write of the group of the status of a node, once every part has an outcome |
| The connection status of the node, with the address of the session | The session being registered and ending |
| The network the node applied | `NetMapStatus`, which moves the barrier |
| What the node runs, its network, its live deployments, its ACME attempts | The projection frames of the session |
| A Nix store reset | `nix_store_resets` at the head of the session and on change |
| Secrets, plain values, asset content, issued TLS, GitHub credentials | The cluster calls (`/v1/cluster/...`), each checked against what the node's projection names |
| The reports on an ACME attempt | A write of the group of reports, over the session |
| The certificate of an ACME attempt | A write of the group of the certificate, over the session |
| Chunk records | The cluster calls |
| Logs, prepare output and metrics of the node | A request over the session, answered by the node (`webuihandler.NodeSessions`). The web handler reads no store of its own node |

The primary holds no second way of doing any row for its own node. While
its node has no session, the primary answers a request for the node's logs
or metrics as it does for a worker that is away.

A data directory with no `secondary.db`, which an install and a restore
make, gives the node of the primary an empty database, as a worker with a
replaced database has. It numbers its statuses on from the versions the
primary holds ([Status reports](#status-reports)). v0.0.644 made the file
from the primary's tables for a cluster of an earlier release
([Required release v0.0.644](#required-release-v00644)).

A write holds at most 1,000 statuses. A node with more to state drops the
oldest of an instance and numbers the rest again. Neither side implements
the limit: the primary does not count, and a node states what it has.

Eviction reaches a connected worker as a final `MsgToSecondary` with `evicted`
set, after which the primary ends the stream; a worker that reconnects later, or
that was offline when it was evicted, is rejected on `/v1/cluster/connect` with
`node_evicted` (`410 Gone`) before the first frame. Only that status carries the
meaning (`ApiErr.internal_err` never crosses the wire), so the worker treats an
`evicted` frame or a 410 on connect, and nothing else, as eviction: its core
writes an `evicted` marker in its data directory and hands the reconciler an
evicted desired state. The reconciler finalizes every instance it holds so
the operator tears the workloads down, removes every container after a grace
of 60 seconds, and deletes the issued TLS material, the WireGuard key, the
ACME account key, the rendered net state and the ingress certificate bundle.
The core then deletes its database, the machine key and the cluster TLS
material, and the process exits. Volumes and logs stay on disk. With the marker present the
secondary refuses to start until it is reinstalled. Any other failure, including
a plain 403, keeps the normal reconnect loop and never wipes anything.

Cluster sessions use a single protocol version, `apigen.ClusterProtocolVersion`
(bumped on any wire-incompatible change). Workers require the primary's
version marker before applying state, and the primary cancels sessions whose
worker hello reports a different version. A mismatch retries after the normal
reconnect delay. A worker on another protocol version keeps running what it
has and receives nothing. The upgrade of the nodes therefore moves secondaries first
and the primary last: a secondary on the newer version retries until the
primary follows. A worker left on the older version after the primary has
moved cannot receive its own upgrade and is upgraded on the node with
`opendeploy upgrade`. Version 16 removed the `instances`, `net_map`
and `deployments` sections of `NodeProjection`: a node takes all three from
the pruned tree in `tree`. Version 17 changed the `live` leaf of that tree
from a list of deployment ids to a list of `LiveDeployment` pairs, a
deployment id and the id of the volume it holds (see
[Volume removal](engine.md#volume-removal)). Version 18 removed
`NodeProjection.acme` (`AcmeState`, with its tag reserved): the ACME attempts
of a node are in the `acme` branch of the pruned tree, and `tree` is the only
field beside `block_seq`. A projection with no tree ends the session. Version 18
also added the four `/v1/cluster/acme/` calls and the method of an
`AcmeHttpChallenge` in `WorkerLocalNetState`. Version 19 changed `DeploymentRecord`, which
a node receives as the `config` of each assignment: it carries the
`WriteMetadata` of its write in field 3, and field 2, the former meta, is
reserved. A node on 18 reads every assignment as version 0. The same version
names the block in `NodeProjection.block_seq`, `ProjectionFrame.block_seq`
and the `persisted_block_seq` and `applied_block_seq` of `NetMapStatus`. The
field numbers of those four are unchanged.
Version 20 replaced `MsgToPrimary.status_write` (field 1, reserved) with
`status_batch` (field 13), replaced `ProjectionWatermark.updated_at` (field
2, reserved) with `version` (field 3), and replaced
`NodeInstance.status_watermark` (field 3, reserved) with `status_version`
(field 4) ([Status reports](#status-reports)).
Version 21 replaced `MsgToPrimary.status_batch` (field 13, reserved) with
`write` (field 14, a `NodeWrite`), and added `MsgToSecondary.write_reply`
(field 18, a `NodeWriteReply`). A node states its statuses as a write of an
operation group, and the primary answers each write. The same version
replaced the calls `/v1/cluster/acme/challenge`, `/v1/cluster/acme/ready`,
`/v1/cluster/acme/failure` and `/v1/cluster/acme/certificate` with writes
over the session, and moved the leaf
of an ACME attempt in the pruned tree from element 2 of its hostname (the
attempt alone) to element 3 (`NodeAcmeAttempt`, the attempt with its
version). A node reads the leaves of element 2 in a projection it stored
under an earlier version (`projection.ReadAcme`): it serves the
certificates and the answers of those attempts and reports nothing on them.
The first snapshot of a session replaces them. The same version removed
`ClusterHello.reported` (field 4, reserved) and the write of the node the
hello made: a node writes what it reads of itself with the group of the
report of a node, against its own entity, which the leaf `[3, node, 8]` of
the pruned tree holds with its version (`NodeEntityLeaf`). It also reserved
`NodeReported.host_addresses_unknown` (field 5) and added
`NodeReported.architecture` (6) and `NodeReported.capacity` (7), which a
request and a report state. In v0.0.644 the same version
also holds: a hello of the version and the protocol alone, sent once, with
`ClusterHello.runtime_versions` reserved; `NodeReported.agent` (8); the
group of the status of a node, whose writes a node states over the
session; and `ProjectionFrame.node_status_version` on a snapshot
([The statuses of a node](#the-statuses-of-a-node)). It also holds what the
sessions of the instances added: the group of the session of an instance,
`NodeWriteReply.entity_ids` (field 3), and `MsgToSecondary.api` (field 19,
an `ApiEndpoint` with the scheme, the host, the port and the CA of the Web
UI listener), which the primary sends once at the head of a session, after
its protocol version. The host is the first hostname of the listener, and
the underlay address of the primary when it has none. The CA is stated
when the listener serves the certificate the primary made itself.

## Adding new endpoints

A write of an entity is not a new endpoint. It is a kind of an entity type of [the one write](#the-one-write): a `state.Type` in `storage/primarydb/state` and its value and instance laws in `lib/laws/local.go`, with the entries of the entity in `lib/laws` when a law reads them. An endpoint is added for a read, for a protocol, and for a write the one write does not take.

1. Add the RPC to the `api-contract/*_service.proto` file for the listener it belongs on. Request/response message types go in the entity's `api-contract/model_<entity>_operations.proto`; if the endpoint returns a clean data model shape directly, define it in `api-contract/model/<entity>.proto` instead.
2. Run `bash api-contract/proto_generate.sh`.
3. Implement the handler method in the matching package under `backend/app/primary`: `webuihandler` or `clusterhandler`.
4. The JS client method is generated automatically in `frontend/src/capi/capi.js`.
