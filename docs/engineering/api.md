# API design

## Overview

The API is HTTP + binary protobuf v3. Each service has its own file — `api-contract/api_service.proto`, `cluster_service.proto`, and `enrollment_service.proto` — holding its RPC definitions and per-route access policies; model messages are split per entity into `api-contract/model/<entity>.proto` (data model shapes) and `api-contract/model_<entity>_operations.proto` (endpoint request/response shapes). The generator concatenates every file into one schema before running, so a message defined in any of them is visible to all. The contract is written from the DSL under `datamodel/` (`datamodel/core/*.dm` for the logged entities, `datamodel/materialised_node/node_projection.dm` for the per-node projection, `datamodel/materialised_node_local/netstate.dm` for the rendered `NetState`): every entity shape is the DSL's and field numbers equal the DSL tags. Go and JS code is generated from the proto schema using [cleanproto](https://github.com/jptrs93/cleanproto/blob/main/README.md), the branch `feat/go-presence-and-oneofs` pinned by commit in `api-contract/proto_generate.sh` (a sibling `../cleanproto` checkout is used when present), whose Go output carries presence and unions: an `optional` field is a `Maybe[T]` (`Present`, `Value`), a `oneof` is a `<Msg>ValueOneof` struct of pointers of which exactly one is set, every message has `Validate()` from its `buf.validate` rules, `Encode()` panics on a message that fails validation, and `EncodeChecked()` returns the error instead. Ids are `uint64` on the wire and in Go. In JS a 64-bit integer field is a `bigint` unless it carries `(cp.js_type) = "number"`, which decodes to a number and throws beyond the safe integer range; every id, seq, counter and epoch-millisecond field carries the option, and only the nanosecond fields `RawLogLine.time`, `LogRecord.time` and `MetricsSample.time` stay `bigint`. `lib/network` keeps `int32` addressing ids internally and callers narrow at that boundary.

The split follows the security boundary, not just size: each service is served on a different listener with a different notion of caller identity, so which file an RPC lives in decides what can reach it.

