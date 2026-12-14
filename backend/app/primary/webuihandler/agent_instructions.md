# OpenDeploy API instructions

You are talking to OpenDeploy, a deployment orchestration platform. This
document is everything you need to read and change its state over HTTP.

Base URL for this server: `{{.BaseURL}}`

## 1. Get a session

You have no credential yet. The operator made an agent link, and its token
is in the URL of this document. Ask for a session with it, show the operator
the approval code, and wait for them to approve it in their browser.

```sh
curl -sS -X POST '{{.BaseURL}}/v1/agent-sessions/request-start' \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"invite": "{{.Invite}}"}'
```

The response is `{"session_id": "...", "approval_code": "K7M-4QP2", "status": 1,
"request_expires_at": "..."}`. If the operator already has a request waiting,
the call is `409 agent_session_request_pending`: ask the operator to approve
or reject the earlier one first.

The link grants nothing by itself: every request waits for the operator's
approval. It can be revoked, it expires, and it may allow a limited number
of requests. The call is then `410 agent_session_invite_closed`, and a token
the server does not know is `401 agent_session_invite_invalid`. Do not
retry either: ask the operator for a new link from the Sessions page.

- **The link token is a secret too.** Do not print it or write it anywhere
  but the request above.

- **`approval_code` is meant to be shown.** Print it and tell the operator to
  approve the request on the Sessions page in OpenDeploy, checking the code
  matches. Without that check they cannot tell your request from anyone else's.
- **`session_id` is a secret.** It is how you collect the token. Do not print it, log
  it, or write it anywhere the operator's screen or your transcript will show.

Then poll every 5 seconds:

```sh
curl -sS -X POST '{{.BaseURL}}/v1/agent-sessions/get-session' \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"session_id": "<the session_id>"}'
```

`status` is `1` pending, `2` approved, `3` rejected, `4` revoked. Stop polling
on anything but `1`. The approved response carries `token` and `expires_at` —
**once**. Later calls return the status without the token.

A request expires unapproved after 10 minutes, and an approved one expires
uncollected after 15. Both come back as status `3`; start over with a fresh
`request-start`.

Store the token and the base URL yourself, however you normally persist state.
The token is valid for 6 hours and is not recoverable. Never echo it into
output, commit it, or write it into a file the operator did not ask for.

## 2. Making requests

Every authenticated call needs three headers:

```
Authorization: Bearer <token>
Content-Type: application/json
Accept: application/json
```

**`Accept: application/json` is mandatory.** Without it the server replies with
binary protobuf, which will look to you like a corrupted response.

Everything below is `POST` with a JSON body unless marked otherwise. JSON field
names are `snake_case`, matching the examples exactly. Timestamp fields are
RFC 3339 strings (`"2026-09-04T05:00:00Z"`); both observed status types use an
`updated_at` timestamp with nanosecond precision. Times named `*_time` and
the `time` of a commit are integer Unix milliseconds. Errors come back as
`{"code": 403, "display_err": "Access denied"}` — `code` repeats the HTTP
status. Do not retry a `4xx`; it will fail again. Retry `5xx` and connection
errors. `POST /v1/write` is the exception: it answers a write it refuses with
`200` and the refusal in the body (section 4).

## 3. What your session may do

Your token carries the rights of the operator who approved it, filtered
through the access rules the administrator has configured for this cluster.
Those rules — not this document — decide what you can call: the live API is
authoritative, and a `403` or a success from it always outranks anything
written here.

Under the builtin grant templates, a delegated agent session gets everything
in the approving operator's spaces except:

- **Logs.** Deployment logs, build output, run reports, and container metrics
  are withheld by default, because a running workload can echo a secret value
  into its output.
- **Secret values.** You may see secret metadata and create new secrets. By
  default you may not read, overwrite, rename, move, or delete one.
- **Deployments with host access.** Creating or updating a deployment with
  custom host mounts requires `use_host_mounts`; host networking requires
  `use_host_network`; a port forward on a host port below 1024, or a TLS
  passthrough route on one other than 443, requires `use_privileged_ports`.
  None is inherited by agents under the builtin roles.
  Every update is covered, including version changes, start/stop, and removing
  host access. A move to another space needs them in the destination space.
  An administrator can explicitly delegate these
  permissions. Managed volumes and asset mounts do not require `use_host_mounts`.
- **Deployments that run as a service account.** A deployment whose
  `spec.service_account` names a service account acts with the grants of
  that account from inside its containers. Every write of such a deployment
  requires `run_as` on the account, whether the saved spec names it or the
  new one does, so a rename, a version change and a start or stop are covered.
  A service account is
  a cluster-level entity, and none of this is inherited by agents under the
  builtin roles. Keep `spec.service_account` as the snapshot gives it when
  you update a deployment, and expect an `access` rejection for a deployment
  that has one.
- **The cluster itself.** Node management, enrollment, the software of the
  nodes, cluster settings, access rules and grants, domain policies, node
  access policies, config export, and Nix store resets all
  live at the cluster level (space `0`) and
  default to human-only — either invisible to you or `403`. Nodes are the
  exception on the read side: the state snapshot (section 4) includes every
  node that may run a space you can see, so you can place deployments.

An administrator writing custom rules is free to decide otherwise, in either
direction: your session may hold more than this list (including log access) or
less. When it matters, just try the call — or check your grants with
`GET /v1/auth/current/session` (section 11).

A denial is `403 Access denied`. Where you cannot even see the entity you get
`404` instead, so a `404` on something the operator says exists means it is
outside your session, not missing. Neither is a bug and neither has a
workaround: ask the operator to do that step in the browser, or to widen your
access if they meant to. A write (section 4) answers both as one `access`
refusal, which does not say which of the two it is.

Separately, anything that touches the operator's own credentials or sessions is
closed to agent tokens whatever their grants say, and answers
`403 delegation_not_permitted`: rotating the root key, inviting, approving,
rejecting and recovering users, passkey registration, `/v1/user-sessions/*`, and creating, approving, or
listing agent sessions. The writes among them (the approval of a user or of
an agent session, the create or the revoke of an agent link, the revoke of
a user invite or a recovery, the name of the user) are writes of the groups
`1`, `13` and `14`, which refuse an agent session
with an `access` rejection. There is no grant that opens these, so do not ask for
one. The one you keep is `/v1/agent-sessions/revoke` for your own session_id.

## 4. Reading and writing state

`POST /v1/global/events` with an empty body (`{}`) is the starting point. It
returns one message filtered to your access: `block_seq` (the cluster's
current block), `node_access` (below), `secrets_status` (section 8) and `block`,
a block frame. It holds `block`, the block the frame is at, and a frame for
each part of the state: `core` holds what users and the primary wrote, and
`reported` holds the statuses the nodes observed. `block` holds the
`block_seq`, the `epoch` and the `time` of that block, and its `seal`, which
holds for `core` and for `reported` the `write_seq` of the last write to that
part and the `hash` of its log. Each of the two frames holds `changes`. Each
entry of `changes` is one leaf of the cluster's state, and this answer holds
every leaf you can see: it is the snapshot the rest of this document refers
to. An entry of `core.changes`:

```json
{"path": [2, 2, 2, 24, 3, 8], "entity_type": 1, "entity_id": 24, "version": 8,
 "leaf": {"deployment": {
   "metadata": {"acceptance": {"block_seq": 3120, "write_seq": 2210, "time": 1756990000000},
                "authorship": {"author_kind": 1, "author": 3, "version": 8, "time": 1756990000000,
                               "session": {"value": {"user_session": 51}}},
                "created_time": 1756900000000},
   "deployment": {"id": 24, "name": "api", "space_id": 2, "spec": {...},
                  "scheduling": {"running": true, "dedicated_nodes": {"nodes": [1]}}}}}}
```

