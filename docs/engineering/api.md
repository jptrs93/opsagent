# API design

## Overview

The API is HTTP + binary protobuf v3. Each service has its own file — `api-contract/api_service.proto`, `cluster_service.proto`, and `enrollment_service.proto` — holding its RPC definitions and per-route access policies; model messages are split per entity into `api-contract/model/<entity>.proto` (data model shapes) and `api-contract/model_<entity>_operations.proto` (endpoint request/response shapes). The generator concatenates every file into one schema before running, so a message defined in any of them is visible to all. The contract was written from the DSL under `datamodel/`: an entity shape is the DSL's and field numbers equal the DSL tags. The DSL states the target design, so it differs from the contract where the target is not built (a root key held as an entity, a signature on each mutation and a state root in each seal, a `WriteMetadata` with no `created_time`, no `NodeProjection` around a `ProjectionFrame`, a `ProjectionFrame` with no hashes and no status watermarks, which the primary sends at the start of a node's write connection). The files are one for each entity: `datamodel/core/` for the core entities, the sessions among them, `datamodel/reported/` for the statuses and chunk records, `datamodel/state_trees/` for the two state trees, the write metadata and the node projection tree, `datamodel/block_log_proposed/block.dm` for the block, `datamodel/wire/node_projection.dm` for what the primary sends a node, and `datamodel/materialised_node_local/netstate.dm` for the rendered `NetState`. Go and JS code is generated from the proto schema using [cleanproto](https://github.com/jptrs93/cleanproto/blob/main/README.md), the branch `feat/go-presence-and-oneofs` pinned by commit in `api-contract/proto_generate.sh` (a sibling `../cleanproto` checkout is used when present), whose Go output carries presence and unions: an `optional` field is a `Maybe[T]` (`Present`, `Value`), a `oneof` is a `<Msg>ValueOneof` struct of pointers of which exactly one is set, every message has `Validate()` from its `buf.validate` rules, `Encode()` panics on a message that fails validation, and `EncodeChecked()` returns the error instead. Ids are `uint64` on the wire and in Go. In JS a 64-bit integer field is a `bigint` unless it carries `(cp.js_type) = "number"`, which decodes to a number and throws beyond the safe integer range; every id, block number, write number, counter and epoch-millisecond field carries the option except the sample times `MetricsSample.time` and `NodeMetricsSample.time` (epoch milliseconds). Those two, the nanosecond fields `RawLogLine.time`, `LogRecord.time`, `LogChunk.min_time` and `LogChunk.max_time`, and the random file number `LogChunk.seq` stay `bigint`. `lib/network` keeps `int32` addressing ids internally and callers narrow at that boundary.

The split follows the security boundary, not just size: each service is served on a different listener with a different notion of caller identity, so which file an RPC lives in decides what can reach it.

| File | Service | Listener | Caller identity |
|---|---|---|---|
| `api_service.proto` | `ApiServer` | public front-end | per-route policy: `full` (an active user) or `locked` (a user awaiting approval) |
| `cluster_service.proto` | `OpsagentClusterV1` | cluster mTLS | client cert CN |
| `enrollment_service.proto` | `EnrollmentV1` | enrollment HTTPS | none — pre-certificate bootstrap |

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
decode failure, and `EnrollmentHello.cluster_protocol_version` is checked
against `apigen.ClusterProtocolVersion` (19) with `enrollment_protocol_mismatch`
(400) on a mismatch. The four node-local formats that outlive an agent
upgrade (`NetState`, `CertBundle`, `MetricsSample`, `RawLogLine`) keep every
tag.

## Mux and handler flow (Go)

- Routes use `http.NewServeMux()` with Go 1.22+ pattern syntax (e.g. `"POST /v1/auth/password/login"`).
- Each route decodes the request body, calls its generated service handler, and writes a binary response.
- Primary handlers are split by security surface, one per service file: `webuihandler.Handler` implements `ApiServer`, `clusterhandler.Handler` implements `OpsagentClusterV1`, and `enrollmenthandler.Handler` implements `EnrollmentV1`.
- Web UI auth is enforced by `webuihandler.Handler.VerifyAuth`; cluster peer identity comes from mTLS, while enrollment uses its dedicated request verifier.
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
| POST | `/v1/auth/invite/accept` | `InviteAcceptRequest` | `LoginResponse` | NO_AUTH |
| POST | `/v1/auth/recovery/redeem` | `RecoveryRedeemRequest` | `LoginResponse` | NO_AUTH |
| POST | `/v1/root/admins/list` | `RootAdminListRequest` | `RootAdminList` | NO_AUTH, the root key in the body |
| POST | `/v1/root/admins/create` | `RootAdminCreateRequest` | `LoginResponse` | NO_AUTH, the root key in the body |
| POST | `/v1/root/admins/recover` | `RootAdminRecoverRequest` | `LoginResponse` | NO_AUTH, the root key in the body |
| POST | `/v1/root-key/rotate` | — | `RootKeyResponse` | ANY_OF full |
| POST | `/v1/user-invites/create` | `UserInviteCreateRequest` | `UserLinkCreated` | ANY_OF full |
| POST | `/v1/user-invites/revoke` | `UserInviteRevokeRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/user-recoveries/create` | `UserRecoveryCreateRequest` | `UserLinkCreated` | ANY_OF full |
| POST | `/v1/user-recoveries/revoke` | `UserRecoveryRevokeRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/users/approve` | `UserApproveRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/users/reject` | `UserRejectRequest` | — | ANY_OF full |
| GET | `/v1/auth/current/session` | — | `LoginResponse` | ANY_OF full, locked |
| GET | `/v1/account` | — | `AccountView` | ANY_OF full, locked |
| POST | `/v1/account/rename` | `AccountRenameRequest` | `BlockFrame` | ANY_OF full, locked |
| POST | `/v1/account/password` | `AccountPasswordRequest` | — | ANY_OF full, locked |
| POST | `/v1/account/passkeys/delete` | `AccountPasskeyDeleteRequest` | — | ANY_OF full, locked |
| POST | `/v1/auth/passkey/register/start` | — | `WebAuthNOptionsResponse` | ANY_OF full, locked |
| POST | `/v1/auth/passkey/register/finish` | `WebAuthNFinishRequest` | `LoginResponse` | ANY_OF full, locked |
| POST | `/v1/auth/passkey/login/start` | — | `WebAuthNOptionsResponse` | NO_AUTH |
| POST | `/v1/auth/passkey/login/finish` | `WebAuthNFinishRequest` | `LoginResponse` | NO_AUTH |

### Agent sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/agent-sessions/instructions?user_id=` | query params | rendered markdown (HTML when `Accept` prefers it) | NO_AUTH |
| POST | `/v1/agent-sessions/request-start` | `AgentSessionRequestStartRequest` | `AgentSessionRequest` | NO_AUTH |
| POST | `/v1/agent-sessions/get-session` | `AgentSessionGetRequest` | `AgentSessionPickup` | NO_AUTH |
| POST | `/v1/agent-sessions/approve` | `AgentSessionApproveRequest` | `AgentSession` | ANY_OF full |
| POST | `/v1/agent-sessions/create` | — | `AgentSessionCreated` | ANY_OF full |
| POST | `/v1/agent-sessions/revoke` | `AgentSessionRevokeRequest` | — | ANY_OF full |

### User sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/user-sessions/revoke` | `UserSessionRevokeRequest` | — | ANY_OF full, locked |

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
- A cluster admin is sent the block frame of every block, with both frames
  and the `write_seq` of each stream, also when a frame holds no change
  (`treeFollower.step`). The frames give it the head of the log: the block,
  its time, the last event of each stream, and the size of the log in
  `log_size_bytes` ([The write log](#the-write-log)). The State page reads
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

The state of a cluster is two trees, one for each stream of the log: `core`
and `reported`. Their shapes are in `datamodel/state_trees`, and the frame a viewer is
sent is typed in `datamodel/wire/block_frame.dm`. The sessions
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
| core | `cluster / nodes / <id>` and the same for `network_policies`, `space_domain_policies`, `node_access_policies`, `grant_templates`, `grants`, `nix_store_resets`, `keyslots`, `user_invites`, `user_recoveries` | The entity |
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
| reported | `node_statuses / <node> / node_id`, `.../versions / <version>` and `.../versions_descriptor` | The same three for a node: its id, its latest `NodeStatus` and the number of statuses it had |
| reported | `log_chunks`, `deployment_metrics_chunks`, `node_metrics_chunks` | The chunk records. No viewer takes them |
| core | `sessions / <user> / user_id` | The id of the user |
| core | `sessions / <user> / agent_sessions / <id>` and `user_sessions / <id>` | The session |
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
  that is not final, the newest final instance of each ordinal that has no
  instance that is not final, and each version one of those instances pins.
  A deleted deployment keeps no final instance in the view state. It is in
  the view state while an instance of it is, with the version that deleted
  it. A status is in the view state when it is the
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
  | `NodeStatusCounts` | Status of a node | `latest` | History |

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
- No hash is sent to a browser.

A `BlockFrame` is `{block_seq, time, core, reported}`. `time` is the
primary's clock at the block: the time of its last event (`state.BlockTime`).
`core` is a `CoreFrame` and `reported` a `ReportedFrame`, each `{write_seq,
changes}`: the changes to its tree in the order they apply, and the number
of the last event of its stream at the block (the head of the stream in the
seal of the block). The two frames have the same fields today and are types
of their own. A block frame after the first holds a frame only for a tree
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
| `system_config`, `nix_store_resets` | `cluster:view` |
| `space_domain_policies` | `domain_policy:view` |
| `grant_templates` | Always |
| `grants`, `node_access_policies` | `access:view`. Without it, the path of each grant that selects the viewer |
| `users` | `user:view`. Without it, the viewer's own user. A viewer who is not a cluster admin does not take a locked user other than itself |
| `user_invites`, `user_recoveries` | The viewer is a cluster admin |
| `counts` of each tree | The viewer is a cluster admin. A count of every entity of a type says something about what another viewer may not see |
| `nodes`, `node_statuses` | `node:view`. Without it, each node that may run a space the viewer sees, the `_system` space not counted |
| `spaces / <space> / space` | Any rule of the viewer reaches the space |
| The deployments of a space, in both trees | The viewer may view every deployment of the space. A deployment a deny names is left out. Without the list, the element of each deployment an allow names |
| The secrets, plain values or assets of a space | `view` on the kind in the space |
| `vault_directories` | `view` on secrets or plain values in the space |
| `asset_directories` | `view` on assets in the space |
| An ACME hostname group | A deployment the viewer holds has a current version with an ACME route for the hostname |
| A network policy | A peer of the policy is in a space the viewer sees, or no peer of it names a space or a live deployment that exists |
| The viewer's own sessions | Always |
| `keyslots`, the chunk records | Never |

- A locked user opens no stream: the stream routes are not open to it
  ([auth.md](auth.md#scope-layer)).
- A viewer allowed one deployment of a space it does not otherwise see
  receives the element of that deployment and the space leaf. The secrets,
  plain values and assets the deployment names are not in its scope: it
  reads their ids in the deployment and not their names.
- A leaf is cleared of what no viewer receives before it is sent
  (`statetree.Public`): `Secret.sealed`, `User.authentication`,
  `User.password_hash`, `AgentSession.token.hash`, `UserSession.token_hash`,
  `UserInvite.token_hash` and `UserRecovery.token_hash`. A cleared field has
  no descriptor: no request returns it.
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
the data model (`datamodel/block_log_proposed/block.dm`): a header that names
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
| `acceptance` (`WriteAcceptance`), stated by the primary | `block_seq`, the block of the write. `write_seq`, the number of the event of the write in the stream of the entity. `time`, the primary's clock in epoch milliseconds |
| `authorship` (`WriteAuthorship`), stated by the author | `author_kind` and `author`: the id of the user, the node, the invite or the recovery, and 0 for the root key. `session`, the session a user's write was made in. `version`. `time`, the author's clock |
| `created_time` | The primary's clock at the first write of the entity |

The message is held in these places:

- A table. Every entity table has one `metadata` BLOB column that holds the
  encoded message (`pq/meta.go`). The reducer builds it from the header of
  the event of the write and from the row before the write.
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
  `pq.NodeStatusMutation(version, st)`). The first status of an instance or
  of a node is a create at version 1, and each later status is an update.
  `Queries.NextInstanceStatus` and `Queries.NextNodeStatus` build the write
  that states the version after the latest status, and every operation of
  the primary that writes a status uses them.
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
receipt: the one write, in every operation group; node evict; secret
create, set, generate, rename and move; asset upload; invite and recovery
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
- `Handler.writtenToWriter` skips the scope. The account rename uses it: a
  locked user reads its own leaf, and it has no stream to read it from.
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
status is the `secrets_status` sidecar. An agent that waited on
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
  (`datamodel/core/scalars.dm`: `Port`, `PositiveU32`, `PositiveU64`,
  `SpaceNumber`, `SingletonId`, `Name`, `FileName`, `Hostname`,
  `NonEmptyString`, `NonEmptyBytes`).
- **Built-in laws** are not written. A key is unique
  (`entity.<Root>.key`) and never changes (`instance.<Root>.key`), a
  reference names an entity that exists (`global.<Owner>.<field>.exists`,
  or `entity.` when a root refers to itself), and an enum with a
  `transitions` block moves along its edges alone.
- **The permissions of an author** are of the global level: they read the
  grants. The data model states no law for them.
- `e2e laws datamodel` lists every law with its identity. The `core`
  module states 143 laws (66 value, 40 instance, 24 entity, 13 global), and
  its keys, references and transitions imply 90 more. `RootKey` has no root
  number, since it is not built as an entity.

The code does not read the data model. Each rule is written by hand, and
the levels are checked in these places:

| Level | Checked | By |
|---|---|---|
| `value` | In `Submit`, on the goroutine of the caller, before the queue | `laws.Shape` (`lib/laws/local.go`) and the generated `Validate` of the body |
| `instance` | In the operation of the engine | `laws.Change` |
| `entity`, `global` | In the operation of the engine | `Type.Authorize`, `Type.Normal` and `Type.Context` of a `state.Type`, and the laws of `state/write_laws.go` over the law indexes |

What is not built:

- A refusal is a Go error that a handler maps to a wire error
  ([Submit](#submit)). It does not carry the identity of a law or a path
  into the value.
- The code and the data model do not state the same laws. The code holds
  rules the data model states no law for: the normal form of a body, the
  last cluster admin, the published hostnames, the permissions. The data
  model is the target design, and it states laws for entities the one
  write does not take.
- Only the pathways of `Submit` check laws. Every other writer holds its
  rules in its own operation ([The queue](#the-queue)).

##### Operation groups

An operation group is two things: a definition of the combinations of
mutations a write may hold, and the one pathway that runs such a write.

- A write states its group in `operation_group_id` (`OperationGroup`). The
  field is required. A write that states 0 or a number the primary does not
  take is refused (`400 write_group_unknown`).
- `Engine.Submit` dispatches on the group, with a switch in its body
  ([Submit](#submit)). A pathway is a method of the engine.
- A pathway checks that the mutations are a combination its group allows,
  checks the permissions of the author, and checks what its mutations can
  break. Two pathways need not check the same things.
- `Handler.PostV1Write` dispatches on the group too, for what a group needs
  beside the state: the admission of a write of entities
  ([Admission](#admission)), and the asset operation lock around a move of
  an asset (`assets.Store.Exclusive`).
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

The three move groups are in [Space moves](#space-moves). The rest of this
section is the group of entity writes.

##### Entity writes

| Entity | Kinds |
|---|---|
| `Space`, `VaultDirectory`, `AssetDirectory` | create, update, delete |
| `NetworkPolicy`, `SpaceDomainPolicy`, `NodeAccessPolicy` | create, update, delete |
| `AuthzGrant`, `AuthzGrantTemplate` | create, update, delete |
| `Deployment` | create, update, delete |
| `PlainValue` | create, update, delete |
| `Asset` | update (key and directory), delete |
| `Secret` | delete |
| `Node` | update (name, and a member between normal and draining) |
| `SystemConfig` | update |

Every other type and kind is refused (`400 write_not_writable`).

The rules of a mutation:

- A mutation states the version it makes. An update or a delete of an
  entity at version n states n + 1, and is refused when the entity is at
  another version (`409 version_conflict`). A create states `entity_id` 0
  and version 1, and the primary gives it the next id of its type.
- A write has no state between its mutations. Its mutations are accepted
  together or not at all, and they are applied as one event of one block.
  The state is checked as the whole write leaves it.
- A write names an entity once.
- An update that leaves the entity as it is, is refused
  (`400 write_unchanged`).
- The primary changes no field of what a write states. A body that is not
  in normal form is refused: a name or a key with surrounding space, a list
  of a policy that is not sorted and unique, a spec the deployment rules
  would rewrite (`400 deployment_not_normal`).
- A field that is fixed after the create and that the write changes is
  refused. The content of an asset, the network prefix of the settings and
  every field of a node but its name and its draining give
  `400 write_fixed_field`. The space of an entity and the `builtin` of a
  policy give the refusal of their type.
- A refusal names the mutation by its position (`state.Refusal`).

The write runs in three phases:

| Phase | Reads | Rules | Where |
|---|---|---|---|
| 1, `shape` | The request alone | The header and the kind, then the value laws of each body (`laws.Shape`), then the generated validation of the body | In `Submit`, on the goroutine of the caller |
| 2, `before` | The entity before each mutation | The permissions of the author (`Type.Authorize`), the version, the instance laws (`laws.Change`), and the normal form of a body that names another entity (`Type.Normal`) | On the engine's goroutine |
| 3, `check` | The state the write would leave | The ids of the creates, then the entity and global laws: the rules of a type that read other entities (`Type.Context`), and the laws for the keys the write made dirty | On the engine's goroutine |

Phases 2 and 3 run in one operation of the engine, so no other write falls
between them and no version is read twice. The permissions are of the
global level and are checked first in the operation, so a write of an
author who does not hold them is refused for that and for nothing that
reads more of the state.

The rules are in two places, by their [level](#laws):

| Level | Rules | Package |
|---|---|---|
| `value`, `instance` | The entity a mutation states (`laws.Shape`), and the entity before it (`laws.Change`). Both switch on the type of the entity and call the rule functions of `lib/authz`, `lib/deployrules`, `lib/netpolicy` and `lib/laws` itself | `lib/laws/local.go` |
| `entity`, `global` | Other entities, the laws over the indexes and the permissions of the author | `storage/primarydb/state` |

`apigen` holds the entities and the generated validation of their fields,
which is of the value level, and no rule beside it. What the pathway holds
for an entity type beside its value and instance laws is a `state.Type`:
the kinds it takes, how to read it, and `Authorize`, `Normal` and
`Context`. The rules of a type run ahead
of the generated validation of the body, so a refusal is the one the type
states.

The permissions of a write are read from its author, inside the engine
([Submit](#submit)).

The entity and global laws that have an index are checked against indexes
the engine holds beside the state trees (`lib/laws`, `state.Trees.Laws`).
The engine owns the index: it builds it from the tables at an open and
folds it from each applied mutation.

- `laws.Entries` gives the entries an entity contributes, as keys
  (`laws.Key`): a name, a vault key, an asset key, the identity, the volume
  and the placement of a deployment, and a reference to an entity. The
  engine folds the index from each applied mutation and compares it with a
  fresh build where it compares the trees.
- A write lays its delta over the index (`laws.Delta`). A key whose holders
  the write changes is dirty, and a law is checked for its dirty keys
  alone. A law that reads a second input states the keys a change of that
  input makes dirty (`Law.Marks`).
- Two laws are written once for every type: a key has one holder, and an
  entity that is referred to exists. The second refuses the delete of a
  space, a directory, a grant template, a secret, a plain value or an asset
  that another entity names, against the delete, and a reference to an
  entity that does not exist, against the referrer.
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
  needs beside the ones of a deployment: host mounts, the host network and
  privileged ports (`state.HostAccess`), and view on each value the write
  adds a reference to (`state.ViewOfAddedRefs`).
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

###### Admission

A check that reads beside the state is admission. It reaches a network, a
key or a lock that the engine does not hold, so the caller of `Submit`
makes it before it submits, and the engine does not repeat it.
`Handler.runWrite` is the caller of a write of entities:

| Admission | For | Reads |
|---|---|---|
| `deployments.Admission.Check` (`Handler.admitDeployments`) | A create or an update of a deployment | The repository of a Nix source, for a running deployment that the write starts or whose build the write changes (`GitVersions`); the content of each secret an ingress route names as its certificate, unless the spec differs from the one before it in its workload version alone (the secret manager) |
| `Handler.prepareSettingsWrite` | An update of the cluster settings | The asset operation lock, which it holds until the write ends; the rules on the change that the asset store and the storage of both settings state (`systemconfig.Service.CheckSettingsChange`); a web TLS certificate that parses; the listeners the settings name, which it binds |

- Admission runs before the engine checks the permissions of the write.
  `admitDeployments` therefore checks a deployment only when the caller
  holds `create` or `update` on it (`Handler.canAccess`), so a caller with
  no permission makes the primary reach no repository and open no secret.
  The engine refuses that mutation.
- A refused write gives the listeners back.
- After the write the handler does what follows it beside the state: the
  settings service reads the settings again (`Service.Reload`), and the
  secret manager drops what it holds of a deleted secret
  (`Manager.Forget`). The handler waits for the write with a context that
  is not the request's (`Handler.submit`), so a request that ends early
  does not skip them.
- Nothing depends on admission for the consistency of the state. A
  repository or a certificate can change between the check and the write.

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

The secret writes but the delete, the move of a secret, the asset upload,
the eviction of a node and the endpoints of sessions, users, invites and
recoveries do not go through the write.

#### The engine and a write

`state.Engine` (`storage/primarydb/state`) holds the tables, the node
projection tree, the state trees and the scheduler. It has two ways in:

| Way in | The caller hands | The rules of the write are in |
|---|---|---|
| `Submit` | An `Operation`: an author, an operation group and mutations of whole entities | The engine: the pathway of the group |
| `QueueOperation`, `state.Write` | A `WriteOperation`: a function that validates and writes | The function, which a domain package holds |

`Submit` is the way in of [the one write](#the-one-write). Every other
writer, authored or observed, uses the second: the secret writes, the
uploads, the sessions, users, invites and recoveries, the reports of a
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
  the pathway of the group. A group it does not take is refused
  (`ErrGroupUnknown`).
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
  found before it stopped (`Refusals []Refusal`), and `Error()` is the
  first. A `Refusal` is the error, the position and the type of the
  mutation it is stated against, and the entities it names beside it.
  `Refusal.Kind()` is why it was made: `KindDenied` for a permission
  (`ErrDenied`), `KindStale` for a version (`ErrVersion`), `KindInvalid`
  for a rule or a law. `Unwrap` gives the error of each refusal, so
  `errors.Is` finds a sentinel. An operation that is refused has touched
  nothing.
- **No failure of the store** is a kind of refusal. A storage error stops
  the process.
- **The context** of `Submit` withdraws an operation the engine has not
  taken yet. The context of `Wait` ends the wait and not the operation.
- **The permissions** of an operation are read from its author, in the
  operation, from the state before it (`Engine.accessOf`):

  | Author | Holds |
  |---|---|
  | A user | What its grants give. The engine keeps the rules of the grants and templates of the trees, and builds them again when a write changes one (`Trees.AccessGen`). A user in an agent session holds what a grant gives a delegate. Space 0 keeps its own rule (`authz.SystemSpaceAllows`) |
  | The node of the primary (`Engine.Self()`) | Every permission |
  | Another node, the root key, an invite, a recovery | None: the operation is refused (`ErrAuthor`, which is `ErrDenied`) |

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
author of the write:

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
(`acmeattempts.NodeDisconnected`, `acmeissue.DeleteHostname`, the `Apply` of
a `secrets.InternalWrite`); its checks are made before the write, in the
operation or in the `Check` of the `InternalWrite`.

##### The author of a write

An `apigen.Author` is a kind, an id and, for a user, a session: `UserAuthor(id)`
with `.InUserSession(id)` or `.InAgentSession(id)`, `NodeAuthor(nodeID)`, and
`UserInviteAuthor(inviteID)`, `UserRecoveryAuthor(recoveryID)` and
`RootKeyAuthor()`. A node covers the primary. `Author.Header(at)` is the
header of the events the author writes. There is no author that stands for
"the system", and no signed integer that encodes an agent.

| Author | Writes |
|---|---|
| The user of a request, in the session of the request (`apigen.Context.Author()`). An agent is the user in an agent session | Every write a user's request makes |
| The user, with no session | The write of a sign-in that opens the session (`startUserSession`), and the update of a user by a passkey ceremony (`users.UpdateMatching`) |
| An invite | The create of the user who follows it, with the count of the use on the invite (`users.AcceptInvite`) |
| A recovery | The new credentials of its user, the end of the sessions the user held, and the mark on the recovery (`users.RedeemRecovery`) |
| The root key | The genesis block of a cluster (`pq.CreateCluster`), the create of a cluster admin with its grant (`PostV1RootAdminsCreate`), the new credentials of a cluster admin (`users.RecoverWithRootKey`), and the unlock of the installer's restore. `Context.Author()` gives it for a request with no user |
| A node | What the node reported: an instance status (`instances.WriteReplicatedStatus`), its own addresses and keys (`nodes.go`, "report node"), a chunk sync (`chunks.Sync`), and the ACME reports (`acmeissue.PostChallenge`, `ReportReady`, `ReportFailure`) |
| The primary's node (`Engine.Self()`) | What the primary does of its own accord: the scheduler's rules, the sweeps, the status of an instance of its own node, the connection status of a node, the bookkeeping of an enrolment request and of an agent-session request, the built-ins a start brings to the definition of the release, what the installer writes after the genesis (the keyslots, the cluster TLS material, the settings), an internal secret (the ACME certificate with the registration of its attempt), the create and the deadline failure of an ACME attempt, the archived mark of a chunk record |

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
- Each start of the server reports the node as a worker's report does
  (`nodes.ReportNode` in `run.go`): the underlay address and the WireGuard
  public key, authored by the node. No start creates the node.
- The genesis block is authored by the root key
  ([The write log](#the-write-log)). The block is written before the
  installer makes the key, and an author is a label. The genesis of a
  cluster that v0.0.640 or an earlier release installed is authored by node
  0, a node that does not exist. No release after it writes as node 0.
- An author states no time of its own. `Header` sets `author_time` to the
  `time` of the event.

##### A block

A `state.Block` is what the engine writes to disk at one cut: the events of
the operations that ran since the cut before. It holds its SQLite
transaction as a `*sql.Tx`, the `*pq.Queries` that run in it
(`pq.Queries.Begin` returns both) and the `pq.BlockWriter` of the block. The
loop in `Engine.run` holds one open block. It is built before the loop and
again after each cut.

On disk and in a publication a block is an `apigen.Block`:

```
Block        {block_seq, epoch, core ?StreamBlock, reported ?StreamBlock, seal BlockSeal}
StreamBlock  {events []WriteEvent}
WriteEvent   {header EventHeader, mutations []Mutation}
EventHeader  {time, author_kind, author, session ?EventSession, author_time}
BlockSeal    {core StreamHead, reported StreamHead}
StreamHead   {write_seq, hash}
```

- The first block is 1, and blocks are numbered with no gap.
- `epoch` is 1 (`pq.Epoch`). There is no elector.
- An event is the mutations of one author to one stream in a block. An
  author that writes both streams leaves an event in each. A stream the
  block does not write is absent, and its head in the seal repeats the block
  before.
- `author_kind` is `USER`, `NODE`, `ROOT_KEY`, `USER_INVITE` or `USER_RECOVERY`. `session` is the
  `user_session` or the `agent_session` a user's write was made in, by the
  id of the session entity.
- `Block.Events()`, `Block.Mutations()` and `Block.Has(type)` read a block
  (`apigen/model_ext.go`).

`Open` reads the number and the seal of the last block from disk once
(`pq.LastSeal`) and panics if the read fails. The engine keeps both, and the
block after a cut is opened after them (`q.OpenBlock(last, seal)`), with the
number after the last. No operation reads the number of the last block to
find its own. The engine is the only writer of a block number.

For each operation the loop takes from the queue,
`Engine.processWriteOperation` runs these steps:

1. If the block has no transaction, the engine takes the write mutex, opens
   one and opens the block. The first operation of a block does this.
2. The engine reads its clock once. `b.Now()` is that reading for the
   operation and for the scheduler after it.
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
instance. Both state the same `time`.

After each operation the loop asks `Block.shouldFinalise()`. When the block
is finalised:

1. If the block holds a mutation, the engine seals it (`BlockWriter.Seal`):
   the head of each stream the block wrote takes its new hash, and the row
   of the block is written.
2. The transaction commits. This is the sync.
3. The engine keeps the number and the seal of the block as the last, and
   publishes the block to every subscriber as one `state.Commit` (see
   [Publication](#publication)).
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
one block (`state/multi_operation_block_test.go`). They check that each
operation of such a block has its own time and its own events, that the log
reads back as it was published and verifies, that a replay gives the same
tables, and that a walk written with a block for each operation and with
blocks of several operations leaves the same events and the same rows, apart
from the number of the block.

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
	Changes    []statetree.Change
	Projection projection.Changes
}
```

- `Block` is the block as the log holds it.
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
| The instance feed (`Engine.MustFetchScheduledSnapshotAndSubscribe`) | One `[]InstanceState` batch: the state of each instance that a mutation of the block names, by the instance or by its status |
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
  one pass over its mutations.
- **What the rules write is an event of the primary.** The engine opens the
  events of `Engine.Self()` before `reconcile` and closes them after it. The
  instances the rules write are therefore a second event of the block,
  authored by the primary's node, whoever authored the operation. The event
  states the time of the operation (`b.Now()`).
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
in `read`, so no block can fall between the read and the first frame. The
instance feed delivers one `[]InstanceState` batch for a block.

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

Both observed collections hold one row per parent in
`scheduled_instance_status` and `node_status`. An observed write is a write
operation like any other. A status is a version of the statuses of its
parent ([The version](#the-version)): the reducer writes it as the row of
its parent, whatever the row held, and the row carries the `WriteMetadata`
of the write, with the node that reported it as the author. `updated_at` is
the time the node observed the status, in nanoseconds. The reducer orders
nothing by it. The reported tree holds the row as the version it is, so a
browser takes each status leaf as it arrives and compares no clock.

The node that runs an instance numbers its statuses, and the primary takes
them in batches ([Status reports](#status-reports)). The primary's own node
writes the status of an instance it runs as the version after the latest
(`instances.WriteStatus`).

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

A report for an instance that has left the view state is taken like any
other (`instances.WriteStatus` reads the instance with `GetInstance`): it
becomes the latest status of the instance and a row of its history. No
frame carries it, because the frames carry the statuses of the view state.
Format 5 held no row for such an instance and refused the report.

#### Sidecars, grants, and visibility

Backup, ingress diagnostics, and secrets status publish through their owning
components, without the core lock or a block number. Each sidecar message replaces
that component's value. The stream sends the sidecars in its first message,
before the snapshot. The first block frame of a connection keeps the
client's sidecars unless the message holds a replacement.

Node access is the one sidecar derived from core state. `NodeAccessList`
holds, for every node the viewer may see, the visible spaces the node may
run under the [node access policies](../product/deployments.md#node-access-policies),
without the `_system` space, which every node runs. It exists because the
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
cleared by `statetree.Public`. A session is deleted only when a rejection
deletes its user (`users.Reject`); otherwise the tree holds every session
and grows unbounded, deliberately.

#### The write log

The log is a sequence of blocks (`pq/blocks.go`, the same in storage
formats 5 and 6). A block
is what one cut wrote: the events of each stream it writes, and the head of
every stream after it. Today a block holds the events of one operation. The
types are `Block`, `StreamBlock`, `WriteEvent`, `EventHeader`, `Mutation`,
`StreamHead` and `BlockSeal` of `api-contract/model/events.proto`
([A block](#a-block)), which follow `datamodel/block_log_proposed/block.dm`.
The storage that is to replace SQLite is discussed in
[event-log-storage.md](../future-work/event-log-storage.md).

| Table | Holds |
|---|---|
| `blocks (block_seq, epoch, core_write_seq, core_hash, reported_write_seq, reported_hash)` | One row for each block. The four columns after the epoch are the seal: the head of each stream after the block |
| `core_write_events` and `reported_write_events` `(write_seq, block_seq, time, author_kind, author, session_kind, session_id, author_time)` | The events of one stream, numbered by `write_seq` from 1 with no gap |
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
  no gap, in a converted log as in a new one. `pq.LastBlockSeq` is the
  number of the last block and `pq.LastSeal` is its seal. There is no
  counter table.
- **The epoch** is 1 in every block (`pq.Epoch`).
- **The genesis** is block 1 of a cluster: the two built-in spaces, the
  built-in node access policies, the default space domain policy and the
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
  a user, 2 for a node, 3 for the root key, 4 for a user invite and 5 for a
  user recovery. `author` is the id of the user, the node, the invite or the
  recovery, and 0 for the root key. `session_kind` is 0 for a write
  made in no session, 1 for a user session and 2 for an agent session, and
  `session_id` is the id of the session entity. An event the conversion
  made from the write of an agent has `session_kind` 2 and `session_id` 0:
  the old log did not record the session. `author_time` equals `time`.
- **The hash of a stream** is SHA-256 over three levels:
  `mutation = H(H(header), H(body))`,
  `event = H(header, the hash of each mutation, H(signature))` and
  `stream = H(the stream hash before the block, the number of the stream's
  field in Block, block_seq as 8 bytes, the hash of each event)`. A header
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
  ([Format version](#format-version)).
- **What the log does not hold**: a state root, a signature and a protocol
  version. Nothing outside the database holds a hash yet, so a later
  conversion can compute the hashes again.

The block writer (`pq.BlockWriter`) writes a block inside one transaction,
with the entity rows:

| Function | What it does |
|---|---|
| `q.OpenBlock(last, seal)` | Opens the block after the one numbered `last`, whose seal is `seal` |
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
| `pq.LastSeal()` and `pq.LastBlockSeq()` | The number and the seal of the last block. A log with no block is at 0 with the empty seal |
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
- A database with no row is measured when it is opened (`measureLog` in
  `pq.Open`): every block is read and encoded once. A database that
  v0.0.642 or an earlier release wrote last has no row.
- `state.Engine` reads the size at a start and adds the size of each block
  it seals (`Engine.LogBytes`). A `state.Commit` carries it as `LogBytes`,
  and the event stream sends it to a cluster admin in each block frame.

The entity tables hold the state trees: a row for every entity that is not
pruned ([State trees](#state-trees)). They are a function of the log, and a
replay of the blocks builds them again. Production code reads the log
tables in three places: a replay (`RebuildFromLog`), the backup
(`WriteBlocks`, [backup.md](backup.md)), and the read of the last block and
its seal at start (`LastSeal`, `LastBlockSeq`). `pq.Blocks`, `pq.StreamBlocks`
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
- The classes are not the view state. The view state also holds the newest
  final instance of each ordinal and the version it pins, which are
  `finalised` and history here.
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
format up to v0.0.641 wrote it again at an upgrade (see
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
`node_access_policies`, `authz_grant_templates`, `authz_grants`) holding the
payload's facts as columns (a document blob where the payload nests one: the
`UserAuthentication`, the `NetworkPolicy`, the `SpaceDomainPolicy`, the
`NodeAccessPolicy`, the `AuthzGrantTemplateSpec`, the whole `AuthzGrant`)
plus `metadata`, the `WriteMetadata` of the last write; the payloads carry
no author, so the author of a row is the author of the event that wrote it.
The snapshot emits each as one entry. `GetSpace`, `GetUserRow`,
`GetNetworkPolicy`, `GetAuthzGrantTemplate`, and `GetAuthzGrant` return
`sql.ErrNoRows` for a deleted entity. A delete prunes an entity of these
types. Nothing writes one of them again at a start that the genesis or a
user wrote: the default domain policy is in the genesis, so one an operator
deleted stays deleted.
`pq.NetworkPolicyEvent` is the backend's row view of a live policy: the
`WriteMetadata` of its last write plus the payload.

The chunk records (`LogChunk`, `DeploymentMetricsChunk`, `NodeMetricsChunk`,
entity types 24 to 26) are latest-only reduced types in `log_chunks`,
`deployment_metrics_chunks`, and `node_metrics_chunks`. A record a node
listed is authored by that node (`chunks.Sync`), and the archived mark of a
record is authored by the primary's node (`chunks.markArchived`). They are
the one entity class no browser receives: `Snapshot` leaves them out,
`SnapshotAll` includes them for the rebuild checks, and no scope takes their
lists of the reported tree. Evicting a node releases its records in the
block of the eviction. The records and their writers are described in
[chunk-archive.md](chunk-archive.md).

#### Sessions, resets, keyslots, and the system config

Sessions, Nix store resets, keyslots, and the system config are reduced
rows too: `agent_sessions` and `user_sessions` keyed by an id from
`entity_ids` with `session_id` unique (the id inside the token; the payload
carries both as `id` and `session_id`), one row per
session whose `status` or `revoked_at` the writer rewrites in place inside
a write operation, where the state-machine guards live (a pending agent session is
approved once, an approved one claims its token once, a revoked one stays
revoked); `nix_store_resets` keyed by an id with `repo` unique, a repeat
request an update of the same row; `secret_keyslots` keyed by an id from
`entity_ids` with `(kind, node_id)` unique, the payload's `wrapping`
(`machine_key{node_id}` or `recovery_code{kdf_salt}`) stored as the `kind`,
`node_id`, and `kdf_salt` columns, with node eviction emitting a delete per
slot of the node (`NodeSecretKeyslotDeletes`);
`system_config`, a single row with id 1 (`SystemConfigEntityID`) whose
revision is the block of its last write (`pq.SystemConfigRevision`). None of
these rows is garbage collected. Every mutation keeps the whole document, so
the write log alone replays each entity's history. The id of a session row
is what the header of an event names as its session (`EventSession`).

#### Nodes, deployments, and instances

`nodes` is one row per node keyed by its entity id (`NextEntityID`), with
the operator and reported facts as columns (`roles` and
`host_addresses` as JSON lists, `underlay_address`, `wg_public_key`,
`host_addresses_unknown`, `enrollment_requested_at`, `enrolled_time`,
`metadata`) and `identifier` unique. `CurrentNode` is the row joined
with `node_status`. Writers build the next row in memory
(`pq.NewNode` allocates the id;
`nodes.appendNodeVersion` applies a change to a `CurrentNode`) and write it
with `pq.NodeMutation(kind, node)` (`nodes.applyNode`); nothing is written
until `b.Apply` reduces it, so a writer that needs the new row after
building it uses the value it built rather than re-reading, with the
metadata `b.Apply` returned. `Node.last_enrollment_requested_at` (the
`last_enrollment_requested_at` column) is the time of the newest enrolment
request the node made. A writer sets it with `enrollment_requested_at` and
keeps it when the request ends, and a fresh request is given a time above
it (`nodes.nextEnrollmentRequestedAt`). A node whose requests all ended
before the conversion to format 6 holds none, so its next request is not
compared with them.
`pq.NodeEvent` is the backend's row view (`WriteMetadata` plus `Node`).
`node_status` persists `runtime_versions`, and `node_status_history` holds
every status the node had
([Snapshot and observed state](#snapshot-and-observed-state)).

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
instance of the view state pins, and the version that deleted a deployment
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
`node_id`, `instance_ordinal`, `state`, `in_view`, `metadata`) with the
`(deployment_id, instance_ordinal, id)` and `node_id` indexes. No rule
prunes an instance, and its latest status and the statuses it had stay with
it. The reducer marks the view state at the close of an event, once per
deployment the event touched (`markDeploymentView`): a finalized instance
leaves the view state when its deployment has no current row, when a
non-final instance exists at its ordinal, or when a newer final instance of
the view state exists at its ordinal; then a version that is neither current
nor pinned by an instance of the view state leaves it. Nothing returns to
the view state, and no row is removed. The marks at the close of an event
are a function of the marks before it and the rows after it, so a replay
that closes after each event, as a live write does, gives the same marks.
The scheduler builds an instance in memory (`newInstance`; the id comes
from `NextInstanceID`) and writes a create or a change of state as
`pq.InstanceMutation(kind, instance)`. `ListAllInstances` is every row,
`ListViewInstances` and `ListViewInstancesOf` are the view state,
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
id 1; `pq.DataModelFormatVersion` is 6). `pq.Open` checks it before
applying the schema (`pq/format_version.go`). No open converts a database.

| What the database holds | What the open does |
|---|---|
| No tables | The open panics: the installer creates the database of a cluster (`pq.CreateCluster`, which applies the schema files, stamps 6 and writes the genesis block) |
| Tables and no row, or a row below 6 | The open panics and names v0.0.641 as the release to start first |
| A row of 6 | It is opened |
| A row above 6 | It was written by a newer release. The open panics and says so |

v0.0.641 and v0.0.638 are required releases: every cluster starts each
once, in order, before it starts a later release. v0.0.641 converts a
database of format 4 or 5 to format 6 and a worker database to format 4,
and it writes `machine.id`. The code for a database or a node that never
started a required release is removed in the release after it
([Required release v0.0.641](#required-release-v00641),
[Required release v0.0.638](#required-release-v00638)). A database from
before v0.0.616 starts v0.0.614, v0.0.615, v0.0.616, v0.0.638 and v0.0.641
in turn.

The secondary keeps its own version, 4, under the `local_kv` key
`format_version` (`sq/format_version.go`). Its open refuses a missing
value and a value below 4, naming v0.0.641, and a value above 4. Format 4
keys `scheduled_instance_status` by instance and `version`
([Status reports](#status-reports)).

The cluster protocol is 20 (`apigen.ClusterProtocolVersion`): a node
reports its statuses as batches of versions, and a snapshot states the
version of the latest status the primary holds in place of its time. On 19
a node sent one `InstanceStatus` in `status_write` (field 1 of
`MsgToPrimary`, now reserved) and the primary ordered the reports by
`updated_at` (see [Cluster transport](#cluster-transport-mtls-listener)).

What each format brought:

| Format | Written by | What it brought |
|---|---|---|
| 3 | v0.0.636 to v0.0.638, by conversion | A grant is an entity that selects its users, and the global rule is gone (entity type 14 and entity ref target 11 are retired) |
| 4 | v0.0.636 to v0.0.638 | A deployment, a secret, a plain value and an asset have one space in every logged payload. The space of an instance (`Instance.space_id`, field 5) and the spec version columns are gone |
| 5 | v0.0.639, v0.0.640 | The log as blocks, with a table of events for each stream ([The write log](#the-write-log)). The metadata of a write as one `metadata` column of every entity row ([Write metadata](#write-metadata)). The author of every write as a kind, an id and a session. The delete of a deployment as its next version. The entity position of a rule limited to deployments. The reason of a crash in the status row of an instance. A status on a user, no kinds of a user session and no master password ([auth.md](auth.md)), with the user invite (28) and the user recovery (29) as new entity types |
| 6 | v0.0.641 | See below |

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
- It holds the time of a node's newest enrolment request on the node
  (`last_enrollment_requested_at`).
- It holds the operation group of a write in the header of its event (the
  column `operation_group` of both events tables), and it holds the place
  of a signature in each event and not in each mutation
  ([The write log](#the-write-log)).
- It holds what a delete pruned as counts (`pruned_counts`,
  [State trees](#state-trees)).

The files `<db>.pre-format-3` to `<db>.pre-format-6`, which the
conversions of earlier releases left beside the database, can be deleted.

#### A log that a conversion wrote

The conversions are gone, and the log of a cluster that ran them keeps what
they wrote. v0.0.639 to v0.0.641 converted the log of format 4 to blocks,
and v0.0.641 restated the reported stream and sealed every block again.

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
- **Enrolment requests.** A request for enrolment that ended before the
  conversion to format 6 is not held on its node: the old payloads do not
  state it apart from the request that is open.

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

`/v1/deployments/log-query` is a one-shot structured log search over a single deployment's stored logs (parquet archive plus WAL tail): it returns the newest matching parsed records (capped at 5,000), a per-level histogram over the full range, the total match count, and per-field sampled value stats (top-10 values, coverage, and an other bucket over the newest 5k matched records — this feeds the sidebar with no extra request), all in one response. The primary proxies the request over the cluster session to the node hosting the deployment; the node builds the complete response and sends it back as a single message. `deployment_id = 0` with `target_node_id` addresses a node's system log, which is the log of the opendeploy system deployment on that node and is authorized as that deployment's `view_logs` in the system space. A deleted deployment is queried by its id and routed as described under [Reading a deleted deployment](#reading-a-deleted-deployment). The endpoint does not tail live output. The storage and query engine behind it are in `docs/engineering/log-storage.md`.

`/v1/deployments/run-report` summarizes one run of an instance: placement identity (deployment version, node, instance ordinal), started/stopped times, the container's exit code, and the last 20 log lines. Runs have no stored entity — the report is reconstructed from the statuses the instance had (`scheduled_instance_status_history`), for any instance of a deployment the caller may read, in the view state or not: a run's rows are those with `number_of_restarts = run - 1`, its start is `last_restart_at`, and its stop is the `updated_at` HLC of the run's first STOPPED/CRASHED row, which also carries `exit_code`. `crash_reason` is the reason on the run's latest CRASHED row that has one, and is set only when the agent ended the container itself or could not start it (`docs/product/deployments.md`, RunnerStatus). The exit code is absent when the runner never observed the exit (rows written before the field existed, pre-spawn failures, the internal systemd runner, or an exit during an agent restart); the stop time is the status-write time, so it lags the true exit in the agent-restart case. Log lines are fetched only for finished runs, via an internal log query bounded to the run's time window, filtered by run and instance ordinal, and routed to the instance's node (which can differ from the deployment config's node during a cross-node move). Log fetch failures and gaps are reported in `warnings` rather than failing the request. Authorized with the same view-logs verb as `/v1/deployments/log-query`.

`/v1/deployments/prepare-output` streams raw prepare/build output chunks for one version of a deployment. The request names the deployment and a `version` (field 3), the deployment version of the instance that prepared. `version=0` asks for the latest: the version of an instance that is preparing, or else of the newest instance that has a preparer status, and on the primary the current version when no instance has one. The stream tails while that preparation is still active. `spec_version` (field 2) is removed and reserved. Output written by a release up to v0.0.635 is stored under the spec version and is not served.

`/v1/deployments/recently-deleted` lists deleted deployments, each as its last version and the write that deleted it, newest deletion first. A deleted deployment is state: its versions stay in `deployment_versions`, and the list is read from that table. The caller sees the deleted deployments of the spaces it may view deployments in. The request carries three fields:

- `limit` is the page size. A value of 0, below 0 or above 200 is the default of 25; no rule prunes a deleted deployment, so the list grows and a page stays bounded.
- `offset` is the number of deployments to skip from the newest deletion. A value below 0 is 0.
- `space_id` is optional and keeps the deployments whose last record is in that space. Absent means every space the caller may view.

The response carries the page in `items` and, in `total`, the number of deleted deployments the caller may view under the space filter over all pages. A deleted deployment never leaves the list, so a later page only shifts when a new deletion arrives. Internal `opendeploy` deployments are omitted because they are recreated by the primary rather than through `/v1/deployments/create`.

#### Reading a deleted deployment

A delete removes the current row of the deployment. Its versions, its instances and their statuses stay in the entity tables, and the last version is the one that deleted it. Five read endpoints answer for a deleted deployment: `/v1/deployments/history`, `/v1/deployments/versions`, `/v1/deployments/log-query`, `/v1/deployments/run-report` and `/v1/metrics/query`. Each resolves the deployment id to its last record with a document (`readableDeployment` in `webuihandler/deployments.go`, `pq.GetDeletedDeployment`) when no deployment that is not deleted has the id. The access check uses the space of that record with the verb the endpoint uses for a deployment that is not deleted: `view` for history and versions, `view_logs` for the other three. A caller without `view` gets not found, as for a deployment it may not see.

- History returns every version, with the version that deletes as its newest version, and every instance.
- Versions reads the source of the last record.
- A log query goes to one node: the node of the deployment's newest instance, or the placement node of the last record when it had no instance.
- A metrics query fans out to every node an instance of the deployment ran on, and to the placement node of the last record. A node that does not answer becomes a warning, as for a deployment that is not deleted.
- A run report reads its instance from the table. Its `deployment_version` is the version the instance pinned, and its log lines come from the instance's node.

The nodes keep logs and metrics by deployment id and apply no liveness check, so a query returns what the node still holds: 30 days of logs and the retained metrics days. A node that has left the cluster or is not connected answers as it does for a live deployment. The archive bucket is not read.

Every other endpoint treats a deleted deployment as not found. That covers the write endpoints and `/v1/deployments/prepare-output`. `/v1/metrics/latest` reports running containers and volume directories and drops entries of a deployment that is not live.

OpenDeploy self-updates are plain deployment updates through the write, one per node. The Web UI's system-deployment upgrade overlay orchestrates the rollout client-side: it updates secondaries one at a time, waits for each node's runner to report the new version, upgrades the primary last, and halts on the first failure. There is no server-side bulk-upgrade endpoint.

### Metrics
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/metrics/query` | `MetricsQueryRequest` | `MetricsQueryResponse` | ANY_OF full |
| POST | `/v1/metrics/latest` | `MetricsLatestRequest` | `MetricsLatestResponse` | ANY_OF full |
| POST | `/v1/metrics/nodes/query` | `NodeMetricsQueryRequest` | `NodeMetricsQueryResponse` | ANY_OF full |
| POST | `/v1/metrics/nodes/latest` | `NodeMetricsLatestRequest` | `NodeMetricsLatestResponse` | ANY_OF full |

`/v1/metrics/query` returns one deployment's container resource metrics rolled up onto an aligned time grid. The request carries the deployment, a `[time_start, time_end)` range (default the last hour, capped at 92 days), an optional `step_ms` (the server picks a step from a 10 s to 24 h ladder targeting about 300 buckets when it is 0 or below the 10 s sampling interval), optional `instance_id` / `deployment_version` / `run` scope, and the metric names wanted (empty = all 56). The response is a `MetricsSeries` per (run, metric): counters (`cpu_*_usec`, `io_*`, `net_*`, `mem_oom*`, `psi_*_total_usec`) come back as per-second rates, differenced between consecutive raw samples of the same run and averaged into each bucket weighted by overlap, so a counter reset drops one pair rather than producing a negative rate; gauges and kernel averages are the bucket mean; `volume_bytes` and `volume_inodes` are held readings (`kind` 3), returned as one series per deployment and node with the run fields zero, carrying the last reading forward and ignoring the instance, version and run scope; a bucket with no data is `NaN` on the protobuf wire and `null` in the JSON rendering (`encoding/json` rejects NaN, so `MetricsSeries` carries a hand-written marshaller in `apigen/metrics_ext.go` that maps NaN to `null` and back). The primary pins the step, fans the request out to every node that holds an instance of the deployment (the configured node plus any node still carrying one during a move), and concatenates the series; a node that fails becomes a warning unless it was the only one. For a deleted deployment the nodes are those its logged instances ran on ([Reading a deleted deployment](#reading-a-deleted-deployment)). Authorized with the same view-logs verb as `/v1/deployments/log-query`. Storage and the raw sample schema are described in `docs/engineering/metrics.md`.

`/v1/metrics/latest` is the live overview: the last sample per running container on every connected node, each with the per-second rate of every counter against the previous sample of that run. The primary fans out to all connected workers with a 5 s budget, folds a failed node into `warnings`, and filters entries to deployments the caller may view logs for; a container whose deployment is unknown (deleted) is dropped. `volumes` lists the last measured size of every volume directory on those nodes (`deployment_id`, `node_id`, `time`, `bytes`, `inodes`, `walk_ms`), whether or not the deployment is running, under the same filter; the primary stamps `node_id` with the node it asked.

`/v1/metrics/nodes/query` returns one node's host metrics on the same aligned grid. The request carries `node_id`, the `[time_start, time_end)` range and optional `step_ms` with the defaults of `/v1/metrics/query`, and the metric names wanted (empty = all). The response is one `NodeMetricsSeries` per metric with the same `kind` values and the same JSON `null` for an empty bucket. The names are the columns of `NodeMetricsSample` (`cpu_*_usec`, `cpu_count`, `load1`/`load5`/`load15`, `mem_*`, `swap_*`, `psi_*`, `net_*`, `io_*`, `fs_data_*`) plus four gauges derived at read time: `mem_used`, `swap_used`, `fs_data_used_bytes` and `fs_data_inodes_used`. The caller must be able to see the node: view on the node, or a visible space the node may run. An unknown or hidden node answers `node_not_found`. The primary answers for itself from its own store and asks a secondary over the cluster session with a 20 s budget; a node that is not connected answers `secondary_not_connected` with 502.

`/v1/metrics/nodes/latest` is the live node overview: the last `NodeMetricsSample` of the primary and of every connected secondary the caller can see, each with the per-second rate of every counter against the sample before it. The sample carries the data filesystem as `fs_data_*` and any other filesystem under an OpenDeploy root in `extra_filesystems`, keyed by mount point. The primary fans out with the 5 s budget of `/v1/metrics/latest` and folds a failed node into `warnings`. It stamps every entry with the node it asked, so a node cannot report under another node's id. A node that is not connected has no entry.

### Archive
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/archive/status` | `ArchiveStatusRequest` | `ArchiveStatusResponse` | ANY_OF full |

`/v1/archive/status` counts the chunk records of every node by chunk type: records whose file the node still holds, records the archive bucket holds, and records still to send, each as a count and a byte total, with the time of the newest archive confirmation. `enabled` is true while both the backup bucket and the archive setting are on. The caller needs view on nodes in every space. The records are described in [chunk-archive.md](chunk-archive.md).

### Nodes
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/nodes/evict` | `NodeEvictRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/nodes/exposure` | `NodeExposureRequest` | `NodeExposure` | ANY_OF full |
| GET | `/v1/nodes/enrollments/info` | — | `NodeEnrollmentInfo` | ANY_OF full |
| POST | `/v1/nodes/enrollments/accept` | `EnrollmentAcceptRequest` | `EnrollmentRequestStatus` | ANY_OF full |

Which node may run which space's deployments is decided by the node access policies, not by the node entity. A node's visibility for a space-limited viewer follows from them (`nodeVisibleIn` in `webuihandler/node_access.go`).

A node access policy is written through [the one write](#the-one-write) (`NodeAccessPolicy`). A create, an update and a delete need the matching verb on the `access` kind. An update of a built-in may only change `disabled`, and `system_everywhere` stays enabled. Each is refused with `409 node_access_policy_placements_in_use` when the result would leave a placed deployment on a node that may no longer run it. `POST /v1/nodes/allowed-spaces` was removed with the per-node list. See [Deployments](../product/deployments.md#node-access-policies) for the model.

The name and the draining of a node are updates of the `Node` through [the one write](#the-one-write) (`node:update`). No other field of a node is written there. An update of the status moves a secondary between `NORMAL` and `DRAINING`. Draining is a placement cordon only: the node stays a member, its workloads keep running, and creating a deployment on it or moving a running workload onto it is rejected with `node_draining` (`409 Conflict`). Updates to a deployment already on the node that leave its workload stopped still go through.

`/v1/nodes/evict` (`node:delete`) removes a secondary from the cluster in one block: the node moves straight from any member status to `EVICTED`, every non-final instance on it is finalized with a status tombstone, its per-node system deployments (`opendeploy`, `opendeploy-net`) are deleted, and its observed status is tombstoned. The request carries `expected_block_seq`, the block of the node's last write as the operator reviewed it (`node_version_changed` when the node has a newer write). User deployments pinned to the node are not moved or deleted; without `force` their presence rejects the eviction with `node_has_deployments` (`409 Conflict`), with `force` they stop and stay pinned until the operator retargets them. The primary cannot be drained or evicted (`node_is_primary`). The scheduler never places on an evicted node, the netmap omits it, and every cluster endpoint authorizes only member statuses, so an evicted node's still-valid client certificate buys it nothing. Eviction is irreversible: the identifier is refused at enrollment forever (`enrollment_identifier_evicted`, `409 Conflict`), and the only way back is a reinstall, which generates a new key and therefore a new identifier.

`/v1/nodes/exposure` (`node:delete`) reports what an evicted or member node has ever been given, computed from every instance the node was given (`pq.ListInstancesForNode`; no rule prunes an instance, so the list is whole): the deployments that ran on it, the secret and plain value versions their env referenced, the deployments whose issued TLS material it held, the hostnames it published that have an issued ACME certificate (read from the issued attempts), and whether it was handed the GitHub token. It is the rotation checklist for a machine that is no longer trusted.

The `Node` payload splits lifecycle (`status`, `enrollment_requested_at`),
operator fields (`operator`), and reported facts (`reported`: `identifier`,
`underlay_address` as an `IpAddress`, `wg_public_key`, `host_addresses` as
`IpAddress[]`, `host_addresses_unknown`).
`NodeStatus` contains connection information, remote address, binary version,
and a monotonic nanosecond `updated_at`. Both enrollment and cluster hellos send the
same `NodeReported` bundle. `host_addresses_unknown` preserves the previous
inventory when enumeration fails; a successful empty list clears it. Identical
reports append nothing. Acceptance checks
`expected_block_seq`, writes one event, and clears the pending timestamp;
first cluster hello therefore adds no trailing node events. An unaccepted
session disconnect cancels its request, and a session expires after ten minutes.
For admitted nodes either outcome clears the request without changing membership.
The flat hello fields and the legacy `node_statuses` table were removed after the
v0.0.587 rollout; a hello without `reported` is rejected.

Workers use `EnrollmentV1` only when local cluster CA/cert/key material is missing. The enrollment listener is HTTPS using the primary server certificate. Because workers do not yet have a trust root, secondary installs pin the enrollment listener's `sha256:` SPKI fingerprint from authenticated `GET /v1/nodes/enrollments/info`; the worker verifies the presented TLS certificate matches that fingerprint before sending its CSR. In production, the public enrollment listener also applies the same generated-mux middleware approach as the web UI: per-client-IP request admission is limited to a burst of 5 and a refill rate of 0.2 requests/second. Before the first hello the worker generates its TLS private key, writes it to `/var/lib/opendeploy/tls/node.key`, and derives its `requesting_machine_id` from it: the lowercase hex SHA-256 of the key's SubjectPublicKeyInfo, 64 characters, which also fits the X.509 CN length bound. Every retry and restart of a pending enrollment therefore presents the same key and identifier, and the worker logs the identifier when enrollment starts so an operator can compare it against the pending request in the UI. The worker sends the identifier plus a PEM CSR whose CN is the identifier, then keeps the stream open until an operator accepts the request. The primary verifies the CSR signature, that the CN equals the reported identifier, and that the identifier equals the SHA-256 of the CSR's public key; a hello that fails any of these is rejected with `enrollment_invalid_csr`. Because the identifier is bound to the key, nobody without the private key can produce a valid hello for it, a different key is a different identifier and lands on its own request, and the primary keeps no server-side pin. A hello that reconnects with the same identifier replaces the earlier stream for that request. A hello whose identifier already belongs to an enrolled node is rejected with `enrollment_identifier_enrolled` (`409 Conflict`) and logged with the peer address; because `ApiErr.internal_err` never crosses the wire the worker treats any 409 on the hello stream as a permanent rejection and exits instead of retrying. The requesting address shown to the operator is the TCP peer address; forwarded headers are ignored. There is no reset or re-enrollment path for a member; a member that loses its TLS material stays stranded, and an evicted member is refused with `enrollment_identifier_evicted` (`409 Conflict`) forever, so in both cases the machine is reinstalled as a fresh secondary and enrolls under the new key's identifier. Nodes enrolled before identifiers were key-derived keep their UUID identifiers and certificates; they keep working but can never re-enrol. The CSR CN, worker certificate CN, and `Node.reported.identifier` are that stable identifier. Deployment placement, authorization, lookup, and duplicate detection use `node_id`; the operator-selected worker name is mutable display metadata only. Acceptance signs the CSR with the primary's internally stored cluster CA key and returns only the CA certificate and worker certificate; the private key never leaves the worker. By default the worker writes them to `/var/lib/opendeploy/tls/ca.crt`, `/var/lib/opendeploy/tls/node.crt`, and `/var/lib/opendeploy/tls/node.key`, then reconnects to `OpsagentClusterV1` over mTLS. The cert files are written `0644`; the private key is written `0600`.

### Spaces

A space is written through [the one write](#the-one-write) (`Space`). The name of a space is unique. A delete is refused while an entity is in the space or names it (`409 space_in_use`, with the count of each type).

### Space moves
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/write` | `WriteRequest` of a move group | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/move` | `SecretMoveRequest` | `BlockFrame` | ANY_OF full |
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

The move of a deployment, a plain value or an asset is a write of its
operation group ([Operation groups](#operation-groups)). The write states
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
- The move of an asset runs inside the asset operation lock, which the
  handler holds around `Submit` (`assets.Store.Exclusive`).
- A stored deployment can hold the bytes of the removed `AssetEnv.key`. The
  move drops them from the clone and from each rewritten referrer
  (`Deployment.DropRemovedFields`), so a body a client states can equal it.
- `SecretMoveRequest{secret_id, space_id, vault_directory_id,
  referencing_deployments}` is the move of a secret. A request whose
  `space_id` is absent or names the secret's own space is a directory move:
  it needs `update`, changes `fs.directory_id` of the same secret, and
  ignores the list. `referencing_deployments`
  (`DeploymentExpectedBlockSeq{deployment_id, expected_block_seq}`) must
  name every referrer the move rewrites. The server derives the referrers
  inside the operation and refuses the move when the list differs or when a
  referrer has a write newer than the block listed. An `expected_block_seq`
  of 0 skips the comparison for that item and not the membership check.
- The move of a secret is not an operation of `Submit`: the clone is sealed
  again by the secret manager, which holds the keys. It is a write
  operation of the queue (`Engine.MoveValue`, called by `secrets.Manager`)
  that runs the same code as the pathway of a value move
  (`Engine.moveValue`), with the same permission checks in the operation.
- A move of a plain value or an asset to another directory of its own space
  is an update through the group of entity writes.
- A directory keeps refusing a move to another space
  (`value_space_move_unsupported`, `asset_space_move_unsupported`).

#### Response

The receipt of a move group holds the leaves of every entity the move
touched, cut to the scope of the caller as every receipt is: the clone, at
version 1, and each rewritten referrer. The new id is the `entity_id` of
the leaves of the moved type. A caller that may not view the destination
receives no leaf of the clone. The move of a secret answers with the clone
alone.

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
without taking it. A move answers
with the first refusal: its HTTP status and its message, with up to five of
the entities it names added to the message. The wire error carries no code,
so a client that needs codes, or every refusal at once, reads the preview.

| Code | Status | Refused when | Entities named |
|---|---|---|---|
| `move_delete_denied`, `move_create_denied`, `move_host_access_denied`, `move_referrer_update_denied` | 403 | See [Permissions](#permissions) | The referrers, for the last |
| `move_malformed` | 400 | The mutations of a move group are not a clone, updates of referrers and the delete of the source | |
| `move_mutations_differ` | 400 | A stated mutation differs from the one the move derives: another entity, kind or source, or another body | |
| `version_conflict` | 409 | A stated version is not the one after the current version of its entity | |
| `invalid_referencing_deployments`, `invalid_referencing_network_policies` | 400 | The updates of a move group name a referrer twice; the list of a secret move holds an id twice, an id of 0 or a negative block number | The ids |
| `referencing_deployments_changed`, `referencing_network_policies_changed` | 409 | The updates of a move group, or the list of a secret move, miss a referrer or name an entity that is not one; the list of a secret move lists a block a newer write has passed | The ids |
| `move_same_space` | 400 | The destination is the object's space (a deployment; a value in its own space is a directory move) | |
| `move_space_not_found` | 404 | The destination space does not exist | |
| `move_references_outside_space` | 400 | A referencing deployment is not in the destination space, unless the destination is the global space | The deployments |
| `move_pins_old_version` | 409 | A deployment pins a version of the value that is not the current one | The deployments |
| `move_referenced_by_settings` | 409 | A cluster setting names the secret or the plain value. The message lists the settings | |
| `deployment_move_not_stopped` | 409 | The deployment is not stopped, or one of its instances has not reported `STOPPED` | |
| `deployment_move_system`, `deployment_move_system_space` | 400 | The deployment is a system deployment or in space 0; the destination is space 0 or above `network.MaxSpaceID` | |
| `secret_reserved_name`, `secrets_locked` | 400, 503 | The secret has a reserved name; the secrets store is locked, so the value cannot be sealed again | |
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
| POST | `/v1/secrets/create` | `SecretCreateRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/set` | `SecretSetRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/generate` | `SecretGenerateRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/rename` | `SecretRenameRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/move` | `SecretMoveRequest` | `BlockFrame` | ANY_OF full |
| POST | `/v1/secrets/reveal` | `SecretRevealRequest` | `SecretRevealResponse` | ANY_OF full |
| POST | `/v1/secrets/unlock` | `SecretUnlockRequest` | `SecretsStatusResponse` | ANY_OF full |

Plain values and encrypted secrets are immutable versioned rows. Setting an existing secret appends value version `vN`. A write of a plain value that changes its value appends `vN`; settings and deployment env refs pin exact values with typed pairs of the stable entity id and value version: `SecretRef{secret_id, version}` (an env var's `secret.secret`, a secret-valued setting, an ingress `cert_source.secret`) and `PlainValueRef{plain_value_id, version}` (an env var's `plain_value.plain_value`, a string or bool setting's `value.plain_value_ref`). A rename writes an update with the new key and the same value, so the value version stays. Delete writes a delete mutation and removes the identity row, its version rows and its key, so the name is free again; the log keeps the history. It is rejected while any setting or deployment config still references the entity (`reference_in_use`, the law of references of [the one write](#the-one-write)). A plain value is created, set, renamed, moved inside its space and deleted through the one write, and a secret is deleted through it.

`SecretSetRequest` can atomically roll deployment env refs to the new immutable row. With `update_referencing_deployments`, `referencing_deployments` lists every referencing deployment as `DeploymentExpectedBlockSeq{deployment_id, expected_block_seq}`. The backend derives the references from current stored specs, rejects stale, duplicate, missing, or extra entries, then writes the new value and every deployment version in one operation, and so in one block. A deployment already pinned to the resulting version is left unchanged. A plain value has no such request: one write states the plain value and each deployment that moves to the new value version, and the client chooses the deployments.

`POST /v1/secrets/reveal` is the only user-facing API that returns decrypted secret plaintext. It takes `SecretRevealRequest{secret_id, version}`, the same pair a reference pins, for exact-version reveal; list/state APIs return metadata only.

`SecretCreateRequest` and `SecretGenerateRequest` carry `system_space`. When it is set the secret is created in the root of space 0 and `space_id` and the directory are not read. It needs `secret:create` at the cluster level, and a name under `internal.` is refused with `secret_reserved_name`. Every other secret endpoint refuses an internal secret with the same code, after the access check in space 0 (see [secrets.md](secrets.md#space-0)).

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
| POST | `/v1/assets/upload` | raw file body, `asset_id` or `key` plus `space_id`/`directory_id`/`unique_key` query params | `BlockFrame` | ANY_OF full |

Assets are versioned file blobs stored as an identity row plus one row per content version (`assets`, `asset_versions`), surfaced on the stream as `Asset` payloads with `fs`, `space_id`, `sha256` (32 bytes), `size_bytes`, and `storage_key`. The stream's value history provides the space and content facet revisions. `/v1/assets/upload` is the single write path for content: `?asset_id=` appends the next content version of that asset, `?key=` creates a new asset. Rename writes an update without changing the content, the value version or existing pins and rejects an existing destination key. The stream carries only `Asset` metadata; content bytes are streamed exclusively by `GET /v1/assets/content?asset_id=N&version=V`, the same pair a spec pins. Every asset payload also carries the content's `storage_key`, the name of its local file and S3 object. Content of every size uses local primary storage while Backup is disabled and S3 while Backup is enabled; changing Backup starts an asynchronous placement transition. Storage placement is transparent to these asset endpoints. Workers stream required asset blobs on demand over the mTLS cluster asset endpoint during preparation. See [Assets](assets.md) for storage modes, transition status, retention, restore, and compatibility.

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
| POST | `/v1/cluster/acme/challenge` | `ClusterAcmeChallengeRequest` | — | NO_AUTH |
| POST | `/v1/cluster/acme/ready` | `ClusterAcmeReadyRequest` | — | NO_AUTH |
| POST | `/v1/cluster/acme/certificate` | `ClusterAcmeCertificateRequest` | — | NO_AUTH |
| POST | `/v1/cluster/acme/failure` | `ClusterAcmeFailureRequest` | — | NO_AUTH |
| POST | `/v1/cluster/connect` | stream `MsgToPrimary` | stream `MsgToSecondary` | NO_AUTH |

The four ACME calls are a node's reports on an `AcmeIssuanceAttempt` (see [ACME certificates](networking.md#acme-certificates)). The primary takes the node from the certificate of the connection. The initiator of the attempt posts the challenge, the certificate and a failure; an answering node posts ready.

| Code | Status | Meaning |
|---|---|---|
| `acme_attempt_not_found` | 404 | No attempt has the id |
| `cluster_request_not_authorized` | 403 | The node is not the initiator, or not an answering node, of the attempt |
| `acme_attempt_closed` | 409 | The attempt is `Issued` or `Failed` |
| `acme_attempt_wrong_state` | 409 | The attempt is open and its state does not take the report |
| `acme_challenge_invalid` | 400 | The challenge has no token or no key authorisation |
| `acme_certificate_invalid` | 400 | The chain is not for the hostname of the attempt, or does not match the key |
| `secrets_locked` | 503 | The secrets store is locked, so the certificate cannot be sealed |

A challenge report that repeats the posted answer and a ready report that repeats an earlier one are accepted and write nothing.

The three chunk calls are unary. A node lists its sealed log and metrics files, asks which to send to the archive bucket, and reports what it sent; the primary identifies the node from its certificate and touches only that node's records ([chunk-archive.md](chunk-archive.md)). They did not change `apigen.ClusterProtocolVersion`: a primary that predates them answers 404 and the node tries again an hour later.

Cluster secrets and plain values requests carry `SecretRef` and `PlainValueRef` lists. The primary authorizes a secret pair against the dependents of the requesting node's projection (`secrets.NodeRefs`: the secrets of the deployments assigned to the node and the certificate of the last issued attempt of each hostname it publishes) and a plain value pair against the deployment refs allowed for the worker. It decrypts/fetches only those values, and the worker keeps the plaintext values in memory and in its encrypted `local_runtime_inputs` cache.

`/v1/cluster/connect` is the long-lived bidirectional worker session. HTTP/2
request and response bodies contain unsigned-varint-length-prefixed protobuf
frames. The primary sends the node's pruned projection tree as a snapshot at
session start and an update for each block that changes a path the node
takes. Workers send `NetMapStatus` on the request stream: the block of the
frame they stored (`persisted_block_seq`), and the block whose network they
programmed (`applied_block_seq`) or the error that stopped them.

#### Status reports

A worker reports the statuses of its instances as
`MsgToPrimary.status_batch`, a `StatusBatch{statuses: []StatusVersion}`. A
`StatusVersion{version, status}` is one status with the version the node
states for it. The version is beside the `InstanceStatus`, not inside it. A
batch holds statuses of any number of instances, those of one instance in
order of version.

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
carries none.

A session has one sender (`statusSender` in `app/secondary/cluster_session.go`).
It sends nothing before the first snapshot of the session. For each instance
it holds the highest version it handed to the stream, which starts at the
version the snapshot states, and at 0 for an instance that arrives in a
later frame.

| The node's last status of an instance at a snapshot | What the node does |
|---|---|
| A version above the one the primary holds | It sends every status above the primary's version |
| The version the primary holds | Nothing |
| A version below the one the primary holds | It gives its last status the version after the primary's (`Service.AdoptStatusVersion`) and sends it |
| No status | It counts on from the primary's version: its first status takes the version after it |

- The statuses a snapshot leaves to send are one batch, for all instances.
  A status written later is sent as a batch when the store publishes it,
  with every status of that instance not yet sent.
- A node is behind when its database was replaced, or when the primary wrote
  a status of the instance: an eviction and a restore write one
  (`nodes.Evict`, `nodes.InvalidateNodeRuntimeState`).

The primary writes a batch as one write operation of the node
(`instances.WriteReportedStatuses`), so the batch is one block and the
scheduler runs once, after the last status. A standby that ran and then
stopped inside one batch is not promoted.

- A status of an instance that is not a live instance of the node is left
  out, and the rest of the batch is written (`Session.handleStatusBatch`).
- A version the primary holds is skipped. A node sends a version again when
  a session ended before the primary wrote it.
- The first version of an instance that is not skipped must be the one after
  the version the primary holds, and each later one the next. A batch that
  states another version is refused whole (`StatusGapError`) and logged.
- The primary sends nothing back. A node learns the version the primary
  holds from the snapshot of its next session.

A batch holds at most 1,000 statuses. A node with more to report drops the
oldest of an instance and numbers the rest again. Neither side implements
the limit: the primary does not count, and a node sends what it has.

Eviction reaches a connected worker as a final `MsgToSecondary` with `evicted`
set, after which the primary ends the stream; a worker that reconnects later, or
that was offline when it was evicted, is rejected on `/v1/cluster/connect` with
`node_evicted` (`410 Gone`) before the first frame. Only that status carries the
meaning (`ApiErr.internal_err` never crosses the wire), so the worker treats an
`evicted` frame or a 410 on connect, and nothing else, as eviction: it writes an
`evicted` marker in its data directory, finalizes every cached instance so the operator tears the workloads down, force-removes any container
still running after a grace period, then deletes its cached database, machine
key, cluster TLS material, issued TLS material, WireGuard key, ACME account
key, rendered net state and ingress certificate bundle, and exits. Volumes and logs stay on disk. With the marker present the
secondary refuses to start until it is reinstalled. Any other failure, including
a plain 403, keeps the normal reconnect loop and never wipes anything.

Cluster sessions use a single protocol version, `apigen.ClusterProtocolVersion`
(bumped on any wire-incompatible change). Workers require the primary's
version marker before applying state, and the primary cancels sessions whose
worker hello reports a different version. A mismatch retries after the normal
reconnect delay. A worker on another protocol version keeps running what it
has and receives nothing. The group upgrade therefore moves secondaries first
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
`AcmeHttpChallenge` in `NetState`. Version 19 changed `DeploymentRecord`, which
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

### Enrollment bootstrap (enrollment listener)
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/enrollment/request` | stream `EnrollmentSecondaryMsg` | stream `EnrollmentPrimaryMsg` | NO_AUTH |

## Adding new endpoints

A write of an entity is not a new endpoint. It is a kind of an entity type of [the one write](#the-one-write): a `state.Type` in `storage/primarydb/state` and its value and instance laws in `lib/laws/local.go`, with the entries of the entity in `lib/laws` when a law reads them. An endpoint is added for a read, for a protocol, and for a write the one write does not take.

1. Add the RPC to the `api-contract/*_service.proto` file for the listener it belongs on. Request/response message types go in the entity's `api-contract/model_<entity>_operations.proto`; if the endpoint returns a clean data model shape directly, define it in `api-contract/model/<entity>.proto` instead.
2. Run `bash api-contract/proto_generate.sh`.
3. Implement the handler method in the matching package under `backend/app/primary`: `webuihandler`, `clusterhandler`, or `enrollmenthandler`.
4. The JS client method is generated automatically in `frontend/src/capi/capi.js`.