| File | Service | Listener | Caller identity |
|---|---|---|---|
| `api_service.proto` | `ApiServer` | public front-end | per-route policy: `full` or `root` session kind |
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
every cluster runs the new release. The data model rewrite of 2026-10-05 is
the one exception: it renumbered every message at once and, instead of a
rollout window, converts every persisted blob on the first start of the
release and makes every node of a cluster move together (see [Data model
conversion](#data-model-conversion)). `MsgToSecondary.cluster_protocol_version`
(tag 9) and `MsgToPrimary.cluster_hello` (tag 6) keep their tags, so a
secondary on the wrong release reads a protocol mismatch rather than a
decode failure, and `EnrollmentHello.cluster_protocol_version` is checked
against `apigen.ClusterProtocolVersion` (18) with `enrollment_protocol_mismatch`
(400) on a mismatch. The four node-local formats that outlive an agent
upgrade (`NetState`, `CertBundle`, `MetricsSample`, `RawLogLine`) keep every
tag.

## Mux and handler flow (Go)

- Routes use `http.NewServeMux()` with Go 1.22+ pattern syntax (e.g. `"POST /v1/auth/master"`).
- Each route decodes the request body, calls its generated service handler, and writes a binary response.
- Primary handlers are split by security surface, one per service file: `webuihandler.Handler` implements `ApiServer`, `clusterhandler.Handler` implements `OpsagentClusterV1`, and `enrollmenthandler.Handler` implements `EnrollmentV1`.
- Web UI auth is enforced by `webuihandler.Handler.VerifyAuth`; cluster peer identity comes from mTLS, while enrollment uses its dedicated request verifier.
- Static SPA assets are served from embedded `backend/web/dist`; unknown paths fall back to `index.html`.
- The frontend is built via `//go:generate` in `backend/main.go` before embedding.
- Write handlers go through `state.Service.Commit(ctx, preLockValidate, mutate)` (see [Commit](#commit)): every check-then-write sequence (deployments, secrets, plain values, assets, cluster settings) re-reads its dependencies and performs its row writes on the transaction-bound `pq.Queries` inside `mutate`, adding its mutations through `q.Apply` to the `CoreWriteUpdate` the store publishes. Domain logic lives in `app/primary/domain/<name>` packages (`deployments`, `instances`, `nodes`, `networkpolicies`, `assets`, `secrets`, `values`, `authz`, `users`, `agentsessions`, `systemconfig`); handlers call those functions or `pq.Queries` directly. Deployment endpoints validate in two layers: pure shape rules before the commit, and a per-operation validator inside `mutate` (`inLockValidateDeploymentCreate` / `Update` / `Delete` in `domain/deployments/validate_layers.go`). Authz and network I/O (nix source verification) run before the commit; the `expected_seq` check closes the gap. Lock order: the asset operation lock (where asset file operations are involved) precedes `Mu`; subsystem locks (secrets manager, config service) nest strictly inside `Mu`.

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
| POST | `/v1/cluster-settings/get` | — | `ClusterSettings` | ANY_OF default |
| POST | `/v1/cluster-settings/update` | `ClusterSettings` | `ClusterSettings` | ANY_OF default |

### Auth
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/auth/master` | `MasterPasswordRequest` | `LoginResponse` | NO_AUTH |
| POST | `/v1/auth/master/password/save` | `MasterPasswordSaveRequest` | — | ANY_OF default |
| POST | `/v1/auth/master/password/verify` | `MasterPasswordVerifyRequest` | — | ANY_OF default |
| GET | `/v1/auth/current/session` | — | `LoginResponse` | ANY_OF passkey:create, default |
| POST | `/v1/auth/passkey/register/start` | — | `WebAuthNOptionsResponse` | ANY_OF passkey:create, default |
| POST | `/v1/auth/passkey/register/finish` | `WebAuthNFinishRequest` | `LoginResponse` | ANY_OF passkey:create, default |
| POST | `/v1/auth/passkey/login/start` | — | `WebAuthNOptionsResponse` | NO_AUTH |
| POST | `/v1/auth/passkey/login/finish` | `WebAuthNFinishRequest` | `LoginResponse` | NO_AUTH |

### Agent sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/agent-sessions/instructions?user_id=` | query params | rendered markdown (HTML when `Accept` prefers it) | NO_AUTH |
| POST | `/v1/agent-sessions/request-start` | `AgentSessionRequestStartRequest` | `AgentSessionRequest` | NO_AUTH |
| POST | `/v1/agent-sessions/get-session` | `AgentSessionGetRequest` | `AgentSessionPickup` | NO_AUTH |
| POST | `/v1/agent-sessions/approve` | `AgentSessionApproveRequest` | `AgentSession` | ANY_OF default |
| POST | `/v1/agent-sessions/create` | — | `AgentSessionCreated` | ANY_OF default |
| POST | `/v1/agent-sessions/list` | — | `AgentSessionList` | ANY_OF default |
| POST | `/v1/agent-sessions/revoke` | `AgentSessionRevokeRequest` | — | ANY_OF default |

### User sessions
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/user-sessions/list` | — | `UserSessionList` | ANY_OF default |
| POST | `/v1/user-sessions/revoke` | `UserSessionRevokeRequest` | — | ANY_OF default |

### Access control
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/access/grant-templates/list` | — | `AuthzGrantTemplateList` | ANY_OF default |
| POST | `/v1/access/grant-templates/create` | `AuthzGrantTemplateCreateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/access/grant-templates/update` | `AuthzGrantTemplateUpdateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/access/grant-templates/delete` | `AuthzGrantTemplateDeleteRequest` | — | ANY_OF default |
| POST | `/v1/access/grants/list` | — | `AuthzGrantList` | ANY_OF default |
| POST | `/v1/access/grants/create` | `AuthzGrantCreateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/access/grants/update` | `AuthzGrantUpdateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/access/grants/delete` | `AuthzGrantDeleteRequest` | — | ANY_OF default |

See [auth.md](auth.md) for the access-control model these routes manage.

### Global state
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/global/events` | `EventStreamRequest` | `EventStreamMsg` | ANY_OF default |
| POST | `/v1/global/event-stream` | `EventStreamRequest` | stream `EventStreamMsg` | ANY_OF default |
| POST | `/v1/global/exported-config` | — | `ExportedConfigBlob` | ANY_OF default |

`/v1/global/event-stream` is the browser's state feed. The request
(`EventStreamRequest`) carries nothing a client has to remember: the old
`after_seq` tag is reserved, and there is no replay. The first message
carries the sidecars (secrets status; node access; backup status and ingress
diagnostics only for cluster viewers). The second is the opening message: `synced`,
`seq`, and `snapshot`, a `CoreSnapshot{seq, entities}` of everything the
viewer may see, which the client folds into an empty tree. After that every
commit with something visible arrives as one message with its `events` and
the seq the client is now at, and a heartbeat message every five seconds
carries `heartbeat` and the current `seq`. A reconnect, for any reason,
opens again with a fresh snapshot; history is served per entity by the
deployment and status history endpoints, not by the stream. The server
also sends a fresh snapshot on the open connection when the viewer's
visibility changes (below).

A snapshot entry is a `MaterialisedEntity{entity_type, entity_id, entity,
meta}`: one per live entity, one per retained version in version order for
deployments and for values (secrets, plain values, assets), and one per pinned
version of a deleted deployment with `meta.deleted` set. It is read from the
materialised tables under the write lock (`pq.Snapshot`), so it is exactly
the state at `seq`.

`/v1/global/events` is the one-shot form for agents and scripts: the same
request, one `EventStreamMsg` holding the snapshot and the sidecars together.

Events are `CoreWriteUpdate{seq, time, actor, mutations}`: one per commit,
with `time` (epoch ms) and `actor` (0 system, negative for the agent of user
`-actor`) shared by every row of the commit. A `CoreMutation` is exactly one
of `create`, `update`, `delete`, or `clone`, each with `entity_type`
(`CoreEntityType`) and `entity_id`; create, update and clone carry the entity
in a `CoreEntity`, whose field numbers equal the type enum. A clone is
described under [Clone](#clone). Every identity payload carries its own
`id` (`Deployment`, `Node`, `Secret`, `PlainValue`, `Asset`, `NetworkPolicy`,
`SpaceDomainPolicy`, `NodeAccessPolicy`, `AuthzGrantTemplate`, `AuthzGrant`, `Instance`,
`Space`, `User`, the directories, and the sessions); the mutation's `entity_id` is a copy
of it kept for routing, since a delete has no payload, and the server stamps
the payload id from the row id wherever it builds or replays a mutation
(`pq.StampEntityID`), so the two always agree. The two authz entities
carry their `id` and their name or subject facts beside the rule content:
`AuthzGrantTemplate.spec` (`AuthzGrantTemplateSpec`, arguments and template
rules), and `AuthzGrant` with `name`, `disabled`, `builtin`, `users`
(`AuthzUserSelector`, `exact_users` or `all_users_excluding`) and `grant`
(`AuthzGrantSource`, a direct `rule` or a `template{template_id, args}`).
The create requests take the same field; who wrote them is the envelope
`actor`, not a payload field. Observed statuses are entities too
(`SCHEDULED_INSTANCE_STATUS`, `NODE_STATUS`) with `updated_at` as the
producer clock; there is no separate observed message. The wire shape is the same for
every consumer class; the browser class clears `Secret.sealed`,
`User.authentication`, `AgentSession.token.hash`, `UserSession.token_hash`,
and `SystemConfig.master_password_hash` (`browserEntity` in the handler),
and `SECRET_KEYSLOT` mutations never reach it (`entityVisible` has no case
for the type). The browser class never receives a clone: it receives a
create (see [Clone](#clone)).

#### Clone

A `clone` mutation is a create that names the entity it is made from. It has
the fields of a create and `source_id`. The same write deletes the source. A
[space move](#space-moves) writes one, and nothing else does.

- Every fold treats a clone as a create: the reducer, `RebuildFromLog`, the
  projection fold, the scheduler trigger and the browser fold. The accessors
  give this by construction. `Kind()` returns `AUTHZ_VERB_CREATE` for a clone,
  and `Type()`, `EntityID()`, `Entity()`, `Meta()` and `SetMeta()` read a
  clone as they read a create. No verb is added.
- `CoreMutation.SourceID()` returns the source and `ok = false` for a mutation
  that is not a clone.
- The source is in the mutation alone. No entity payload and no materialised
  row holds it.
- A writer builds a clone from the create it would have written:
  `pq.CloneMutation(create, sourceID)`, where `create` comes from a
  per-entity converter (`pq.DeploymentMutation`, `pq.SecretMutation`,
  `pq.PlainValueMutation`, `pq.AssetMutation`). `pq.Mutation.SourceID()` reads
  it back.
- The reducer refuses a clone whose source is 0 or its own id. It does not
  check that the same write deletes the source.
- A mutation with no alternative set has no kind: `Kind()` returns
  `AUTHZ_VERB_UNSPECIFIED`. The reducer and the log insert refuse it.
- A browser receives a clone as a create and never receives `source_id`,
  because the source may be in a space the viewer cannot see.
  `browserMutation` rebuilds every mutation from its type, id, stripped entity
  and meta, so a field it does not name is not sent. This holds on the stream
  and in a receipt.

#### Entity meta

Payloads carry authored facts only. What the server derives from the write
history travels beside the payload as `EntityMeta` (`created_time`,
`updated_time`, `updated_seq`, `updated_actor`, `version`,
`value_version`, `deleted`) on every live create, clone and update mutation
and on every snapshot entry; a delete mutation carries none. The old payload
fields
(`created_time` and `author` on the values, nodes, policies, instances,
grants, and sessions, `version` on `Deployment`,
`value_version` on `Secret`, `PlainValue`, and `Asset`) are gone. Pins are
authored references and stay in the payload: `SecretRef{secret_id, version}`,
`PlainValueRef{plain_value_id, version}`, `AssetRef{asset_id, version}`, and the
instance's `deployment{deployment_id, version}`.

A deployment has one counter, `version`, which goes up on every write of
it. `EntityMeta.spec_version` (field 6), a second counter that went up only
when the spec changed, is removed and its field number and name are
reserved. `PreparerStatus.deployment_spec_version` and
`RunnerStatus.deployment_spec_version` (field 1 of each) are removed and
reserved the same way: a status belongs to an instance, and the instance
pins the version. A payload logged or cached before the removal still
carries these fields. Every decoder keeps them as unknown fields, and no
logged payload is rewritten.

Meta is never stored in the write log. The reducer stamps it from the
materialised rows after it has applied a commit (`pq.rowMeta`, `StampMeta`),
so a live mutation describes the row as it is after that commit: the first
four fields are always set; `version` is set on
deployments, `value_version` on the three value types, and zero elsewhere;
`deleted` is set only on the snapshot entries of a deleted deployment's
pinned versions. The log replayed as events (`pq.WriteEventsInRange`) carries no meta,
since the log never had it. In a snapshot, the newest entry
of a value carries the identity row's latest write envelope (so after a
rename the newest version shows the rename's seq, time, and actor), while
older versions carry the envelope of the write that produced them; a
deployment version always carries its own write envelope. The fold oracle
in the `state` tests holds the snapshot of the live tables equal, meta
included, to the snapshot of tables rebuilt from the log.

#### Write responses

Every write endpoint that returns an entity returns a `CoreWriteUpdate`:
deployment create, update, and move; node rename, drain, and
evict; network policy create and update; space domain policy create and
update; node access policy create and update; secret create, set, generate,
rename, and move; plain value create, set, rename, and move; asset upload, rename,
and move; and the access control creates and update. The update carries the
mutation for the entity the call addressed under the `seq`, `time`, and
`actor` of the commit that last wrote it, filtered and stripped for the
caller the way the stream is (`Handler.written`), so a clone is a create in a
receipt too. A client reads the new id
from `entity_id`, the token for its next `expected_seq` from `seq`, and
`value_version` or `version` from the mutation's `meta`, which the
handler stamps from the row (`StampMeta`). A write that changes nothing returns the entity's current state under the seq
of the commit that last wrote it and consumes no sequence. The response is a
receipt, not a stream message: a client never folds it into its tree, because
the commit may carry further mutations (a scheduler trigger's instances, the
deployments a secret set rolled) that only the stream delivers in order. The
frontend reads responses with `written(update, type)` in `state/tree.js`.

The frontend reads the kind of a mutation in one place, `mutationKind` in
`state/tree.js`, for the stream fold and for `written`. It reads a clone as a
create. A mutation of no known kind throws. On the stream the error ends the
connection, the stream state shows it, and the snapshot of the next
connection replaces the tree.

The per-entity list endpoints that returned the retired envelope messages
(`/v1/nodes/list`, `/v1/network-policies/list`, `/v1/secrets/list`,
`/v1/configs/list`, `/v1/assets/list`, `/v1/access/grants/list`) are gone;
the stream is the read surface. `NodeEvent`, `SecretEvent`, `ConfigEvent`,
`AssetEvent`, `NetworkPolicyEvent`, `InstanceEvent`, and
`AuthzGrantRecord` are no longer messages: the backend keeps them as row
views (`pq.NodeEvent` and siblings, with `pq.PlainValueEvent` in place of
`ConfigEvent`), envelope plus
payload, that never cross the wire. `DeploymentEvent` is gone too: a
deployment version crosses the wire as `DeploymentRecord{deployment, meta}`,
on the REST surface and in `InstanceState.config` on the cluster
protocol, and `pq` reads and builds that message directly.

#### Commit

Every primary writer, authored or observed, calls
`state.Service.Commit(ctx, preLockValidate, mutate)`. `preLockValidate` is an
advisory fast-fail check on the root `pq.Queries` before the lock; it returns
only an error and nothing depends on it for correctness. The store then takes
the write mutex, opens a transaction that reserves the SQLite writer before
reading, reads `global_seq`, and calls `mutate(q, u)` (a `state.Mutate`) with
the transaction queries and the commit's `*state.WriteUpdate` (an
`apigen.CoreWriteUpdate`), empty and stamped with the candidate
`global_seq + 1` as `u.Seq`. `mutate` re-reads and checks
everything the write depends on (entity and facet counters, never the global
sequence of the last change), reads the clock once and threads that `now`
through every insert so all rows of the commit share one `event_time`, and
builds its rows in memory under the candidate sequence:
one `pq.Mutation` per row through the per-entity converters
(`pq.DeploymentMutation`, `pq.NodeMutation`, `pq.SecretMutation`, ...), built
from the values the callback built, never by reading back.

`q.Apply(ctx, u, mutations...)` is the only way to add to the update. It
appends the mutations, takes the update's `time` and `actor` from the first
mutation of the commit, and materialises exactly those mutations at once
(see The write log). A mutating function, `mutate` or a trigger, returns with
everything it added already in the tables, and `Commit` materialises nothing
itself. A function chooses when it applies: once at its end, so its own reads
see the state before the write (`EvictNode` and the other writers that build
several mutations collect a `[]pq.Mutation` and apply it once), or as it goes,
when its later reads depend on the write (the scheduler's `publish`). A
mutation that is never applied is neither logged nor materialised, so the log
and the tables cannot disagree. `pq.NewUpdate` builds an update without
materialising it, for a receipt outside a commit.
`statetest.AssertUpdateMatchesRows` checks in tests that the rows agree with
`WriteEventsInRange(seq-1, seq)`. Caller-injected checks
are `func(*pq.Queries) error` parameters on the domain functions invoked
inside `mutate`. After `mutate` returns, `Commit` runs the registered
`UpdateTrigger`s (the scheduler registers one) on the same update, so a
trigger reads the rows the writer's mutations describe and extends the update
through `q.Apply`. If the final update has any mutation the
store appends the update to the write log (`write_events` and
`write_event_mutations`, see below), persists the sequence, commits, and
publishes that one update to every subscriber; an empty update commits
without consuming a sequence, writes no log row, and publishes nothing. Callbacks are not
retried. `pq` has no caches.

The store holds one piece of state in memory: the node projection tree
(`Service.Projection`, `lib/projection`), which `q.Apply` edits as it writes
the tables. The tables roll back and the tree does not, which sets the
mutation contract:

- A `mutate` that returns an error has not called `q.Apply`. All validation
  comes before the first `q.Apply`. The commit then rolls back, consumes no
  ids or sequence, and publishes nothing. SQL constraints are a backstop and
  not the check.
- The transaction is not cancelled by the caller's context. `Tx` and the
  first `q.Apply` of a commit check the context, and nothing after that does.
- An error after `mutate` returned, from a trigger, from the log insert or
  from the SQLite commit, stops the process (`Service.fatal`). The next start
  rebuilds the tree from the tables.
- `Commit` does not detect a `mutate` that returns an error after `q.Apply`
  succeeded. The tree would keep the edit until the next restart. Tests cover
  the contract: `Service.CheckProjection` compares the tree with one rebuilt
  from the tables, and `statetest.AssertUpdateMatchesRows` calls it.

A reader of the tree holds the write mutex: it is inside a `Subscribe`
callback or inside `Service.View`.

Subscriptions are `state.Subscribe(store, read, project)`: `read` runs under
the write mutex and returns whatever the subscriber starts from (the stream
handler reads its opening events there, so no commit can fall between the
read and the first live update); `project(update) (T, bool)` runs after each
commit under the same mutex and returns what to send. A subscriber whose
channel is full is closed and dropped, and the consumer resubscribes from a
fresh read. The instance feed delivers one
`[]InstanceState` batch per commit.

The scheduler reads current desired, target and observed rows through the same
transaction and appends immediate target changes there. Startup recovery is
synchronous; acknowledgements and drain deadlines trigger later transactions.
Drain waits derive from persisted event sequences and times, with a fresh
conservative timeout for drains found at startup. The projection tree is edited
inside the transaction; pruning, map assembly and network delivery remain outside it. Sidecars retain independent locks and streams.

#### Snapshot and observed state

Space 0 plain values and assets never reach a client:
`authz.SystemSpaceAllows` refuses every plain value and asset request in
space 0, so the list filters and the stream's `entityVisible` drop those rows
for every user, and a deployment can neither be created in space 0 nor
reference a space 0 value. A secret of space 0 is sent to a user with
`secret:view` at the cluster level, without its value. That is where
OpenDeploy keeps its own key material, under the name prefix `internal.`,
beside the cluster admin's own secrets (see [secrets.md](secrets.md#space-0)).

An `AcmeIssuanceAttempt` (type 27) is under no space. A user sees an attempt
when the user sees a deployment whose current version has an ACME route for
its hostname (`streamVisibility.attemptVisible`). The hostnames are read from
the deployments once for a connection and again after a deployment write. A
user who gains a route for a hostname sees its attempt at the attempt's next
write or at the next snapshot.

Pins are typed pairs of the stable entity id and `value_version`
(`SecretRef`, `PlainValueRef`, `AssetRef`); reveal and content download address
the same pair. Inside the backend the three share `apigen.ValueRef{ID,
Version}` (`Ref()` on each typed ref) as a cache key and parameter type; it
is never a wire message. A value
mutation's `meta.value_version` counts the content writes of that entity
and a deployment mutation's `meta.version` counts
its writes, so a consumer needs nothing but the
mutation to count versions. Create, set, rename,
move, and upload return their appended event envelope; lists return latest
live events. A removal is a delete mutation on the stream and an
`op = 3` row in the log. The snapshot's retention (every version of
a live value, every retained version of a deployment, including those of a
deleted deployment while instances still pin them) is a function of the
tables, which the log reproduces; the `state` tests hold the live snapshot
equal to the snapshot of a rebuild from the log.

Both observed collections use a nanosecond `updated_at` HLC and hold one
row per parent in `scheduled_instance_status` and `node_status`. An
observed write goes through `Commit` like any other. A report whose clock
is not older than the stored row is published and the reducer upserts the
row (`ON CONFLICT ... WHERE excluded.updated_at >= updated_at`, the HLC
merge); its row carries the commit sequence and the commit's `event_time`.
A report older than the stored row returns an empty update: it is neither
logged nor published, and nothing remembers it. Clients merge observed
values by their own clock, not by sequence, so the sequence on an observed
row only records which commit published it. Observation history is the
log: `ListInstanceStatusHistorySince` and
`ListNodeStatusHistorySince` read the entity's logged payloads, and the
per-deployment history (`ListInstanceStatusHistoryForDeployment`)
finds the deployment's instances through their logged creates. An empty
payload with a fresh clock clears the visible status; clients retain its
clock to reject delayed older packets. The snapshot includes the latest
tombstones for the same reason. A status row follows its instance: pruning
an instance deletes its status, and a late report for a pruned instance is
logged but leaves no row (`deleteOrphanInstanceStatus`).

#### Sidecars, grants, and visibility

Backup, ingress diagnostics, and secrets status publish through their owning
components, without the core lock or sequence. Each sidecar message replaces
that component's value. The stream sends the sidecars in its first message,
before the snapshot; a fresh snapshot on an open connection preserves the
client's sidecars unless a replacement is present.

Node access is the one sidecar derived from core state. `NodeAccessList`
holds, for every node the viewer may see, the visible spaces the node may
run under the [node access policies](../product/deployments.md#node-access-policies),
without the `_system` space, which every node runs. It exists because the
policies themselves are gated by `access:view` while anyone who places a
deployment needs their outcome. The stream computes it per connection and
attaches it to the message that changed it: to the event message of a commit
that writes a node, and to the fresh snapshot that follows a policy, space,
or grant change. A value equal to the last one sent is left out.

Agent sessions and user sessions are core collections, not sidecars. Every
create, approval, token claim, status change, and revocation is a commit that
stamps the row's `global_seq` and publishes the session's latest document as
an `AGENT_SESSION` or `USER_SESSION` mutation whose entity id is the row id
of the session's first event; the snapshot carries the newest row of every
session. Both collections are owner-filtered: a session reaches only the
browser of the user who holds it, and `visibleUpdate` drops the rest. The
token hash is stripped by `browserEntity`. Sessions are never deleted, so the
collections are latest-only entities and grow unbounded, deliberately.

#### The write log

`write_events (seq, time, actor)` and `write_event_mutations (seq, idx,
entity_type, entity_id, op, payload, source_id)` hold every committed
`CoreWriteUpdate`: one envelope row per consumed `global_seq` and one row per
mutation in publication order, `op` the `AuthzVerb` (1 create, 2 update,
3 delete), `payload` the encoded `CoreEntity` (NULL for a delete), and
`source_id` the source of a clone (NULL on every other row). A clone is
stored with `op = 1` and its source, so a row with `op = 1` and a source
decodes as a clone and every reader that selects on `op` reads it as a
create. Decoding a row is an error when `op` is not 1, 2 or 3, and when an
update or a delete row has a source (`decodeWriteEventMutation`). The
`source_id` column is added to an existing database by the format 4
conversion, so every format 4 database has it. `Commit` appends the rows in the same
transaction as the entity rows, from the update it is about to publish, so
the log row and the stream message are the same bytes. The entity tables
are materialised views of this log: what each one retains is whatever its
readers need (the newest row, every version of a live value, the versions a
live instance pins) and it can be regenerated from the log. `asset_store` is
not: it is node-local placement state reconciled from the asset root and S3,
and asset content itself lives outside the database. The `entity_ids`
counters are maintained by the reducer too. `global_seq` is the
counter the log is keyed by. The log is never updated, deleted from, or
compacted, with one exception: the v0.0.616 data model conversion rewrote
every payload once. Payloads evolve under one rule: a `CoreEntity` field is
never renumbered or retyped, a removed field reserves its tag, and an added
field takes its default from the reducer when an older payload lacks it (the
reducer may read a reserved old tag during a transition). A payload schema
version on `write_events` is the fallback if that rule ever proves too weak.
Seq 0 holds the two spaces the schema seeds, written by
`pq.Open` on a fresh database. The log is the only durable truth. `pq.Open`
checks the format version before it applies the schema (see [Format
version](#format-version)), so a refused database goes back to the release
it came from unchanged.
`pq.WriteEventsInRange(after, upTo)` reads the log back as events for the
rebuild, and the per-entity history readers below read their entity's
logged payloads; `LatestMutation` reads one entity's newest row through the
`(entity_type, entity_id, seq)` index. The snapshot and every other read
come from the entity tables.

Every entity type is a **reduced type**: its tables are maintained by
`pq.Reduce` (`pq/materialise.go` dispatching to a `reduce<Type>` per table
beside its reader), the one place that maps a payload to columns. Their
writers return mutations only (`pq.SecretMutation(meta, id, secret)`,
`pq.SpaceMutation(meta, space)`, `pq.UserMutation(meta, user)`,
`pq.NetworkPolicyMutation(meta, id, policy)`,
`pq.SpaceDomainPolicyMutation(meta, id, policy)`,
`pq.NodeAccessPolicyMutation(meta, id, policy)`,
`pq.AuthzGrantTemplateMutation(meta, template)`, `pq.AuthzGrantMutation(meta,
id, grant)`,
`pq.DeleteMutation(meta, type, id)`, ...), allocate ids through
`pq.NextEntityID` (`entity_ids (entity_type, next)`, which the reducer also
moves forward so an id is never reused; builtin template ids 1 and 2 are
fixed and seeded first), and `q.Apply` materialises them before `Commit`
appends the log row. Shape for the values: an identity row per live entity
(`secrets`, `configs`, `assets` with `space_id`, `directory_id`, `key`,
the newest `value_version`, the envelope `seq`, `event_time`,
`author` of the last write, and `created_time`, the time of the create,
which the reducer keeps across every later write), a version row per value
write (`secret_versions`, `config_versions`, `asset_versions`, primary key
`(entity id, value_version)`, each with its own envelope; an existing pair
is never rewritten), one row per directory (`value_directories`,
`asset_directories`), and two namespace tables (`value_keys`, `asset_keys`:
primary key `(space_id, parent_id, key)`, unique `(kind, id)`) that
make sibling uniqueness across secrets, plain values, and directories a
constraint. A delete removes the identity, its versions, and its key;
pinned references to a deleted value no longer resolve, which the delete
guards (reference-in-use checks) already prevent. `RebuildFromLog` truncates
every materialised table and replays the whole log in pages, and the state
tests assert it reproduces the live tables; `opendeploy
primary rebuild-tables` runs it as an operator repair while the primary is
stopped. The snapshot emits a value as one entry per version row in
version order carrying the identity's current name, directory, and space
with that version's value; the newest entry's meta carries the identity
row's envelope and `created_time`, older entries the envelope of their
version row. Shape for the latest-only
reduced types: one row per live entity keyed by its id (`spaces`, `users`,
`network_policies`, `space_domain_policies`, `node_access_policies`, `authz_grant_templates`, `authz_grants`) holding the payload's facts as columns (a document
blob where the payload nests one: the `UserAuthentication`, the
`NetworkPolicy`, the `SpaceDomainPolicy`, the `NodeAccessPolicy`, the `AuthzGrantTemplateSpec`, the whole `AuthzGrant`) plus `created_time` and the envelope `seq`,
`event_time`, `author` of the last write; the payloads carry no author, so
the row's `author` is the envelope actor of the write that produced it. The
snapshot emits each as one entry. `GetSpace`, `GetUserRow`, `GetNetworkPolicy`,
`GetAuthzGrantTemplate`, and `GetAuthzGrant` return
`sql.ErrNoRows` for a deleted entity; a writer that needs the history
(the seeded default domain policy, which must not be seeded again after an
operator deleted it) asks the log (`SpaceDomainPolicyNameEverLogged`). `pq.NetworkPolicyEvent` is the
backend's row view of a live policy, the envelope of its last write (`seq`,
`author`, `event_time`, `created_time`) plus the payload; `AuthzGrantEvent`
is gone.

The chunk records (`LogChunk`, `DeploymentMetricsChunk`, `NodeMetricsChunk`,
entity types 24 to 26) are latest-only reduced types in `log_chunks`,
`deployment_metrics_chunks`, and `node_metrics_chunks`. The chunk registry
writes them on behalf of nodes, so their envelope actor is 0. They are the
one entity class no browser receives: `Snapshot` leaves them out,
`SnapshotAll` includes them for the rebuild checks, and `entityVisible` has
no case for them. Evicting a node releases its records in the evict commit.
The records and their writers are described in
[chunk-archive.md](chunk-archive.md).

#### Sessions, resets, keyslots, and the system config

Sessions, Nix store resets, keyslots, and the system config are reduced
rows too: `agent_sessions` and `user_sessions` keyed by an id from
`entity_ids` with `session_id` unique (the id inside the token; the payload
carries both as `id` and `session_id`), one row per
session whose `status` or `revoked_at` the writer rewrites in place under
`Commit`, where the state-machine guards live (a pending agent session is
approved once, an approved one claims its token once, a revoked one stays
revoked); `nix_store_resets` keyed by an id with `repo` unique, a repeat
request an update of the same row; `secret_keyslots` keyed by an id from
`entity_ids` with `(kind, node_id)` unique, the payload's `wrapping`
(`machine_key{node_id}` or `recovery_code{kdf_salt}`) stored as the `kind`,
`node_id`, and `kdf_salt` columns, with node eviction emitting a delete per
slot of the node (`NodeSecretKeyslotDeletes`);
`system_config`, a single row with id 1 (`SystemConfigEntityID`) whose
version on the wire is the `seq` of its last write. None of these rows is
garbage collected. Every mutation keeps the whole document, so the write
log alone replays each entity's history.

#### Nodes, deployments, and instances

`nodes` is one row per node keyed by its entity id (`NextEntityID`), with
the operator and reported facts as columns (`roles` and
`host_addresses` as JSON lists, `underlay_address`, `wg_public_key`,
`host_addresses_unknown`, `enrollment_requested_at`, `enrolled_time`,
`created_time`) and `identifier` unique. `CurrentNode` is the row joined
with `node_status`. Writers build the next row in memory
(`pq.NewNode` allocates the id and grants every space;
`nodes.appendNodeVersion` applies a change to a `CurrentNode`) and return
`pq.NodeMutation(verb, event)`; nothing is written until `Commit` reduces
it, so a writer that needs the new row after building it uses the value it
built rather than re-reading. `NextEnrollmentRequestedAt` reads the node's
logged payloads so a fresh request stays above every earlier one.
`pq.NodeEvent` is the backend's row view (envelope plus `Node`); a
node's version is the count of its logged writes, which only tests want.
`node_status` now persists `runtime_versions`.

`deployments` is the current row of a live deployment (`space_id`, `name`,
`version`, `created_time`, envelope) and
`deployment_versions` holds one row per retained version
(`(deployment_id, version)` primary key, the `Deployment`
blob, each row with its own envelope, never rewritten). The reducer derives
`version` itself when it folds a deployment write
(`reduceDeployment`: a new row is version 1 and every later write
adds one), so a payload never carries
it. The rows converted from a v0.0.615 log are the exception: their
version sits in the `write_event_mutations.version`
column (NULL on every row written since), and the rebuild reads that column
(`rowEnvelope.LoggedVersion`) ahead of its own count. A version is
retained while it is the current one or a retained instance pins
it; a deleted deployment has no current row and keeps only its pinned
versions. Every read goes through `deployment_versions` and returns a
`DeploymentRecord` whose meta is the row's envelope and counters
(`scanDeploymentRecord`): `GetDeploymentVersion` for a pin,
`GetLatestDeployment` and `ListActiveDeployments` joined with `deployments`
(both return nothing for a deleted deployment, which callers already
treated as absent). History comes from the log: `ListDeploymentHistory` is
the deployment's logged payloads in order with a delete rendered as the
last version's document with `meta.deleted` set, and
`ListDeletedDeployments` is one such tombstone per deleted deployment,
newest deletion first. Writers are builders: `pq.DeploymentCreateRecord`
(pure), `q.DeploymentUpdateRecord` (reads the current row,
`ErrDeploymentUnchanged` when no facet differs), `q.DeploymentDeleteRecord`
(the current row under the delete envelope, whose mutation is a delete);
`BuildDeploymentUpdateRecord` serves the reference rewrite. `Deployment` is
`{id, name, space_id, spec, scheduling}` and carries no counter; the row's
`version` is meta on the wire, and every change bumps it, a spec change the
same as a space, name, or scheduling change.

`scheduled_instances` is one row per retained instance (`deployment_id`,
`deployment_version`, the payload's `deployment{deployment_id, version}`,
`node_id`, `instance_ordinal`, `state`, `created_time`,
envelope) with the
`(deployment_id, instance_ordinal, id)` index. Retention runs inside
`q.Apply` after the mutations of that call are reduced, once per
deployment they touched (`retainDeployment`): a finalized instance
goes when its deployment has no current row, when a non-final instance
exists at its ordinal, or when a newer final exists at its ordinal; a pruned
instance takes its status row with it; then every version of the
deployment that is neither current nor pinned goes. Retention is a function
of table state alone, so the order of mutations within a commit does not
matter and the snapshot equals the retained fold of the full log.
Builders are `pq.NewInstanceEvent(seq, inst, state, at)` (a create;
the id comes from `NextInstanceID`) and
`pq.InstanceTransition(seq, current, state, at)`, published as
`pq.InstanceMutation(verb, event)`. `ListRetainedInstances`
is every retained row and replaces the old per-ordinal computation; a
transition of an instance retention already pruned has nothing to read
(`GetInstance` returns `sql.ErrNoRows`), which cannot happen on the
live path because the scheduler only transitions non-final rows it read in
the same commit. A commit that finalizes an instance while a newer one
holds its ordinal (a rollover, a deployment delete) prunes the finalized
row before any subscriber reads it. The node publisher
(`app/primary/nodepublisher`, the feed behind the cluster sessions) does not
read the tables for it: the projection fold in the store holds the pinned
deployment version while any live instance pins it and removes the instance's
leaf from the node's branch of the projection tree. The node derives a
`FINALIZED` row from the leaf it held, so the worker hears that the instance ended and drops
its ingress routes. A session receives one `NodeProjection` at its head, complete, and one
per commit that changed a path of the tree its node takes,
carrying only what changed; a status write advances the publisher's applied sequence and
the instance watermarks and sends nothing. `pq.InstanceEvent` is the backend's row view (envelope plus
`Instance`); the message of that name is gone.

The snapshot (`pq.Snapshot`, `pq/snapshot.go`) reads every type from its
tables in a fixed type order: a deployment as one entry per retained
version row in version order, each with that row's envelope and the
version facts, and with `meta.deleted` set on the pinned versions of a
deleted deployment, whose `updated_*` is then the log's delete row; a value
as one entry per version row; an instance, node, status, and every
latest-only type as one entry with the row's envelope. Six tables that had
no create time (`spaces`, `system_config`, `nix_store_resets`,
`secret_keyslots`, `node_status`, `scheduled_instance_status`) carry a
`created_time` column, which the rebuild below fills from each entity's
first logged write (the rebuild also moves the session `created_at` columns
from seconds to milliseconds). No table is an append-only event log any
more: the last five (`deployment_event_log`,
`scheduled_instance_event_log`, `node_event_log`, `node_status_log`, and
the old `scheduled_instance_status` history) were replaced on 2026-10-01.
The one-time move from the old per-entity event tables to these tables ran
on the first v0.0.615 start, and the rewrite of every log payload to the
data model contract ran on the first v0.0.616 start; both were removed once
every cluster had made it (2026-10-05 and 2026-10-06). See [Format
version](#format-version) for what the open checks now. The
`<db>.pre-materialise` and `<db>.pre-datamodel-conversion` copies those
moves left beside the file can be deleted.

#### Format version

The log payload format is recorded in the `format_version` table (one row,
id 1; `pq.DataModelFormatVersion` is 4). `pq.Open` checks it before
applying the schema (`pq/format_version.go`): a database with no tables is
fresh and is stamped after the schema; one with tables but no row, or a row
below 2, predates the data model contract and the open panics naming
v0.0.616 as the release to start first (a database from before v0.0.615
has to start on v0.0.615 before that); a row of 2 is converted to 3 and a
row of 3 to 4 by the open, so a format 2 database passes through both
conversions in one open, each with its own copy; a row above 4 was written
by a newer release and the open panics saying so. A release that reads
format 3 refuses a format 4 database the same way. The secondary keeps its own version, 2, under the `local_kv` key
`format_version` (`sq/format_version.go`); it refuses a missing or lower
value and a higher one. The conversion that wrote version 2, with the old
contract it decoded, shipped in v0.0.616 only.

Format 3 made a grant an entity that selects its users and removed the
global rule (entity type 14 and entity ref target 11 are retired). The
conversion is `pq/convert_format3.go`. It copies the database to
`<db>.pre-format-3` with `VACUUM INTO`, then in one transaction rewrites the
`write_event_mutations` rows of the grant template, grant and global rule
types in place. It reads the old payloads with a small protobuf wire walker,
because the generated code no longer has the old shapes. A grant keeps its
id and its user becomes `exact_users` of one. A global rule becomes a grant
for all users under a new id from the grant id space, and its row moves to
the grant type. A reference to a global rule in a rule or a template becomes
a reference to that grant. The seeded `default_user_visibility` rule
becomes the built-in grant, and its logged delete becomes an update that
sets `disabled`. Since v0.0.638 a built-in grant is always
enabled, and `authz.Open` enables one that the conversion left disabled. A name two live grants would share gains `_<id>`. The
conversion then drops `authz_global_rules`, rebuilds `authz_grants` from
the converted log through the reducer, moves the grant id counter past the
ids it handed out, and sets the row to 3. The log is rewritten in place
because the entity tables are views of it and one reader must fold all of
it.

Format 4 gives a deployment, a secret, a plain value and an asset one space
in every logged payload, and removes the space of an instance
(`Instance.space_id`, field 5, and the `scheduled_instances.space_id`
column). It also removes the spec version from the tables: the
`spec_version` column of `deployments`, `deployment_versions` and
`write_event_mutations`, and the `preparer_spec_version` and
`runner_spec_version` columns of `scheduled_instance_status`. A new
database is created from the schema files and never has these columns. The
conversion is `pq/convert_format4.go`. The plan and its
reasoning are in
[space-move-as-clone.md](../future-work/space-move-as-clone.md#conversion-to-format-4).

| Step | What the conversion does |
|---|---|
| Copy | It copies the database to `<db>.pre-format-4` with `VACUUM INTO`, through a `.partial` file renamed into place. A copy left by an earlier attempt is replaced. The copy is kept |
| Schema | The remaining steps run in one transaction. It applies the schema files and the migrations, so that every table the rebuild writes exists, adds the `source_id` column of `write_event_mutations` when the database has none, and drops its `spec_version` column when the database has one. The `version` column stays |
| Final space | The final space of an object is the space in its last logged create or update. A delete carries no payload, so a deleted object keeps the space it had at its delete |
| Rewrite | `space_id` in every logged payload of the object is set to the final space. `AddressEnv.space_id` in a logged deployment is set to the final space of the deployment it names |
| Strip | Field 5 is removed from every logged `Instance` payload. The removed spec version fields of a logged deployment meta or status are not touched: no logged payload is rewritten for them |
| Rebuild | `scheduled_instances`, `scheduled_instance_status`, `deployments` and `deployment_versions` are dropped and created from the schema files, without the `space_id` column and the spec version columns. `RebuildFromLog` then fills every materialised table |
| Check | The state after the rebuild is compared with the state before the conversion |
| Mark | The row is set to 4 |

The rewrite uses the wire walker of the format 3 conversion. A payload with
nothing to change is not written and keeps its bytes. A changed payload
must decode and hold the final space. The rewrite leaves three things as
they are:

- The directory in an old write.
- An address reference to a deployment the log never held.
- An address reference whose space is 0, or whose deployment has the final
  space 0. No deployment moves into or out of space 0.

The check has two parts. The rows of `deployments` (without its
`spec_version` column), `secrets`, `configs`,
`assets`, `scheduled_instances` (without its `space_id` column), `value_keys`
and `asset_keys` must equal the rows before the conversion, column for
column. Every entry of `SnapshotAll` must equal the entry before the
conversion, where a retained deployment version is expected in the final
space of its deployment with its address references rewritten. The other
tables are compared through the snapshot because a rebuild encodes a stored
document again: the `system_config` row gains the defaults of the settings
added since it was written, so its bytes differ and its meaning does not.
The rebuild never lowers a counter in `entity_ids`.

A failure in any step rolls the transaction back and the open panics with
`format 4 conversion: the database is left at format 3`. The log and the
tables are as they were, and the copy stays beside the file. No fallback
exists. The release that reads format 3 still opens the database.

| Failure | What the message names |
|---|---|
| A sibling key collision in the rebuild | The seq, the two objects by kind and id, the key, the directory and the space. An object whose history was rewritten is marked |
| Another rebuild error | The entity type, the id and the seq of the write the reducer refused |
| A check difference | The count, and the table and primary key (or the snapshot entry) of the first 10 |
| A payload that cannot be read or converted | The seq and the index of the log row |

The rewritten history can cause one of these failures.

- A key collision. An object is logged at its final space from its create,
  so an old write can take a root-level key that another object held in
  that space at the time. The other rules a write is checked against when
  it is accepted are not checked on a replay.

Grants are `AUTHZ_GRANT` entities whose payload (`AuthzGrant`) holds the id,
the name, the `disabled` and `builtin` facts, the user selector, and the
template with its bindings or the direct rule, with the writing operator as
the envelope `actor`; the snapshot holds the latest live grants, an edit or
a disable is an update mutation and a revocation is a delete mutation.
The store publishes `apigen.CoreWriteUpdate` directly, with no internal
routing wrapper.

The handler filters each update by the connection's current permissions
(`visibility.go`): it observes every mutation's identity (deployment to space,
instance to deployment, value to space, policy, grant
to whether it selects the viewer) whether or not it is visible, forwards the creates and updates the
viewer may see, and forwards a delete only when it sent that entity. A
clone is decided as a create, and a mutation with no kind is never
forwarded. In a
snapshot an entity's entries stand or fall together: its newest entry
decides, and the deleted
entries of a pinned deployment count as never sent. An entity keeps one
space for life, so a [space move](#space-moves) reaches a viewer as the
create of the clone, the delete of the old object, both, or neither, by what
the viewer may see, and it schedules no snapshot. A grant
mutation that selects the connected user now or selected it before the
write, any template, space, or node
access policy change, a network policy whose visibility
flips, or an update or a delete of a grant it never saw schedules a fresh snapshot on
the open connection after a 200 ms debounce; updates arriving during the
debounce are skipped because the snapshot supersedes them. Overflow closes the browser
subscription and forces reconnect; internal typed adapters resubscribe and
reconcile from a fresh read, including missed deletes and finalized
placements.

### Deployments
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/deployments/get` | `DeploymentGetRequest` | `DeploymentGetResponse` | ANY_OF default |
| POST | `/v1/deployments/create` | `DeploymentCreateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/deployments/update` | `DeploymentUpdateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/deployments/move` | `DeploymentMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/deployments/delete` | `DeploymentDeleteRequest` | — | ANY_OF default |
| POST | `/v1/deployments/recently-deleted` | `RecentlyDeletedDeploymentsRequest` | `RecentlyDeletedDeployments` | ANY_OF default |
| POST | `/v1/deployments/history` | `DeploymentHistoryRequest` | `DeploymentHistory` | ANY_OF default |
| POST | `/v1/deployments/versions` | `DeploymentVersionsRequest` | `DeploymentVersions` | ANY_OF default |
| POST | `/v1/deployments/log-query` | `LogQueryRequest` | `LogQueryResponse` | ANY_OF default |
| POST | `/v1/deployments/run-report` | `DeploymentRunReportRequest` | `DeploymentRunReport` | ANY_OF default |
| POST | `/v1/deployments/prepare-output` | `PrepareOutputRequest` | stream `PrepareOutputChunk` | ANY_OF default |
| POST | `/v1/repos/validate` | `RepoValidateRequest` | `RepoValidateResponse` | ANY_OF default |

`/v1/deployments/get`, `/v1/deployments/history`, and
`/v1/deployments/recently-deleted` return deployments as
`DeploymentRecord{deployment, meta}`: the `Deployment` payload beside the
`EntityMeta` the stream would attach to that version, which is also what
`pq` reads from `deployment_versions` and what the cluster wire pins in
`InstanceState.config`. A history entry is either a record or a
status, newest first; the delete of a deployment is the last version's
record with `meta.deleted` set and `updated_*` the delete's envelope.
`DeploymentHistory.instances` lists every instance the deployment had,
oldest first, each as its last logged write left it, so a caller can name
the node and ordinal of an instance the tables no longer hold. The
browser keeps stream mutations in the same record shape (`deploymentRecord`
in `state/tree.js`), so the deployment helpers read a response record and
a folded mutation alike.

`/v1/deployments/update` applies exactly one kind of change per request, the required `update` oneof of `DeploymentUpdateRequest`: `version_only` (deploy a version, implies running), `running_only` (start/stop at the current version; stop preserves the version), `spec` (full spec replacement, workload state included), or `restart` (replace the running placement with the definition unchanged; rejected for a stopped workload and for the opendeploy self-deployment). It is guarded by `expected_seq`, the seq of the deployment's last mutation as the caller saw it: the write is rejected when the stored row's seq is greater, and 0 skips the check. The same token guards `/v1/deployments/delete`, `/v1/nodes/evict`, enrollment accept, and `/v1/network-policies/update`. No kind changes the space: tag 6 of the oneof, the removed `assigned_space`, is reserved, a spec update that carries another `space_id` is refused with `400 deployment_space_fixed`, and a move to another space is `/v1/deployments/move` (see [Space moves](#space-moves)). An update that changes nothing (same spec, name, and scheduling) returns the current record and consumes no seq; a restart is a `scheduling.restart_generation` bump and nothing else. The oneof is required, so `Validate()` rejects a request that sets no alternative before the handler sees it.

`/v1/deployments/log-query` is a one-shot structured log search over a single deployment's stored logs (parquet archive plus WAL tail): it returns the newest matching parsed records (capped at 10k), a per-level histogram over the full range, the total match count, and per-field sampled value stats (top-10 values, coverage, and an other bucket over the newest 5k matched records — this feeds the sidebar with no extra request), all in one response. The primary proxies the request over the cluster session to the node hosting the deployment; the node builds the complete response and sends it back as a single message. `deployment_id = 0` with `target_node_id` addresses a node's system log, which is the log of the opendeploy system deployment on that node and is authorized as that deployment's `view_logs` in the system space. A deleted deployment is queried by its id and routed as described under [Reading a deleted deployment](#reading-a-deleted-deployment). The endpoint does not tail live output. The storage and query engine behind it are in `docs/engineering/log-storage.md`.

`/v1/deployments/run-report` summarizes one run of an instance: placement identity (deployment version, node, instance ordinal), started/stopped times, the container's exit code, and the last 20 log lines. Runs have no stored entity — the report is reconstructed from the instance's append-only status history: a run's rows are those with `number_of_restarts = run - 1`, its start is `last_restart_at`, and its stop is the `updated_at` HLC of the run's first STOPPED/CRASHED row, which also carries `exit_code`. `crash_reason` is the reason on the run's latest CRASHED row that has one, and is set only when the agent ended the container itself or could not start it (`docs/product/deployments.md`, RunnerStatus). The exit code is absent when the runner never observed the exit (rows written before the field existed, pre-spawn failures, the internal systemd runner, or an exit during an agent restart); the stop time is the status-write time, so it lags the true exit in the agent-restart case. Log lines are fetched only for finished runs, via an internal log query bounded to the run's time window, filtered by run and instance ordinal, and routed to the instance's node (which can differ from the deployment config's node during a cross-node move). Log fetch failures and gaps are reported in `warnings` rather than failing the request. Authorized with the same view-logs verb as `/v1/deployments/log-query`.

`/v1/deployments/prepare-output` streams raw prepare/build output chunks for one version of a deployment. The request names the deployment and a `version` (field 3), the deployment version of the instance that prepared. `version=0` asks for the latest: the version of an instance that is preparing, or else of the newest instance that has a preparer status, and on the primary the current version when no instance has one. The stream tails while that preparation is still active. `spec_version` (field 2) is removed and reserved. Output written by a release up to v0.0.635 is stored under the spec version and is not served.

`/v1/deployments/recently-deleted` lists deleted deployments, each as its final version's record with `meta.deleted` set, newest deletion first. Deletion is a delete mutation in the log, so these are read from the write log. The caller sees the deleted deployments of the spaces it may view deployments in. The request carries three fields:

- `limit` is the page size. A value of 0, below 0 or above 200 is the default of 25; the log is never pruned, so a page stays bounded.
- `offset` is the number of deployments to skip from the newest deletion. A value below 0 is 0.
- `space_id` is optional and keeps the deployments whose last record is in that space. Absent means every space the caller may view.

The response carries the page in `items` and, in `total`, the number of deleted deployments the caller may view under the space filter over all pages. A deleted deployment never leaves the list, so a later page only shifts when a new deletion arrives. Internal `opendeploy` deployments are omitted because they are recreated by the primary rather than through `/v1/deployments/create`.

#### Reading a deleted deployment

A delete removes the deployment's rows from the entity tables and keeps its mutations in the write log. Five read endpoints answer for a deleted deployment from the log: `/v1/deployments/history`, `/v1/deployments/versions`, `/v1/deployments/log-query`, `/v1/deployments/run-report` and `/v1/metrics/query`. Each resolves the deployment id to its last logged record (`readableDeployment` in `webuihandler/deployments.go`, `pq.GetDeletedDeployment`) when no live deployment has the id. The access check uses the space of that record with the verb the endpoint uses for a live deployment: `view` for history and versions, `view_logs` for the other three. A caller without `view` gets not found, as for a live deployment it may not see.

- History returns the full logged history, with the delete as its newest record, and the logged instances.
- Versions reads the source of the last record.
- A log query goes to one node: the node of the deployment's newest logged instance, or the placement node of the last record when no instance was logged.
- A metrics query fans out to every node a logged instance ran on, and to the placement node of the last record. A node that does not answer becomes a warning, as for a live deployment.
- A run report resolves its instance from the log when the table no longer holds it and the instance's deployment is deleted. Its `deployment_version` is the version the instance pinned, and its log lines come from the instance's node.

The nodes keep logs and metrics by deployment id and apply no liveness check, so a query returns what the node still holds: 30 days of logs and the retained metrics days. A node that has left the cluster or is not connected answers as it does for a live deployment. The archive bucket is not read.

Every other endpoint treats a deleted deployment as not found. That covers the write endpoints, `/v1/deployments/get` and `/v1/deployments/prepare-output`. `/v1/metrics/latest` reports running containers and volume directories and drops entries of a deployment that is not live.

OpenDeploy self-updates go through plain `/v1/deployments/update` calls, one per node. The Web UI's system-deployment upgrade overlay orchestrates the rollout client-side: it updates secondaries one at a time, waits for each node's runner to report the new version, upgrades the primary last, and halts on the first failure. There is no server-side bulk-upgrade endpoint.

### Metrics
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/metrics/query` | `MetricsQueryRequest` | `MetricsQueryResponse` | ANY_OF default |
| POST | `/v1/metrics/latest` | `MetricsLatestRequest` | `MetricsLatestResponse` | ANY_OF default |
| POST | `/v1/metrics/nodes/query` | `NodeMetricsQueryRequest` | `NodeMetricsQueryResponse` | ANY_OF default |
| POST | `/v1/metrics/nodes/latest` | `NodeMetricsLatestRequest` | `NodeMetricsLatestResponse` | ANY_OF default |

`/v1/metrics/query` returns one deployment's container resource metrics rolled up onto an aligned time grid. The request carries the deployment, a `[time_start, time_end)` range (default the last hour, capped at 92 days), an optional `step_ms` (the server picks a step from a 10 s to 24 h ladder targeting about 300 buckets when it is 0 or below the 10 s sampling interval), optional `instance_id` / `deployment_version` / `run` scope, and the metric names wanted (empty = all 55). The response is a `MetricsSeries` per (run, metric): counters (`cpu_*_usec`, `io_*`, `net_*`, `mem_oom*`, `psi_*_total_usec`) come back as per-second rates, differenced between consecutive raw samples of the same run and averaged into each bucket weighted by overlap, so a counter reset drops one pair rather than producing a negative rate; gauges and kernel averages are the bucket mean; `volume_bytes` and `volume_inodes` are held readings (`kind` 3), returned as one series per deployment and node with the run fields zero, carrying the last reading forward and ignoring the instance, version and run scope; a bucket with no data is `NaN` on the protobuf wire and `null` in the JSON rendering (`encoding/json` rejects NaN, so `MetricsSeries` carries a hand-written marshaller in `apigen/metrics_ext.go` that maps NaN to `null` and back). The primary pins the step, fans the request out to every node that holds an instance of the deployment (the configured node plus any node still carrying one during a move), and concatenates the series; a node that fails becomes a warning unless it was the only one. For a deleted deployment the nodes are those its logged instances ran on ([Reading a deleted deployment](#reading-a-deleted-deployment)). Authorized with the same view-logs verb as `/v1/deployments/log-query`. Storage and the raw sample schema are described in `docs/engineering/metrics.md`.

`/v1/metrics/latest` is the live overview: the last sample per running container on every connected node, each with the per-second rate of every counter against the previous sample of that run. The primary fans out to all connected workers with a 5 s budget, folds a failed node into `warnings`, and filters entries to deployments the caller may view logs for; a container whose deployment is unknown (deleted) is dropped. `volumes` lists the last measured size of every volume directory on those nodes (`deployment_id`, `node_id`, `time`, `bytes`, `inodes`, `walk_ms`), whether or not the deployment is running, under the same filter; the primary stamps `node_id` with the node it asked.

`/v1/metrics/nodes/query` returns one node's host metrics on the same aligned grid. The request carries `node_id`, the `[time_start, time_end)` range and optional `step_ms` with the defaults of `/v1/metrics/query`, and the metric names wanted (empty = all). The response is one `NodeMetricsSeries` per metric with the same `kind` values and the same JSON `null` for an empty bucket. The names are the columns of `NodeMetricsSample` (`cpu_*_usec`, `cpu_count`, `load1`/`load5`/`load15`, `mem_*`, `swap_*`, `psi_*`, `net_*`, `io_*`, `fs_data_*`) plus four gauges derived at read time: `mem_used`, `swap_used`, `fs_data_used_bytes` and `fs_data_inodes_used`. The caller must be able to see the node: view on the node, or a visible space the node may run. An unknown or hidden node answers `node_not_found`. The primary answers for itself from its own store and asks a secondary over the cluster session with a 20 s budget; a node that is not connected answers `secondary_not_connected` with 502.

`/v1/metrics/nodes/latest` is the live node overview: the last `NodeMetricsSample` of the primary and of every connected secondary the caller can see, each with the per-second rate of every counter against the sample before it. The sample carries the data filesystem as `fs_data_*` and any other filesystem under an OpenDeploy root in `extra_filesystems`, keyed by mount point. The primary fans out with the 5 s budget of `/v1/metrics/latest` and folds a failed node into `warnings`. It stamps every entry with the node it asked, so a node cannot report under another node's id. A node that is not connected has no entry.

### Archive
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/archive/status` | `ArchiveStatusRequest` | `ArchiveStatusResponse` | ANY_OF default |

`/v1/archive/status` counts the chunk records of every node by chunk type: records whose file the node still holds, records the archive bucket holds, and records still to send, each as a count and a byte total, with the time of the newest archive confirmation. `enabled` is true while both the backup bucket and the archive setting are on. The caller needs view on nodes in every space. The records are described in [chunk-archive.md](chunk-archive.md).

### Nodes
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/nodes/rename` | `NodeRenameRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/nodes/drain` | `NodeDrainRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/nodes/evict` | `NodeEvictRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/nodes/exposure` | `NodeExposureRequest` | `NodeExposure` | ANY_OF default |
| GET | `/v1/nodes/enrollments/info` | — | `NodeEnrollmentInfo` | ANY_OF default |
| POST | `/v1/nodes/enrollments/list` | — | `EnrollmentRequestList` | ANY_OF default |
| POST | `/v1/nodes/enrollments/accept` | `EnrollmentAcceptRequest` | `EnrollmentRequestStatus` | ANY_OF default |

Which node may run which space's deployments is decided by the node access policies, not by the node entity. A node's visibility for a space-limited viewer follows from them (`nodeVisibleIn` in `webuihandler/node_access.go`).

| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/node-access-policies/create` | `NodeAccessPolicyCreateRequest` | `CoreWriteUpdate` | ANY_OF full |
| POST | `/v1/node-access-policies/update` | `NodeAccessPolicyUpdateRequest` | `CoreWriteUpdate` | ANY_OF full |
| POST | `/v1/node-access-policies/delete` | `NodeAccessPolicyDeleteRequest` | — | ANY_OF full |

All three need the matching verb on the `access` kind. Update takes the policy's `meta.updated_seq` as `expected_seq` and replaces the whole policy; on a built-in it may only change `disabled`, and `system_everywhere` stays enabled. Each is refused with `409 node_access_policy_placements_in_use` when the result would leave a placed deployment on a node that may no longer run it. `POST /v1/nodes/allowed-spaces` was removed with the per-node list. See [Deployments](../product/deployments.md#node-access-policies) for the model.

`/v1/nodes/drain` (`node:update`) toggles a secondary between `NORMAL` and `DRAINING`. Draining is a placement cordon only: the node stays a member, its workloads keep running, and creating a deployment on it or moving a running workload onto it is rejected with `node_draining` (`409 Conflict`). Updates to a deployment already on the node that leave its workload stopped still go through.

`/v1/nodes/evict` (`node:delete`) removes a secondary from the cluster in one commit: the node moves straight from any member status to `EVICTED`, every non-final instance on it is finalized with a status tombstone, its per-node system deployments (`opendeploy`, `opendeploy-net`) are deleted, and its observed status is tombstoned. The request carries the node version the operator reviewed (`node_version_changed` on mismatch). User deployments pinned to the node are not moved or deleted; without `force` their presence rejects the eviction with `node_has_deployments` (`409 Conflict`), with `force` they stop and stay pinned until the operator retargets them. The primary cannot be drained or evicted (`node_is_primary`). The scheduler never places on an evicted node, the netmap omits it, and every cluster endpoint authorizes only member statuses, so an evicted node's still-valid client certificate buys it nothing. Eviction is irreversible: the identifier is refused at enrollment forever (`enrollment_identifier_evicted`, `409 Conflict`), and the only way back is a reinstall, which generates a new key and therefore a new identifier.

`/v1/nodes/exposure` (`node:delete`) reports what an evicted or member node has ever been given, computed from its instance history: the deployments that ran on it, the secret and plain value versions their env referenced, the deployments whose issued TLS material it held, the hostnames it published that have an issued ACME certificate (read from the issued attempts), and whether it was handed the GitHub token. It is the rotation checklist for a machine that is no longer trusted.

The `Node` payload splits lifecycle (`status`, `enrollment_requested_at`),
operator fields (`operator`), and reported facts (`reported`: `identifier`,
`underlay_address` as an `IpAddress`, `wg_public_key`, `host_addresses` as
`IpAddress[]`, `host_addresses_unknown`).
`NodeStatus` contains connection information, remote address, binary version,
and a monotonic nanosecond `updated_at`. Both enrollment and cluster hellos send the
same `NodeReported` bundle. `host_addresses_unknown` preserves the previous
inventory when enumeration fails; a successful empty list clears it. Identical
reports append nothing. Acceptance checks
`expected_seq`, writes one event, and clears the pending timestamp;
first cluster hello therefore adds no trailing node events. An unaccepted
session disconnect cancels its request, and a session expires after ten minutes.
For admitted nodes either outcome clears the request without changing membership.
The flat hello fields and the legacy `node_statuses` table were removed after the
v0.0.587 rollout; a hello without `reported` is rejected.

Workers use `EnrollmentV1` only when local cluster CA/cert/key material is missing. The enrollment listener is HTTPS using the primary server certificate. Because workers do not yet have a trust root, secondary installs pin the enrollment listener's `sha256:` SPKI fingerprint from authenticated `GET /v1/nodes/enrollments/info`; the worker verifies the presented TLS certificate matches that fingerprint before sending its CSR. In production, the public enrollment listener also applies the same generated-mux middleware approach as the web UI: per-client-IP request admission is limited to a burst of 5 and a refill rate of 0.2 requests/second. Before the first hello the worker generates its TLS private key, writes it to `/var/lib/opendeploy/tls/node.key`, and derives its `requesting_machine_id` from it: the lowercase hex SHA-256 of the key's SubjectPublicKeyInfo, 64 characters, which also fits the X.509 CN length bound. Every retry and restart of a pending enrollment therefore presents the same key and identifier, and the worker logs the identifier when enrollment starts so an operator can compare it against the pending request in the UI. The worker sends the identifier plus a PEM CSR whose CN is the identifier, then keeps the stream open until an operator accepts the request. The primary verifies the CSR signature, that the CN equals the reported identifier, and that the identifier equals the SHA-256 of the CSR's public key; a hello that fails any of these is rejected with `enrollment_invalid_csr`. Because the identifier is bound to the key, nobody without the private key can produce a valid hello for it, a different key is a different identifier and lands on its own request, and the primary keeps no server-side pin. A hello that reconnects with the same identifier replaces the earlier stream for that request. A hello whose identifier already belongs to an enrolled node is rejected with `enrollment_identifier_enrolled` (`409 Conflict`) and logged with the peer address; because `ApiErr.internal_err` never crosses the wire the worker treats any 409 on the hello stream as a permanent rejection and exits instead of retrying. The requesting address shown to the operator is the TCP peer address; forwarded headers are ignored. There is no reset or re-enrollment path for a member; a member that loses its TLS material stays stranded, and an evicted member is refused with `enrollment_identifier_evicted` (`409 Conflict`) forever, so in both cases the machine is reinstalled as a fresh secondary and enrolls under the new key's identifier. Nodes enrolled before identifiers were key-derived keep their UUID identifiers and certificates; they keep working but can never re-enrol. The CSR CN, worker certificate CN, and `Node.reported.identifier` are that stable identifier. Deployment placement, authorization, lookup, and duplicate detection use `node_id`; the operator-selected worker name is mutable display metadata only. Acceptance signs the CSR with the primary's internally stored cluster CA key and returns only the CA certificate and worker certificate; the private key never leaves the worker. By default the worker writes them to `/var/lib/opendeploy/tls/ca.crt`, `/var/lib/opendeploy/tls/node.crt`, and `/var/lib/opendeploy/tls/node.key`, then reconnects to `OpsagentClusterV1` over mTLS. The cert files are written `0644`; the private key is written `0600`.

### Spaces
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/spaces/create` | `SpaceSetRequest` | `Space` | ANY_OF default |
| POST | `/v1/spaces/update` | `SpaceSetRequest` | `Space` | ANY_OF default |
| POST | `/v1/spaces/delete` | `SpaceDeleteRequest` | — | ANY_OF default |

### Space moves
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/deployments/move` | `DeploymentMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/move` | `SecretMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/plain-values/move` | `PlainValueMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/assets/move` | `AssetMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/moves/preview` | `MovePreviewRequest` | `MovePreview` | ANY_OF default |

A deployment, a secret, a plain value and an asset keep one space for life.
A move to another space is one commit that holds three things, in this order:
a [clone](#clone) of the object in the destination under a new id, an update
of every deployment and network policy that names the old object, and the
delete of the old object. Each part is validated as the ordinary operation it
is, and the move is refused as a whole when one part is refused. The reasoning
is in [space-move-as-clone.md](../future-work/space-move-as-clone.md).

#### What a move writes

| Kind | The clone | Rewritten in the same commit |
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
  var pins alone. One rewriter serves both (`values/references.go`), and the
  move asks it for every reference kind.

#### Requests

- `DeploymentMoveRequest{deployment_id, expected_seq, space_id,
  referencing_deployments, referencing_network_policies}`. `expected_seq` is
  the deployment's `updated_seq` as the caller saw it and 0 skips the check.
- `SecretMoveRequest`, `PlainValueMoveRequest` and `AssetMoveRequest` keep
  their fields and gain `referencing_deployments = 4`. A request whose
  `space_id` is absent or names the object's own space is the directory move
  it was: it needs `update`, changes `fs.directory_id` of the same object,
  answers with the update of that object, and ignores the list. A request
  that names another space is a move as this section describes, into the
  directory named, or the root of the destination when none is named.
- `referencing_deployments` (`DeploymentExpectedSeq{deployment_id,
  expected_seq}`) and `referencing_network_policies`
  (`NetworkPolicyExpectedSeq{network_policy_id, expected_seq}`) must name
  every referrer the move rewrites. The server derives the referrers inside
  the commit and refuses the move when the lists differ or when a referrer
  has a write newer than the seq listed. An `expected_seq` of 0 skips the seq
  comparison for that item and not the membership check. An object with no
  referrer needs no list.
- A directory keeps refusing a move to another space
  (`value_space_move_unsupported`, `asset_space_move_unsupported`).

#### Response

The response is the `CoreWriteUpdate` of the commit with one mutation: the
`create` of the clone, filtered and stripped for the caller as every receipt
is. The new id is `mutations[0].create.entity_id`, and the clone's `meta`
carries `version` 1 (a deployment) or `value_version` 1. The updates of the
referrers and the delete of the old object are in the commit and reach the
client on the event stream. A caller who may not view the destination
receives a receipt with no mutation.

#### Permissions

| Check | On |
|---|---|
| `view` | The object. Without it the answer is the kind's not-found error |
| `delete` | The object, in its space (`403 move_delete_denied`) |
| `create` | The kind, in the destination space (`403 move_create_denied`) |
| Host permissions | A deployment: the host permissions its spec needs, in the destination space and with no deployment id, as a create asks for them (`403 move_host_access_denied`, the message names the permission). A grant scoped to the old deployment id does not reach the clone |
| `update` | Each rewritten deployment, with the host permissions of its saved spec, and each rewritten network policy as a policy update checks it, read with the moved peer in the destination space (`403 move_referrer_update_denied`, naming each referrer the caller may not update) |

The permissions are checked before the commit, because the access state has
its own lock. The commit then refuses a referrer that has a write newer than
the one the check read, so no content is rewritten that was not authorised.

#### Refusals

A refused move writes nothing and consumes no id. The move endpoints answer
with the first refusal: its HTTP status and its message, with up to five of
the entities it names added to the message. The wire error carries no code,
so a client that needs codes, or every refusal at once, reads the preview.

| Code | Status | Refused when | Entities named |
|---|---|---|---|
| `move_delete_denied`, `move_create_denied`, `move_host_access_denied`, `move_referrer_update_denied` | 403 | See [Permissions](#permissions) | The referrers, for the last |
| `invalid_referencing_deployments`, `invalid_referencing_network_policies` | 400 | A list holds an id twice, an id of 0 or a negative seq | The ids |
| `referencing_deployments_changed`, `referencing_network_policies_changed` | 409 | A list misses a referrer, names an entity that is not one, or lists a seq a newer write has passed | The ids |
| `move_same_space` | 400 | The destination is the object's space (a deployment; a value in its own space is a directory move) | |
| `move_space_not_found` | 404 | The destination space does not exist | |
| `move_references_outside_space` | 400 | A referencing deployment is not in the destination space, unless the destination is the global space | The deployments |
| `move_pins_old_version` | 409 | A deployment pins a version of the value that is not the current one | The deployments |
| `move_referenced_by_settings` | 409 | A cluster setting names the secret or the plain value. The message lists the settings | |
| `deployment_move_not_stopped` | 409 | The deployment is not stopped, or one of its instances has not reported `STOPPED` | |
| `deployment_move_system`, `deployment_move_system_space` | 400 | The deployment is a system deployment or in space 0; the destination is space 0 | |
| `secret_reserved_name`, `secrets_locked` | 400, 503 | The secret has a reserved name; the secrets store is locked, so the value cannot be sealed again | |
| `asset_content_missing` | 409 | The asset's current content is not stored yet | |
| The codes of a create | | The clone is refused as a create in the destination: a taken name or key (`duplicate_deployment`, `secret_name_exists`, `plain_value_name_exists`, `asset_key_exists`), a directory that is not in the destination space (`vault_directory_not_found`, `asset_directory_not_found`), a node that may not run the space (`node_space_not_allowed`), a reference of the clone outside the destination and the global space, a domain the space may not publish | |
| The codes of an update | | A rewritten deployment or network policy is refused as the update it is, for example `network_policy_redundant` when the move puts both peers of a policy in one space | The referrer |

A stale `expected_seq` of the deployment itself and an unknown or unviewable
object are errors of the request, not refusals: the preview answers them as
errors too.

#### Preview

`POST /v1/moves/preview` takes `MovePreviewRequest{entity_type, entity_id,
space_id, directory_id}` and answers what the move would do now. It runs the
move in the commit path and rolls the transaction back, so its referrers and
refusals are the ones the move derives. It writes nothing and consumes no id
and no sequence. `entity_type` is `CORE_ENTITY_DEPLOYMENT`,
`CORE_ENTITY_SECRET`, `CORE_ENTITY_PLAIN_VALUE` or `CORE_ENTITY_ASSET`
(`400 move_preview_type_invalid` otherwise). `directory_id` is the destination
directory of a value or an asset.

`MovePreview` holds:

- `referencing_deployments` and `referencing_network_policies`: the lists the
  move request takes, with the current seq of each referrer, ordered by id. A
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
| POST | `/v1/secrets/create` | `SecretCreateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/set` | `SecretSetRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/generate` | `SecretGenerateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/rename` | `SecretRenameRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/move` | `SecretMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/secrets/reveal` | `SecretRevealRequest` | `SecretRevealResponse` | ANY_OF default |
| POST | `/v1/secrets/delete` | `SecretDeleteRequest` | — | ANY_OF default |
| POST | `/v1/secrets/status` | — | `SecretsStatusResponse` | ANY_OF default |
| POST | `/v1/secrets/rotate-recovery-code` | — | `SecretRecoveryCodeResponse` | ANY_OF default |
| POST | `/v1/secrets/unlock` | `SecretUnlockRequest` | `SecretsStatusResponse` | ANY_OF default |

Plain values and encrypted secrets are immutable versioned rows. Setting an existing secret appends value version `vN`. Setting a plain value appends `vN` when the value differs from the current one; setting a plain value to its current value is a no-op that returns the current event and consumes no global seq; settings and deployment env refs pin exact values with typed pairs of the stable entity id and value version: `SecretRef{secret_id, version}` (an env var's `secret.secret`, a secret-valued setting, an ingress `cert_source.secret`) and `PlainValueRef{plain_value_id, version}` (an env var's `plain_value.plain_value`, a string or bool setting's `value.plain_value_ref`). Rename (`new_key`) appends an event with the new key and unchanged value facet. Delete appends a delete event and removes the identity row, its version rows and its key, so the name is free again; the log keeps the history. It is rejected while any setting or deployment config still references the entity.

`SecretSetRequest` and `PlainValueSetRequest` can atomically roll deployment env refs to the new immutable row. With `update_referencing_deployments`, `referencing_deployments` lists every referencing deployment as `DeploymentExpectedSeq{deployment_id, expected_seq}`. The backend derives the references from current stored specs, rejects stale, duplicate, missing, or extra entries, then commits the new value row and all deployment config/history versions in one transaction. A deployment already pinned to the resulting version is left unchanged, so a no-op plain value set with the flag still repoints deployments pinned to older versions and writes nothing else.

`POST /v1/secrets/reveal` is the only user-facing API that returns decrypted secret plaintext. It takes `SecretRevealRequest{secret_id, version}`, the same pair a reference pins, for exact-version reveal; list/state APIs return metadata only.

`SecretCreateRequest` and `SecretGenerateRequest` carry `system_space`. When it is set the secret is created in the root of space 0 and `space_id` and the directory are not read. It needs `secret:create` at the cluster level, and a name under `internal.` or `opendeploy.` is refused with `secret_reserved_name`. Every other secret endpoint refuses an internal secret with the same code, after the access check in space 0 (see [secrets.md](secrets.md#space-0)).

`POST /v1/secrets/generate` writes a secret value the caller never sees. It supplies a key and a generator specification, never a value, and receives only metadata, so a caller holding `secret : create` and nothing more — an agent session, under the builtin templates — can wire a fresh credential into a deployment without the plaintext reaching anywhere it can observe. It is create-only: an existing key is rejected, so it can never bury a value the caller cannot read back.

### Plain values
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/plain-values/create` | `PlainValueCreateRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/plain-values/set` | `PlainValueSetRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/plain-values/rename` | `PlainValueRenameRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/plain-values/move` | `PlainValueMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/plain-values/delete` | `PlainValueDeleteRequest` | — | ANY_OF default |

### Vault directories
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/vault-directories/list` | — | `VaultDirectoryList` | ANY_OF default |
| POST | `/v1/vault-directories/create` | `VaultDirectoryCreateRequest` | `VaultDirectory` | ANY_OF default |
| POST | `/v1/vault-directories/move` | `VaultDirectoryMoveRequest` | `VaultDirectory` | ANY_OF default |
| POST | `/v1/vault-directories/rename` | `VaultDirectoryRenameRequest` | `VaultDirectory` | ANY_OF default |
| POST | `/v1/vault-directories/delete` | `VaultDirectoryDeleteRequest` | — | ANY_OF default |

The shared secrets/plain values folder tree; see [secrets.md](secrets.md).

### Assets
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/assets/content` | `asset_id` and `version` query params | raw content bytes | ANY_OF default |
| POST | `/v1/assets/upload` | raw file body, `asset_id` or `key` plus `space_id`/`directory_id`/`unique_key` query params | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/assets/rename` | `AssetRenameRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/assets/move` | `AssetMoveRequest` | `CoreWriteUpdate` | ANY_OF default |
| POST | `/v1/assets/delete` | `AssetDeleteRequest` | — | ANY_OF default |

Assets are versioned file blobs stored as an identity row plus one row per content version (`assets`, `asset_versions`), surfaced on the stream as `Asset` payloads with `fs`, `space_id`, `sha256` (32 bytes), `size_bytes`, and `storage_key`. The stream's value history provides the space and content facet revisions. `/v1/assets/upload` is the single write path for content: `?asset_id=` appends the next content version of that asset, `?key=` creates a new asset. Rename appends an event without changing the content facet or existing pins and rejects an existing destination key. The stream carries only `Asset` metadata; content bytes are streamed exclusively by `GET /v1/assets/content?asset_id=N&version=V`, the same pair a spec pins. Every event also carries the content's `storage_key`, the name of its local file and S3 object. Content of every size uses local primary storage while Backup is disabled and S3 while Backup is enabled; changing Backup starts an asynchronous placement transition. Storage placement is transparent to these asset endpoints. Workers stream required asset blobs on demand over the mTLS cluster asset endpoint during preparation. See [Assets](assets.md) for storage modes, transition status, retention, restore, and compatibility.

### Asset directories
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/asset-directories/list` | — | `AssetDirectoryList` | ANY_OF default |
| POST | `/v1/asset-directories/create` | `AssetDirectoryCreateRequest` | `AssetDirectory` | ANY_OF default |
| POST | `/v1/asset-directories/move` | `AssetDirectoryMoveRequest` | `AssetDirectory` | ANY_OF default |
| POST | `/v1/asset-directories/rename` | `AssetDirectoryRenameRequest` | `AssetDirectory` | ANY_OF default |
| POST | `/v1/asset-directories/delete` | `AssetDirectoryDeleteRequest` | — | ANY_OF default |

The per-space asset folder tree; see [Assets](assets.md).

### Cluster transport (mTLS listener)
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| GET | `/v1/cluster/github-credentials` | — | `GithubCredentials` | NO_AUTH |
| GET | `/v1/cluster/asset?asset_id=<id>&version=<n>` | query params | raw asset bytes with `X-Opsagent-Asset-*` headers | NO_AUTH |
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
session start and an update for each commit that changes a path the node
takes. Workers send `NetMapStatus` on the request stream: the sequence of the
frame they stored, and the sequence whose network they programmed or the
error that stopped them.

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
field beside `seq`. A projection with no tree ends the session. Version 18
also added the four `/v1/cluster/acme/` calls and the method of an
`AcmeHttpChallenge` in `NetState`.

### Enrollment bootstrap (enrollment listener)
| Method | Path | Request | Response | Policy |
|--------|------|---------|----------|--------|
| POST | `/v1/enrollment/request` | stream `EnrollmentSecondaryMsg` | stream `EnrollmentPrimaryMsg` | NO_AUTH |

## Adding new endpoints

1. Add the RPC to the `api-contract/*_service.proto` file for the listener it belongs on. Request/response message types go in the entity's `api-contract/model_<entity>_operations.proto`; if the endpoint returns a clean data model shape directly, define it in `api-contract/model/<entity>.proto` instead.
2. Run `bash api-contract/proto_generate.sh`.
3. Implement the handler method in the matching package under `backend/app/primary`: `webuihandler`, `clusterhandler`, or `enrollmenthandler`.
4. The JS client method is generated automatically in `frontend/src/capi/capi.js`.