Read `entity_type`, `entity_id`, `version` and `leaf`. `path` says where the
leaf sits in its frame and you do not need to interpret it. `leaf` carries
exactly one field, named after its kind, and under it `metadata` beside the
entity. The entity's own field is named after the kind (`deployment`,
`instance`, `node`, `secret`, `plain_value`, `asset`, `network_policy`,
`space`, `user`, `vault_directory`, `asset_directory`, `grant_template`,
`grant`, `system_config`, `nix_store_reset`, `space_domain_policy`,
`node_access_policy`, `service_account`), except `attempt` under `acme_attempt`, `session`
under `agent_session` and `user_session`, and `invite` under `node_invite` and `agent_session_invite`. An observed status has no
`metadata`: `{"instance_status": {...}}` and `{"node_status": {...}}` hold the
status itself, and they are the entries of `reported.changes`. The
`entity_id` of a status is the id of its instance or its node, and its
`version` is the number of the status among those the instance or the node
had, from 1. The snapshot carries the latest one.

Skip an entry whose `leaf` is `{"id": …}`, `{"list": …}`,
`{"hostname": …}`, `{"counts": …}` or a key that ends in `_counts`: they
are the structure around the entities. A `list` entry states in `count` how many elements a list holds
in all, where the snapshot carries a part of it: the versions and the
instances of a deployment, and the statuses an instance or a node had. A
count entry is sent to a cluster admin alone. It has an `entity_type` and
no `entity_id`. It states how many entities of that type were ever written
(`total`), how many are in each class the type has (`reconciling`,
`deleted` and others), and how many a delete removed (`pruned`).

Entity types are numbers in JSON: 1 `deployment`, 2 `instance`, 3 `node`,
4 `secret`, 5 `plain_value`, 6 `asset`, 7 `network_policy`, 8 `space`, 9 `user`,
10 `vault_directory`, 11 `asset_directory`, 12 `authz_grant_template`,
13 `authz_grant`, 15 `system_config`,
16 `instance_status`, 17 `node_status`, 18 `agent_session`,
19 `user_session`, 20 `nix_store_reset`, 22 `space_domain_policy`,
23 `node_access_policy`, 27 `acme_issuance_attempt`, 30 `node_invite` (a link
a machine follows to ask to join the cluster, sent to a viewer of nodes
without its token), 33 `service_account` (an identity a deployment runs as,
sent to a viewer that holds `view` on it), 36 `agent_session_invite` (an
agent link of your user, without its token). Empty arrays and zero
values may be omitted in JSON; treat missing fields as empty.

`metadata` holds what is stated about the write that produced the entity,
never the payload: `acceptance.block_seq` and `acceptance.time` (the block of
the write and its time in epoch ms), `authorship.author_kind` and
`authorship.author` (kind 1 is a user and `author` its id, kind 2 is a node,
the primary included, and `author` its node id, kind 3 is the root key, and
kind 6 is a node invite, which authors the node of a machine that asked to
join, and kind 8 is an agent session invite, which authors the request of an
agent for a session),
`authorship.session` (for a user alone: `user_session` or `agent_session`
with the id of the session entity, so a write of an agent is a user's write
whose session is an agent session), `authorship.version` (the count of the
writes of the entity, 1 for its create; for a deployment it is the
deployment's version, and for a secret, a plain value or an asset it is not
the value version, which is the entry's `version`), and `created_time`. Use
`acceptance.block_seq` as the `expected_block_seq` of an endpoint that takes
one, and `authorship.version` plus one as the `version` of a mutation of the
write ("Writing an entity" below).

There is no incremental replay over JSON. To re-read later, call
`/v1/global/events` again and replace everything you hold with the new
snapshot. The write receipts in section 5 onward carry the same entries, so
you can patch your copy from a response without re-reading.
(`/v1/global/event-stream` does stream live blocks, but it is protobuf-only.)

**Deployments.** A deployment has one entry per version the snapshot
carries, with the same `entity_id` and a different `version`. The current
state is the entry with the highest `version`. Older versions are included
while an instance of the snapshot still pins them, and
`/v1/deployments/history` returns every version. The delete of a deployment is its last version: an entry
whose `leaf.deployment` holds `metadata` and no `deployment`. A deployment
whose newest entry is that one is deleted, and its older entries are the
versions instances still pin. The editable spec is `spec`;
`name`, `space_id`, and `scheduling` sit beside it. Each `instance`
carries `node_id`, `instance_ordinal`, `state`, and
`deployment` (`deployment_id` and the pinned `version`); resolve that
`version` against the deployment entries, which also gives the instance its
space, and join its observed
status (entity type 16, whose `entity_id` is the instance id). Join statuses
to instances by `instance_id`; inspect `preparer.inputs`, `preparer.image`,
and `runner.status` to find the failing stage. Build output and logs explain
why. Status `updated_at` is independent of `block_seq`. The snapshot includes live
instances and the last finalized run for an ordinal without a live placement.

**Values.** Every value version of a live secret, plain value, or asset is its own
entry with the same `entity_id` and a different `version`. Group by
`entity_id`; the highest `version` is current, and the pinnable values
are the distinct `version`s. A reference names the entity id and the
value version under a field for its type: `{"secret_id": <entity_id>, "version": <version>}`,
`{"plain_value_id": …, "version": …}`, or `{"asset_id": …, "version": …}`
(section 5). A rename or a move between folders
does not make a new version, so it is not a new value pin. A move to another
space makes a new entity with a new id (see "Moving to another space"). A secret
is metadata only: `{"id", "fs": {"key", "directory_id"}, "space_id"}`.
A plain value adds `value` in plaintext; an asset has `fs.key`, `sha256`,
`size_bytes`, and `storage_key`.

**Folders, grants and sessions** are entries like any other: the folders of
a space (types 10 and 11), the grants that select your user (type 13), your
own sessions (types 18 and 19) and the agent links of your user (type 36) are in the snapshot. There is no list endpoint
for them.

**Nodes** are entity type 3: `id`, `status` (4 is a normal member),
`operator` (`name`, `roles`, `enrolled_time`), `software` (the release the
node is to run of its agent and of its proxy), and
`reported` (`identifier`, `underlay_address`, `wg_public_key`,
`host_addresses`, `architecture`, `capacity`, and `software`, what the node
runs). Placement uses the node's `entity_id`, not the display
name. Which spaces a node may run is not on the node: the same message
carries `node_access`, `{"items": [{"node_id": 2, "run_deployment_spaces":
[1, 3]}]}`, with one item per node you can see listing the spaces you can
see that it may run. Place a deployment only on a node whose item lists the
deployment's space. Space `0` holds no deployment and is never listed.

**The software of a node.** Every node runs two parts of OpenDeploy, which
are not deployments: the agent (`software.agent`) and the proxy
(`software.net`). Each is `{"version": "v0.0.700", "sha256": "<base64>"}`,
the hash of the release binary for the node's `reported.architecture` (`1`
amd64, `2` arm64). What the node runs is `reported.software`: `agent` and
`net` with the version and the hash of the binary that runs, and
`agent.failed` (`version`, `reason`) when it could not install the last
release it was given. An upgrade is a write (section 4) of the node with
another `software`, which needs `update` on the node; a release of another
version than the node held must state its hash, or the write is refused by
rule `11`. `POST /v1/releases` `{}` lists the last 50 releases, each with
`binaries`, the `architecture` and `sha256` of each binary from the
release's `sha256sums.txt` (`{"version": "v0.0.700"}` gives that release
alone). Upgrade one node at a time, the
workers first and the primary last, and wait until `reported.software`
states the release before the next node. A worker on a newer cluster
protocol keeps running what it has until the primary follows.

Per deployment:

- `POST /v1/deployments/history` `{"deployment_id": <id>}` returns `entries`,
  newest first, each holding either a `version` (a config write: `metadata`
  and the `deployment` as that write left it, or `metadata` alone for the
  delete) or an observed `status`, and `instances`, every instance the
  deployment had, oldest first.
- `POST /v1/deployments/versions` `{"deployment_id": <id>}` returns deployable
  git commits or image tags for `target_version`, under the
  key matching the spec's source kind.
- `POST /v1/deployments/recently-deleted` `{"limit": 25, "offset": 0}`
  returns `items`, newest deletion first, and `total`, the count over all
  pages. Each item holds `last`, the last version before the delete
  (`metadata` and `deployment`, with its spec intact), and `deleted`, the
  metadata of the delete. `offset` skips that many
  deployments; `"space_id": <id>` keeps one space. `limit` is at most 200.
- A deleted deployment stays readable by its id: `/v1/deployments/history`,
  `/versions`, `/log-query`, `/run-report` (with an instance id from the
  history's `instances`) and `/v1/metrics/query` answer for it as for a live
  one, from what the primary and its nodes still hold. Every other endpoint
  answers `404` for it, and it cannot be changed, started or restored. The
  spec of its last version can seed a separate deployment.

### Writing an entity

`POST /v1/write` is the one write of most entities. Its body is
`{"operation_group_id": 1, "mutations": [...]}`. A mutation states one entity
whole, as the write leaves it, and the version the write makes:

```json
{"operation_group_id": 1, "mutations": [{
  "header": {"entity_type": 5, "kind": 2, "entity_id": 7, "version": 4},
  "body": {"payload": {"value": {"plain_value":
    {"id": 7, "space_id": 2, "fs": {"key": "log-level"}, "value": "info"}}}}}]}
```

- `operation_group_id` names what kind of write this is, and is required.
  `1` is a write of entities: any number of creates, updates and deletes. `2`,
  `3` and `4` are the move of a deployment, a plain value and an asset to
  another space (section 5, "Moving to another space"). `10` and `11` are the
  value and the place of a secret, and `12` is the move of a secret to
  another space (section 8). `13` and `14` are the writes of a signed-in
  person on users, links and sessions (section 12, Sessions), which are
  refused to you but for one. A write that states no group,
  or one the primary does not take, is refused as `malformed`.
- `kind` is `1` create, `2` update, `3` delete. `5`, a clone, is written in a
  move alone.
- `entity_type` is the number the snapshot gives the type (above). The field under `payload.value`
  names the type: `deployment`, `node`, `plain_value`, `asset`,
  `network_policy`, `space`, `vault_directory`, `asset_directory`,
  `authz_grant_template`, `authz_grant`, `space_domain_policy`,
  `node_access_policy`, `system_config`.
- `version` is the entity's `metadata.authorship.version` plus one. A create
  states `entity_id` `0`, `"id": 0` in the entity, and `version` `1`.
- An update is a full replacement. Take the entity from the snapshot, change
  it, and send all of it. There is no merge: a field you leave out is dropped.
- A delete is the header alone, with no `body`.

The mutations of one request are one write: all of them are accepted, or none
is. The state is checked as the whole write leaves it, so a change that needs
several entities to move together goes in one request (a plain value and the
deployments that pin it, section 7).

**A write answers `200` whether it was made or refused. Read `result` every
time.** The body holds one of two fields:

```json
{"result": {"receipt": {"block": {"block_seq": 812, ...}, "core": {"changes": [ ... ]}}}}
{"result": {"refused": {"rejection": {"value": {"stale": {"mutations": [0]}}}}}}
```

A refused write changed nothing. Another status means the request did not
reach the write: your session was refused (`401`, `403`), the body is not
JSON of this shape (`400`), or the primary failed (`5xx`).

`rejection.value` holds exactly one field, which is the class of the
refusal. A mutation is named by its position in your request, from `0`.

- `stale`, `{"mutations": [0]}`: the entity was written since you read it.
  Read it again and redo your change on top. This is the concurrency check;
  there is no `expected_block_seq` here.
- `access`, `{"items": [{"mutation": 0, "verb": 1, "kind": 2, "paths": []}]}`:
  you do not hold a permission the write needs, or an entity it names does
  not exist or is outside your session. The refusal does not say which.
  `verb` is `1` create, `2` update, `3` delete, `4` view, `7` host mounts, `8`
  host network, `9` privileged ports. `kind` is `1` space, `2` deployment, `3`
  secret, `4` plain value, `5` asset, `6` node, `7` cluster, `9` access, `10`
  domain policy. A `paths` entry points at the reference that names the
  entity. Do not retry: ask the operator (section 3).
- `group`, `{"group": 1, "rule": 4, "mutations": [0], "entities": []}`: the
  write is not one its operation group takes. `rule` says why:

  | `rule` | The write is refused because |
  |---|---|
  | `1` | The type or kind is not written here. A secret takes a delete alone, a node an update |
  | `2`, `3` | A create states `builtin`, or a deployment create states `volume_id` |
  | `4` | An update states the entity as it already is |
  | `5` | An asset names content the content store does not hold: no upload was answered with that `storage_key`, `sha256` and `size_bytes` (section 6) |
  | `6`, `7` | An update changes a field of a node other than its name and status, or a node status it may not change |
  | `8` | A deployment is deleted before it has stopped (section 5) |
  | `20` to `29` | A move (section 5, "Moving to another space") |
  | `42` to `45` | The cluster settings: large assets not all local, secrets locked, a web certificate that does not parse, a listener that cannot be bound |

- `laws`, `{"mutations": [{"violations": [{"law": { ... }, "paths": [ ... ]}]}], "truncated": false}`:
  the write breaks a rule of the data. Its list has one entry for each
  mutation of your request, in order, and an entry with no `violations` is
  not at fault. `truncated` `true` means there may be more violations than
  the ones listed.
- `malformed`, `{"reason": 3, "at": [{"mutation": 0}]}`: the request is not a
  write. `reason` is `1` no known group, `2` no mutation, `3` a header that
  does not fit its kind (a delete with a body, a create with an id or a
  version other than `1`), `4` a body that is not the type or id its header
  states, `5` an entity named twice, `6` a value that is not of its type (a
  union with no alternative, an enum number that is no case).

A refusal carries no message. A violation names its law by numbers:
`{"module": 2, "level": 1, "owner": 4, "owner_n": 11, "kind": 1, "n": 2}`.

- `level` says what the law reads. `1` is the value you stated and nothing
  else, and `2` the entity before and after your write: the request itself
  is wrong and will fail again as it is. `3` and `4` read other entities:
  the request conflicts with the state of the cluster.
- `owner` and `owner_n` name what declares the law. `owner` `1` is an entity
  type and `owner_n` its type number (`1` a deployment, `8` a space). `2` is a
  type inside an entity, `4` a kind of value (a name, a port, a path), `5` an
  enum, `6` a group of laws.
- `kind` `1` is a written law and `n` its number. `kind` `2` is a key that
  must be unique. `kind` `3` is a reference that must name an entity that
  exists, and `n` is the field that holds the reference.
- `paths` say where in the entity. A path is `steps`, each `{"kind", "n"}`:
  `1` a field by its number, `2` a position in a list, `3` a map key (in
  `key`, base64, for a string key), `4` an alternative of a union by its
  number. The numbers are the field numbers of the API's schema and not the
  JSON names.

The laws you are most likely to meet:

| `level`, `owner`, `owner_n`, `kind`, `n` | The law |
|---|---|
| `1`, any, any, `1`, any | A value at `paths` is not valid, or not in normal form. The primary changes nothing in what you state: a name with space around it, a list of a policy that is not sorted and free of duplicates, or a path that is not clean is refused. State it clean. The normal form of a deployment is in section 5 |
| `2`, any, any, `1`, any | A field that cannot change after the create (the space of an entity, the name of a deployment, `builtin`), or a built-in that cannot be changed or deleted. A move to another space is a write of its own group |
| `1`, `1`, `1`, `1`, `5` | A running deployment states no workload version |
| `4`, `6`, `2`, `1`, `1` | A deployment with this name is already on the node, in the space |
| `4`, `6`, `2`, `1`, `2` | The node may not run the space (section 9, node access) |
| `4`, `6`, `2`, `1`, `3` | The space may not publish the hostname (section 9, domain policies) |
| `4`, `6`, `2`, `1`, `4` | A host port or listener is one the cluster settings reserve |
| `3`, `1`, `1`, `1`, `13` | Another deployment holds the volume |
| `3` or `4`, any, any, `3`, any | A delete of an entity that another entity still names. The owner is the type that holds the reference |
| `3`, any, any, `2` or `1`, any | A name or a key that is taken |

For any other law, report the numbers and the path to the operator: the
project's data model names each law.

The cluster settings are the `system_config` entity (type 15, id 1). An update
states every setting: take `settings` from the snapshot, change it, and send
it whole. A setting the snapshot does not state has its default; state the
default with the rest (`auth.password_login_enabled` and
`auth.require_passkey` `false`, `archive.enabled` `false`, `archive.s3_path`
`"opendeploy/archive"`). A setting that holds a secret is optional and may be
left out.

The receipt holds every entity the write touched, in the entries of a
snapshot. Read the id of a create from `entity_id`. A delete leaves no entry.

## 5. Deployments

### Creating

A deployment is created by a create mutation of the write (section 4):

```sh
curl -sS -X POST '{{.BaseURL}}/v1/write' \
  -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"operation_group_id": 1, "mutations": [{
       "header": {"entity_type": 1, "kind": 1, "entity_id": 0, "version": 1},
       "body": {"payload": {"value": {"deployment": {
         "id": 0, "name": "api", "space_id": 2,
         "scheduling": {"running": false, "placement": {"value": {"dedicated_nodes": {"nodes": [1]}}}},
         "spec": { ... }}}}}}]}'
```

`scheduling.placement.value.dedicated_nodes.nodes` must name exactly one
node, and the node must allow the space. `name` is unique per (name, space,
node) — a clash is refused as a law (section 4). Create it stopped, then deploy
a version as in "Changing" below.

Write the `spec` by copying a working deployment's spec out of the snapshot
(or the last version of a deployment from `recently-deleted`) and editing it. It is a large
validated shape and inventing one field-by-field mostly produces `400`s. The
workload lives in `spec.workload.value.container` (`source`, `runtime`,
`version`, `upgrade_strategy`).

A write of a deployment checks the spec against the cluster's state and
nothing else. It does not reach the repository or the registry, and it does
not read the secret an HTTPS route names as its certificate. A wrong one is
accepted and then fails on the node when the deployment is prepared. So check
first.

Before pointing a spec at a repo or image you have not used here before,
`POST /v1/repos/validate` checks it is reachable:

```json
{"source": {"nix_image_build": {"repo_url": "github.com/owner/repo", "selected_branch": "main",
                                "check_repo": true, "check_branch": true}}}
{"source": {"container_image": {"image": "ghcr.io/owner/app", "refresh_versions": true}}}
```

Before starting a Nix deployment at a commit, check the exact commit and
flake the same way. Read `git_repository.ok`, `commit_check.ok` and
`nix_flake_file.ok` under `source.nix_image_build` in the answer:

```json
{"source": {"nix_image_build": {"repo_url": "github.com/owner/repo",
                                "selected_commit": {"id": "<40-character commit>"},
                                "selected_flake_path": "flake.nix",
                                "check_repo": true, "check_commit": true, "check_flake_path": true}}}
```

`POST /v1/secrets/check-certificate` with
`{"secret_id": 12, "version": 3, "hostname": "app.example.com"}` answers
whether that version of a secret is a certificate an HTTPS route of the
hostname can serve: `result` is `1` when it is, `2` when the value is not a
certificate and its key, `3` when the certificate does not cover the hostname
and `4` when it has expired, with `not_after`. It needs the permission to
reveal the secret, which you do not hold by default (section 8). Without it,
ask the operator to check the certificate, or read the prepare output after
the write: a value that is no certificate, or one that does not cover the
hostname, fails the preparation of the deployment.

The response to create, and to every write below, holds a **receipt**. The
write (`POST /v1/write`) states it under `result.receipt` (section 4), and an
endpoint of its own states it as the whole body:

```json
{"block": {"block_seq": 3124, "epoch": 1, "time": 1756990000000,
           "seal": {"core": {"write_seq": 2212, "hash": "..."}, "reported": {"write_seq": 9120, "hash": "..."}}},
 "core": {"changes": [
   {"path": [2, 2, 2, 25], "entity_type": 1, "entity_id": 25, "removed": true},
   {"path": [2, 2, 2, 25, 1], "entity_type": 1, "entity_id": 25, "leaf": {"id": 25}},
   {"path": [2, 2, 2, 25, 2], "entity_type": 1, "entity_id": 25,
    "leaf": {"list": {"count": 1}}},
   {"path": [2, 2, 2, 25, 3, 1], "entity_type": 1, "entity_id": 25, "version": 1,
    "leaf": {"deployment": {"metadata": {...}, "deployment": {...}}}}]}}
```

A receipt is a block frame like the snapshot's, with `core` alone. It does
not hold everything you can see: `core.changes` holds every entity the write
touched as it is after the write, in the same entries as the snapshot: for a secret, a plain value or an asset, one entry
per version it holds, and for a deployment one entry per version and one per
instance. An entry with `removed` true says that
what you held at that `path`, and under it, is replaced by the entries that
follow. Read the new `version` and `metadata.acceptance.block_seq` from the entry
with the highest `version`, and replace your copy of the entity with the
receipt's entries. An endpoint that is not the write states the one entity it
is about; other entities it changed are in the next snapshot. A receipt
with no entry in `core.changes` means the write was accepted and the entity is outside what
your session sees.

### Changing

Every change of a deployment is an update mutation of the write (section 4)
that states the deployment whole. There is no partial update:

1. Take the `deployment` from the snapshot, with its
   `metadata.authorship.version`.
2. Change that object.
3. Send all of it as the body of an update with `version` one higher.

What to change, for each kind of change:

- Deploy a version: set `spec.workload.value.container.version` to an id from
  `/v1/deployments/versions`, and `scheduling.running` to `true`.
- Stop or start the workload: set `scheduling.running`. The version stays, so
  a later start reuses it.
- Restart the running workload: add one to `scheduling.restart_generation`.
- Change the configuration: change `spec`.

`space_id` and `volume_id` cannot change. A deployment keeps its space for
life; to move it, see "Moving to another space". A field you leave out is
*dropped*. A `stale` refusal means the deployment was written since you
read it: read it again and redo your change on top. An update that changes
nothing is refused by rule `4` of the group.

**The spec must be in normal form.** The primary changes nothing in what you
state, and refuses a deployment that differs from its normal form with the
law of the value that is not normal, at its path (section 4). A spec copied
from the snapshot is in normal form. For what you add or edit:

- No space around an env var name, a mount path (`default_volume`, `mounts`,
  `cross_deployment_mounts`, `asset_mounts`), a host path or an extra name of
  an issued TLS mount.
- `override_command` holds no empty argument and no space around one.
- An ingress `hostname` is lower case with no trailing dot.
- An HTTPS `path_prefix` is `/`, or starts with `/` and does not end with one.
- An address of an ingress `listen` entry has no bit set past its prefix
  length.
- A Nix `flake` is a clean relative path (`flake.nix`, `sub/flake.nix`, with
  no `./` and no `//`).
- `readiness_signal` is stated with the rollover upgrade strategy alone
  (`upgrade_strategy` `2`).
- A stopped deployment whose source changes to another repository, flake or
  image repository states an empty `version`.

After any change, poll `POST /v1/global/events` and read the deployment's
instances and their statuses until it settles. A `200` from the write means the config was accepted, not that the
workload is running.

### Moving to another space

A deployment, a secret, a plain value and an asset keep one space for life. A
move to another space **creates a new entity with a new id in the destination
and deletes the old one**, in one write. History, logs, metrics and grants stay
with the old id. Ask the operator first, as for a delete (section 10).

1. `POST /v1/moves/preview` `{"entity_type": 1, "entity_id": 24, "space_id":
   3}` (`entity_type` 1 deployment, 4 secret, 5 plain value, 6 asset; add
   `directory_id` for the destination folder of a value or an asset). It
   writes nothing. The answer holds `referencing_deployments` and
   `referencing_network_policies`, the entities the move rewrites to point at
   the new id, each with the block of its last write; `refusals`, each `{"code",
   "message", "entities"}`, which is every reason the move would be refused
   now; and `grant_ids` and `hidden_grants`, the grants that name the old
   entity and are not carried over.
2. If `refusals` is empty, send the move as a write of the move group of
   the entity type (`operation_group_id` `2` deployment, `3` plain value, `4`
   asset, `12` secret). Its mutations state exactly what the move does:
   - First, the clone: `kind` `5`, `entity_id` `0`, `version` `1`, and
     `source_id` the id of the entity that moves. Its body is that entity as
     the snapshot holds it, with `"id": 0` and `space_id` the destination. A
     deployment also states `volume_id`: its own `volume_id`, or its id when
     it has none. A plain value, an asset or a secret states the destination
     folder in `fs.directory_id` (left out for the space root). A secret
     states no `value` and no `sealed`: the primary seals its value again
     for the new id.
   - Then one update for each entity of the two lists of the preview, whole,
     at its `version` plus one, with every reference to the old id changed
     to name the clone. The clone has no id yet: name it by the placeholder
     `4503599627370496` (2^52). A reference to a moved deployment becomes
     `{"deployment_id": 4503599627370496, "space_id": <destination>}` in an
     `address` env var and `"deployment_id": 4503599627370496` in a
     cross-deployment mount and in a peer of a network policy. A pin of a
     moved value becomes the placeholder as its id with `"version": 1`.
   - Last, the delete of the old entity, at its `version` plus one.

   ```json
   {"operation_group_id": 3, "mutations": [
     {"header": {"entity_type": 5, "kind": 5, "entity_id": 0, "version": 1, "source_id": 7},
      "body": {"payload": {"value": {"plain_value":
        {"id": 0, "space_id": 3, "fs": {"key": "log-level", "directory_id": 3}, "value": "info"}}}}},
     {"header": {"entity_type": 1, "kind": 2, "entity_id": 24, "version": 9},
      "body": {"payload": {"value": {"deployment": {"id": 24, "...": "whole, each pin of plain value 7 now {\"plain_value_id\": 4503599627370496, \"version\": 1}"}}}}},
     {"header": {"entity_type": 5, "kind": 3, "entity_id": 7, "version": 5}}]}
   ```

   The primary derives the same mutations and refuses a write that differs
   from them (section 4): rule `20` of the group for a write that is not this
   shape, rule `22` for referrers that differ from the ones the primary
   holds, rule `23` for a body or a set of entities that differs, and
   `stale` for an entity written since you read it. Preview again, read the
   entities again, and build the write again.
3. The receipt holds every entity the move touched. The entry of the moved
   type is the new entity, and its `entity_id` is the new id. Use it from
   then on; the old id is deleted.

A deployment must be stopped before it is moved. The new deployment is
stopped, at version 1, with the same definition, and it keeps the old
deployment's data volume. Every deployment that referenced the old one by an
`address` env var or a cross-deployment mount, and every network policy that
named it, is rewritten in the same write, and a rewritten deployment that is
running restarts. The move is refused when one of them could not reference the
new deployment: a referencing deployment must be in the destination space,
unless the destination is the global space. You need `delete` on the old
entity, `create` in the destination, and `update` on everything rewritten.

A secret of the system space does not move, and the move of a secret needs
the secrets unlocked (section 8).
The new plain value, asset or secret holds the current value alone, as
`version` 1, and every pin of the old id is rewritten to it. A deployment that
pins an older version must be rolled to the current one first.

### Deleting

A delete is a mutation of the write (section 4):
`{"operation_group_id": 1, "mutations": [{"header": {"entity_type": 1, "kind": 3, "entity_id": <id>, "version": <version + 1>}}]}`.
The workload must already be stopped (rule `8` of the group otherwise), and
nothing else may name the deployment: an address in another deployment's
environment, a mount from it, or a network policy (a law of `kind` `3`
otherwise). Ask the operator first (see section 10).

### Referencing values from a spec

Inside `workload.value.container.runtime.env_vars`, each entry's `value` is
one of:

```json
{"literal": {"value": "literal"}}
{"secret": {"secret": {"secret_id": 30, "version": 1}}}
{"plain_value": {"plain_value": {"plain_value_id": 5, "version": 3}}}
{"asset": {"key": "nginx.conf", "asset": {"asset_id": 8, "version": 2}}}
{"address": {"deployment_id": 9, "space_id": 2}}
```

Files are mounted with `workload.value.container.runtime.asset_mounts`:

```json
{"asset": {"asset_id": 8, "version": 2}, "container_path": "/etc/nginx/nginx.conf", "permission": 2}
```

Every one of these pins an immutable value: `secret_id`, `plain_value_id`, or
`asset_id` is the entity id and `version` is the `version` of the entry. Uploading a
new asset version or setting a plain value to a new value therefore changes nothing
until you update the spec to pin the new version.

### Logs, run reports, and metrics

All of these are withheld from agents under the builtin rules (section 3): a
`403` means ask the operator, not retry. When your session does hold them:

`POST /v1/deployments/log-query` searches one deployment's stored logs and
returns the newest matches in a single round trip — no pagination, no tailing:

```json
{"deployment_id": 24,
 "time_start": "2026-09-04T05:00:00Z", "time_end": "2026-09-04T05:30:00Z",
 "filters": [{"field": "", "op": "contains", "value": "prediction"}],
 "limit": 500, "order": "desc"}
```

- `time_end` defaults to now and `time_start` to 12 hours before it.
- Every filter has to match. `field` empty matches the message text; `level`
  and `msg` address those parsed columns; `version`, `node`, `run`,
  `instance_ordinal` and `stream` address the record's metadata; any other
  name is a structured field of the line. `op` is `eq`, `neq`, `contains`, `not_contains` (the last two
  case-insensitive), `exists`, `not_exists`, or `in` with `values`.
- `limit` caps the returned records (default and maximum 5000). `stats` in
  the response reports `matched_rows` over the whole range and whether the
  result was `truncated`; narrow the window or the filters rather than raising
  the limit.
- Records are in `records`, each with `time` (unix nanoseconds), `level`,
  `msg`, `fields`, and `run`.
- `deployment_id: 0` with `target_node_id` and `node_component` searches the
  log of a part of that node instead of a workload's: `1` its agent, `2` its
  proxy. It needs `view_logs` on the node.

`POST /v1/deployments/run-report` `{"instance_id": 807, "run": 1}`
summarises one run of one instance: start and stop times, exit code, and the
last 20 log lines in `log_lines`. The instance id comes from the snapshot or
from `/v1/deployments/history`; runs count from 1 and go up by one on every restart.
`crash_reason` is non-zero when the agent ended the container itself, and the
same field is on `runner` in the instance status: `1` its network could not
be recovered after an agent restart, `2` its address could not be published,
`3` its readiness listener failed, `4` it did not report ready before the
readiness timeout. A container that exited on its own has `0`.

`POST /v1/metrics/latest` (empty body) is the live overview: the newest
sample of every running container you can see, in `entries`. Each carries the
raw `sample` (cgroup counters and gauges such as `cpu_usage_usec`,
`mem_current`, `pids`, and the `psi_*` pressure values) and `rates`, the
per-second rate of every counter against the previous sample. CPU rates are
in microseconds per second, so `cpu_usage_usec` divided by 1e6 is the number
of CPUs in use. `volumes` lists the size of every deployment volume on every
node, running or not: `deployment_id`, `node_id`, `bytes` (allocated, as `du`
reports), `inodes`, and `time`, when it was measured in Unix milliseconds.
Each volume is measured every 30 minutes.

An entry of `deployment_id` `1` is the proxy of the node that sampled it,
and is listed when you hold `view_logs` on that node.

`POST /v1/metrics/query` returns one deployment's history on a time grid
(or, with `deployment_id` `0`, `target_node_id` and `node_component` `2`,
the history of the proxy of that node):

```json
{"deployment_id": 24,
 "time_start": "2026-09-03T18:00:00Z", "time_end": "2026-09-04T06:00:00Z",
 "step_ms": 120000, "fields": ["cpu_usage_usec", "mem_current"]}
```

- The range defaults to the last hour. `step_ms` is the bucket width (at least
  10000; `0` lets the server pick about 300 buckets). `fields` empty means
  every metric. Optional `instance_id`, `deployment_version`, and
  `run` narrow the result to one placement.
- The response carries `time_start`, `step_ms`, `buckets`, and one entry in
  `series` per (run, field) with `values`: one number per bucket, oldest
  first. A counter series (`kind` `0`) is already a per-second rate; gauges
  (`kind` `1`) and kernel averages (`kind` `2`) are bucket means. A bucket
  with no data is `null`.
- `volume_bytes` and `volume_inodes` (`kind` `3`) are the size of the
  deployment's volume. They come back as one series per node for the whole
  deployment, with `run` `0`, holding the last 30-minute reading; the
  instance, version and run filters do not apply to them.
- Prefer one wide window at a coarse step over many narrow ones; each call
  fans out to every node holding the deployment.

`POST /v1/metrics/nodes/latest` (empty body) is the same overview for the
nodes themselves: one entry per connected node you can see. The `sample` is
the host's newest reading: `cpu_count`, `load1`, `mem_total`,
`mem_available`, the `psi_*` pressure values, and the filesystem that holds
the OpenDeploy data as `fs_data_total_bytes`, `fs_data_free_bytes` and
`fs_data_avail_bytes` (used is total minus free). Any other filesystem an
OpenDeploy directory sits on is in `extra_filesystems`, keyed by mount point.
`rates` holds the per-second rate of the counters (`cpu_usage_usec`, `net_*`,
`io_*`), in the units of the container overview.

`POST /v1/metrics/nodes/query` returns one node's history on the same grid:

```json
{"node_id": 1,
 "time_start": "2026-09-03T18:00:00Z", "time_end": "2026-09-04T06:00:00Z",
 "step_ms": 120000, "fields": ["cpu_usage_usec", "mem_used", "fs_data_used_bytes"]}
```

- The range, `step_ms` and `fields` behave as in `/v1/metrics/query`. The
  response has one entry in `series` per field, with the same `kind` values
  and `null` for an empty bucket.
- Besides the sample's own fields, `fields` accepts four derived gauges:
  `mem_used`, `swap_used`, `fs_data_used_bytes` and `fs_data_inodes_used`.
- A node that is not connected answers `502`.

`POST /v1/archive/status` (empty body) says where the sealed log and metrics
files of each node are. `enabled` is true when nodes send them to the backup
bucket. Each entry in `nodes` has `logs`, `deployment_metrics` and
`node_metrics`, and each of those has `local` (files the node still holds),
`archived` (files the bucket holds) and `pending` (files still to send) as
`chunks` and `bytes`, plus `last_archived_at` in Unix milliseconds. It needs
view on nodes in every space. A file is sealed after its day ends, and a node
sends its sealed files once an hour.

## 6. Assets

An asset has a stable `id`. Its snapshot entries carry `fs.key`,
`fs.directory_id`, `space_id`, `sha256`, and `size_bytes`, one entry per
`version` (section 4). Specs pin `{"asset_id": <id>, "version": <version>}`.

Assets live in a per-space folder tree (entity type 11,
root = directory `0`), and keys are unique per folder, not globally.

The bytes and the asset are written in two requests. First upload the bytes.
The body is the raw content, and it needs no declared length:

```sh
curl -sS -X POST '{{.BaseURL}}/v1/assets/content' \
  -H "Authorization: Bearer $TOKEN" -H 'Accept: application/json' \
  --data-binary @nginx.conf
```

The answer is `{"storage_key": …, "sha256": …, "size_bytes": …}`: what the
primary now holds. The upload writes no asset. Compare `size_bytes`, and the
hash when you have it, with the file you sent.

Then write the asset through the write (section 4, entity type 6), with the
three fields copied from the answer as they are:

- **A new version of an existing asset** is an update. Send the asset whole
  as the snapshot holds it, with `storage_key`, `sha256` and `size_bytes`
  replaced. This is almost always what you want: the asset keeps its id, and
  its `version` moves on by one.
- **A new asset** is a create, with `fs.key`, `fs.directory_id` (left out at
  the space root) and `space_id`. Only create when the operator asked for a
  brand-new asset. A key that is taken in that folder is refused with a law
  of `kind` `3`.

A write that states other content fields than an upload answered with is
refused by rule `5`. Content that no asset names is removed a day after its
upload, so write the asset soon after. An update that states the content the
asset already has is refused by rule `4`. The receipt holds the asset with
its new `version`. Writing an asset does not change what deployments serve;
update the spec to pin that version (section 5).

Reading and organising:

- `GET /v1/assets/content?asset_id=12&version=3` — the bytes of one content version, addressed by the asset id and its `version`.
- A rename, and a move to another folder of the same space, are updates of
  the `asset` through the write (section 4): change `fs.key` or
  `fs.directory_id` (leave `directory_id` out for the space root) and send the
  asset whole, with its content fields (`sha256`, `size_bytes`,
  `storage_key`) as they are. Its `space_id` cannot change there.
- A delete is the delete mutation of entity type 6. It is refused while a
  deployment or a cluster setting pins the asset, with a law of `kind` `3`
  (section 4).
  Destructive, see section 10.
- A move to another space makes a new asset in that space and deletes this
  one. It is a write of operation group `4` (section 5, "Moving to another
  space"). The content is not uploaded again.
- A folder is an `asset_directory` (type 11) with `space_id`, `key` and
  `parent_id` (left out at the space root), created, renamed, moved inside
  its space and deleted through the write. A directory must be empty to
  delete; contents are never cascaded.

## 7. Plain values

A plain value has a stable `id`, with `fs.key`, `fs.directory_id`, `space_id`,
and plaintext `value`, one snapshot entry per value version (the entry's
`version`, which env refs pin).
Plain values and secrets share one folder tree per space (`vault_directory`
entities, root = directory `0`). Names are unique per folder.

A plain value is written through the write (section 4), as entity type 5:

- Create: `{"id": 0, "space_id": 2, "fs": {"key": "log-level"}, "value": "debug"}`
  (add `fs.directory_id` to create inside a folder). Its first value version
  is `1`.
- Set: an update that changes `value`. It makes the next value version: the
  highest `version` among the value's entries, plus one. An update that
  changes `fs.key` or `fs.directory_id` alone is a rename or a move inside
  the space and makes no value version.
- Delete: the delete mutation. It is refused while a deployment or a cluster
  setting pins the value, with a law of `kind` `3` (section 4). Destructive, see
  section 10.

To set a value and move the deployments that pin it to the new version, state
them in the same write: the update of the plain value, and an update of each
deployment with the `version` of its env ref set to the new value version.

```json
{"operation_group_id": 1, "mutations": [
  {"header": {"entity_type": 5, "kind": 2, "entity_id": 7, "version": 4},
   "body": {"payload": {"value": {"plain_value": {"id": 7, "space_id": 2, "fs": {"key": "log-level"}, "value": "info"}}}}},
  {"header": {"entity_type": 1, "kind": 2, "entity_id": 3, "version": 9},
   "body": {"payload": {"value": {"deployment": {"id": 3, "...": "the deployment whole, its env ref at the new value version"}}}}}]}
```

You choose which deployments move. One you leave out keeps its pin on the
older version. The write is refused as a whole when one of the deployments is
refused: a spec that is no longer valid, or a deployment you may not update.

- A move to another space makes a new plain value there and deletes this
  one. It is a write of operation group `3` (section 5, "Moving to another
  space").
- A folder is a `vault_directory` (type 10) with `space_id`, `key` and
  `parent_id` (left out at the space root), created, renamed, moved inside
  its space and deleted through the write. It must be empty to delete.

**Plain values are not secrets.** Their values are stored in plaintext and are
returned in the snapshot. Never put a credential in one — use section 8.

## 8. Secrets

**The default posture: you can create a secret but not read one.** Secret
metadata is visible to you as `secret` entities (name, folder, value versions
— never plaintext). Everything that would expose or destroy a value is denied
by default: `/v1/secrets/reveal` returns `403`, and a
write of a secret is refused with an `access` rejection, unless the
administrator has granted them to you. The writes of a secret are the write
of its value (`operation_group_id` `10`, which carries a plaintext value), the
write of its place (`operation_group_id` `11`, a rename or a move to another
folder of its space), its move to another space (`operation_group_id` `12`,
section 5, "Moving to another space") and its delete (the delete mutation of
entity type 4 in a write of group `1`). When they are denied, ask the operator to do those in
the browser.

With the grant, a write of group `10` is one create or one update of a
secret whose payload states `value` (the plaintext, base64 in JSON) and no
`sealed`, and after an update any number of updates of deployments, which can
pin the value version the write makes (the current one plus 1). A create
also needs `reveal` in the space. A write of group `11` is updates of secrets
that state `fs` as it should be and no `value`.

What you can do is `generate`, because the value is produced inside the server
and never leaves it:

```sh
curl -sS -X POST '{{.BaseURL}}/v1/secrets/generate' \
  -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"key": "postgres-password", "space_id": 2, "spec": {"password": {"length": 32}}}'
```

The response is a receipt containing only metadata:

```json
{"block": {"block_seq": 3125, "epoch": 1, "time": 1756990000000,
           "seal": {"core": {"write_seq": 2214, "hash": "..."}, "reported": {"write_seq": 9131, "hash": "..."}}},
 "core": {"changes": [
   {"path": [2, 2, 3, 30], "entity_type": 4, "entity_id": 30, "removed": true},
   {"path": [2, 2, 3, 30, 1], "entity_type": 4, "entity_id": 30, "leaf": {"id": 30}},
   {"path": [2, 2, 3, 30, 2, 1], "entity_type": 4, "entity_id": 30, "version": 1,
    "leaf": {"secret": {
      "metadata": {"acceptance": {"block_seq": 3125, "write_seq": 2214, "time": 1756990000000},
                   "authorship": {"author_kind": 1, "author": 3, "version": 1, "time": 1756990000000,
                                  "session": {"value": {"agent_session": 44}}},
                   "created_time": 1756990000000},
      "secret": {"id": 30, "fs": {"key": "postgres-password"}, "space_id": 2}}}}]}}
```

`entity_id` is the stable identity. Pin it with its `version`:

```json
"env_vars": {"POSTGRES_PASSWORD": {"value": {"secret": {"secret": {"secret_id": 30, "version": 1}}}}}
```

and send the deployment through the write as in section 5. The workload
receives the value at spawn time; you never handle it.

- **`length`** defaults to 32 and must be 16–4096. Out of range is a `400`, not
  a clamp.
- **`include_symbols`** defaults to false. Leave it that way unless the operator
  asks otherwise — without `reveal` you cannot read the value back to debug a
  quoting problem in a shell or connection string.
- **The name must be new.** An existing name in that space root is
  `400 secret_name_exists`. `generate` cannot rotate a secret, only create one;
  rotating means a write of the secret's value (`operation_group_id` `10`),
  so unless you hold that, ask the operator to rotate.
- Generated secrets land in the space root. Names are unique per folder, not
  globally.
- `password` is one specification among future others. Send exactly one.

`secrets_status` in the answer of `/v1/global/events` reports whether the
store is unlocked. If `unlocked` is false, every secret operation fails until the operator unlocks
it — that is not something you can fix.

## 9. Spaces

Spaces are entity type 8 in the snapshot (`id`, `name`), written through the
write (section 4). You can rename one (an update that states
`{"id": 2, "name": "staging"}`) and delete one (the delete mutation), but by
default **not create one** — a create is an `access` refusal under the
builtin rules. A delete is refused while anything is in the space or names
it, with a law of `kind` `3` for each kind of reference that does. Deleting a space is the most destructive call in this API;
treat it as section 10 and expect to be told no.

### Network policies

Workloads reach each other within a space, and anything can reach the
`global` space (id `1`), by default. Crossing any other space boundary needs
an explicit policy. Policies are global entities, not part of a spec; they are
entity type 7 in the snapshot, filtered to the ones whose peers you can see.

```json
{"action": 1,
 "source": {"target": {"value": {"space": {"space_id": 2}}}},
 "destination": {"target": {"value": {"deployment": {"deployment_id": 9}}}},
 "ports": [{"protocol": 1, "range": {"start": 5432, "end": 5432}}]}
```

`action` `1` is allow, the only action. A peer's `target.value` is either
`space` (a whole space) or `deployment` (one deployment); a move of the
deployment to another space rewrites the peer to the new deployment. `ports` empty means every port and
protocol; `protocol` is `1` for TCP or `2` for UDP, and `range` is inclusive. Writing needs update rights on the
destination's space, and a policy whose source and destination resolve to the
same space is rejected as redundant. A policy is written through the write
(section 4) as a `network_policy`: the object above with its `id` (`0` in a
create). A delete is destructive (section 10).

### Domain policies

Which space may publish which ingress hostname is decided by the cluster's
domain policies, entity type 22. They are cluster-level and human-only by
default: your snapshot normally holds none, and a write of one is an `access`
refusal. What you will meet is the refusal. A deployment create, spec update, or move
to another space whose `networking.ingress` names a hostname its space is not allowed
breaks the law of published hostnames (section 4), and the path names the
route. Choose a hostname the
space is allowed, or ask the operator to change the policy. Do not work
around it with another space.

When your session does hold them, a policy is a name, a `disabled` flag, and a
rule shaped like an access rule:

```json
{"name": "prod-names", "disabled": false,
 "rule": {"effect": {"value": {"deny": {}}},
          "selector": {"spaces": {"all_spaces_excluding": {"values": [3]}},
                       "domains": {"exact_domains": {"values": ["example.com", "*.example.com"]}}}}}
```

`effect.value` is `allow` or `deny`. Each selector position sets exactly one
list: `exact_…` covers the listed values, `all_…_excluding` covers everything
else, and an empty excluding list covers everything. A domain is a hostname,
or `*.` and a hostname for every name below it at any depth, which does not
include the hostname itself. Enabled denies are checked first, then enabled
allows, and a hostname no allow covers is refused.

A policy is written through the write (section 4) as a `space_domain_policy`
with `id`, `name`, `disabled` and `rule`. Its lists are stated in normal
form: space ids ascending, domains in lower case and sorted, no duplicates.
A create, an update or a delete breaks the law of published hostnames
(section 4) when the change
would leave a hostname some deployment already publishes without permission. A cluster starts with one policy,
`default_ingress_domains`, which allows every space every hostname.

### Node access policies

Which node may run which space's deployments is decided by the cluster's
node access policies, entity type 23. They are cluster-level and human-only
by default: your snapshot normally holds none, and a write of one is an
`access` refusal. What you read is their outcome, `node_access` (section 4),
and what you may meet is the refusal. A deployment create, or a move to
another space, on a node that may not run the space breaks the law of
placements (section 4). Choose a node
that `node_access` lists for the space, or ask the operator to change the
policy. Do not work around it with another space.

When your session does hold them, a policy is a name, a `disabled` flag, a
`builtin` marker, the `nodes` it covers, and a rule shaped like an access
rule:

```json
{"name": "edge_runs_edge_only", "disabled": false, "builtin": 0,
 "nodes": {"exact_nodes": {"values": [5]}},
 "rule": {"effect": {"value": {"deny": {}}},
          "selector": {"permissions": {"exact_permissions": {"values": [1]}},
                       "spaces": {"all_spaces_excluding": {"values": [4]}}}}}
```

`effect.value` is `allow` or `deny`. `nodes` and each selector position set
exactly one list: `exact_…` covers the listed values, `all_…_excluding`
covers everything else, and an empty excluding list covers everything.
Permission `1` is running deployments, the only node permission. Enabled
denies are checked first, then enabled allows, and what no allow covers is
refused. Space `0` holds no deployment, so no node runs it.

A cluster holds one built-in: `all_spaces_everywhere` (`builtin` 2, every
node runs every space, may be disabled). It cannot be edited or deleted.

A policy is written through the write (section 4) as a `node_access_policy`
with `id`, `name`, `disabled`, `builtin` (`0` for a policy you make), `nodes`
and `rule`. Its lists are stated sorted and without duplicates. A create, an
update or a delete breaks the law of placements (section 4) when the change
would leave a deployment, running or stopped, on a node that may no longer
run it.

## 10. Rules that apply everywhere

- **Destructive operations need explicit confirmation first.** Deleting a
  deployment, asset, plain value, directory, or space is not something to do because
  it seemed implied. Ask, quote exactly what will be deleted, and wait.
- **Streaming endpoints are protobuf-only.** `/v1/global/event-stream` and
  `/v1/deployments/prepare-output` ignore `Accept: application/json`. Use the
  non-streaming endpoints above instead.
- **Enums are numbers** in JSON, not names.
- **Ids are per-kind.** Entity ids, `block_seq`, and a deployment's `version` are
  different number spaces; value references use the entity id and
  the value's `version`, never `block_seq`.

## 11. Endpoint reference

Everything on the public API, and what the builtin grant templates allow an
agent session to call. "operator" means the endpoint exists but is denied to
agents *by default*; on this cluster your session may or may not hold it —
the live API's answer is the truth. A `403` will not change on retry: ask.

**Reading**

| Endpoint | |
|---|---|
| `POST /v1/global/events` | yes |
| `POST /v1/deployments/history` `/versions` `/recently-deleted` | yes |
| `POST /v1/moves/preview` | yes |
| `GET /v1/assets/content` | yes |
| `POST /v1/repos/validate` | yes |
| `POST /v1/releases` | yes |
| `GET /v1/healthz`, `GET /v1/tls/ca.crt`, `GET /v1/auth/methods` | yes, no auth |
| `POST /v1/deployments/log-query` `/run-report` | operator (logs) |
| `POST /v1/metrics/query` `/latest` | operator (logs) |
| `POST /v1/metrics/nodes/query` `/latest` | yes, for the nodes you can see |
| `POST /v1/deployments/prepare-output` | operator (logs), protobuf stream |
| `POST /v1/global/event-stream` | protobuf stream |
| `POST /v1/global/exported-config`, `/v1/nodes/exposure` | operator (cluster) |

**Writing**

| Endpoint | |
|---|---|
| `POST /v1/assets/content` | yes |
| `POST /v1/secrets/generate` | yes |
| `POST /v1/secrets/reveal` `/move` | operator (secret values) |
| `POST /v1/secrets/unlock` | operator (cluster) |
| `POST /v1/nix-store/reset` | operator (cluster) |

`POST /v1/write` (section 4), by the entity a mutation names:

| Entity | |
|---|---|
| `deployment` create, update, delete | yes, a delete subject to deletion requirements; host-access deployments require additional permissions (section 3) |
| `asset`; `asset_directory` | yes |
| `plain_value`; `vault_directory` | yes |
| `space` update, delete | yes |
| `network_policy` | yes |
| `space` create | operator |
| `secret` delete | operator (secret values) |
| the value or the place of a `secret` (`operation_group_id` `10`, `11`), and its move to another space (`12`) | operator (secret values) |
| `space_domain_policy`, `node_access_policy` | operator (cluster) |
| `node` update (its name, its `software`, and status `4` or `6` to end or begin a drain) | operator (cluster) |
| `node` update of a node in status `1` (a request for enrolment): status `4` with its `operator.name`, `operator.enrolled_time` and `software` to accept it, status `2` to reject it | operator (cluster) |
| `node` update of a member to status `8`, its eviction, refused while a deployment is placed on the node (rule `10` names them); the primary finalises its instances in the same block | operator (cluster), `node:delete` |
| `node_invite` create (group `1`, with the SHA-256 of a secret you make as `token_hash`) and its revoke (group `13`, the invite as the tree holds it with `revoked_at`) | operator (cluster); the token is `n_<id>.<secret>` and the link also needs `GET /v1/node-invites/cluster-ca` |
| `authz_grant_template`, `authz_grant` | operator (cluster) |
| `service_account` create, update, delete; a deployment whose spec names one | operator (cluster); a deployment needs `run_as` on the account |
| `system_config` update | operator (cluster) |
| a move (`operation_group_id` `2`, `3`, `4`) | yes; needs delete on the entity, create in the destination and update on everything rewritten |

**Sessions**

| Endpoint | |
|---|---|
| `GET /v1/agent-sessions/instructions`, `POST /v1/agent-sessions/request-start` `/get-session` | yes, no auth |
| `POST /v1/agent-sessions/revoke` (your own session_id only) | yes |
| `GET /v1/auth/current/session` | yes, but see below |
| `POST /v1/agent-sessions/create`, the approval of a session (a write of `operation_group_id` `13`), and the create (`1`) and the revoke (`13`) of an `agent_session_invite` | human-only |
| `/v1/root-key/rotate`, `/v1/auth/passkey/register/*`, `/v1/user-sessions/*`, `/v1/account/*` | human-only |
| `/v1/user-invites/create`, `/v1/user-recoveries/create`, the revoke of an invite or a recovery (`operation_group_id` `13`) and the approval or the rejection of a user (`14`) | human-only, cluster admins |
| `/v1/root/admins/*`, `/v1/auth/password/login`, `/v1/auth/passkey/login/*`, `/v1/auth/link/info`, `/v1/auth/link/passkey/start`, `/v1/auth/invite/accept`, `/v1/auth/recovery/redeem` | browser sign-in and enrolment, not for agents |

`GET /v1/auth/current/session` returns the caller's own session — user id,
session id, expiry, **and the bearer token itself**, since the web UI uses it
to restore a stored session. The response contains your credential: never
print it verbatim.
