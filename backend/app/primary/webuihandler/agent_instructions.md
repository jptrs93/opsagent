# OpenDeploy API instructions

You are talking to OpenDeploy, a deployment orchestration platform. This
document is everything you need to read and change its state over HTTP.

Base URL for this server: `{{.BaseURL}}`

## 1. Get a session

You have no credential yet. Ask for one, show the operator the approval code,
and wait for them to approve it in their browser.

```sh
curl -sS -X POST '{{.BaseURL}}/v1/agent-sessions/request-start' \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"user_id": {{.UserID}}}'
```

The response is `{"session_id": "...", "approval_code": "K7M-4QP2", "status": 1,
"request_expires_at": "..."}`. If that user already has a request waiting,
the call is `409 agent_session_request_pending`: ask the operator to approve
or reject the earlier one first.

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
errors.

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
- **The cluster itself.** Node management, enrollment, cluster settings,
  access rules and grants, domain policies, node access policies, config
  export, Nix store resets, and OpenDeploy's own internal deployments all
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
access if they meant to.

Separately, anything that touches the operator's own credentials or sessions is
closed to agent tokens whatever their grants say, and answers
`403 delegation_not_permitted`: rotating the root key, inviting, approving,
rejecting and recovering users, passkey registration, `/v1/user-sessions/*`, and creating, approving, or
listing agent sessions. There is no grant that opens these, so do not ask for
one. The one you keep is `/v1/agent-sessions/revoke` for your own session_id.

## 4. Reading state

`POST /v1/global/events` with an empty body (`{}`) is the starting point. It
returns one message filtered to your access: `block_seq` (the cluster's
current block), `node_access` (below), `secrets_status` (section 8) and `frame`,
which holds `block_seq`, `snapshot` (`true`) and `changes`. Each entry in `changes`
is one leaf of the cluster's state:

```json
{"tree": 1, "path": [2, 2, 2, 24, 3, 8], "entity_type": 1, "entity_id": 24, "version": 8,
 "leaf": {"deployment": {
   "metadata": {"acceptance": {"block_seq": 3120, "write_seq": 2210, "time": 1756990000000},
                "authorship": {"author_kind": 1, "author": 3, "version": 8, "time": 1756990000000,
                               "session": {"value": {"user_session": 51}}},
                "created_time": 1756900000000},
   "deployment": {"id": 24, "name": "api", "space_id": 2, "spec": {...},
                  "scheduling": {"running": true, "dedicated_nodes": {"nodes": [1]}}}}}}
```

Read `entity_type`, `entity_id`, `version` and `leaf`. `tree` and `path` say
where the leaf sits and you do not need to interpret them. `leaf` carries
exactly one field, named after its kind, and under it `metadata` beside the
entity. The entity's own field is named after the kind (`deployment`,
`instance`, `node`, `secret`, `plain_value`, `asset`, `network_policy`,
`space`, `user`, `vault_directory`, `asset_directory`, `grant_template`,
`grant`, `system_config`, `nix_store_reset`, `space_domain_policy`,
`node_access_policy`), except `attempt` under `acme_attempt` and `session`
under `agent_session` and `user_session`. An observed status has no
`metadata`: `{"instance_status": {...}}` and `{"node_status": {...}}` hold the
status itself.

Skip an entry whose `leaf` is `{"id": …}`, `{"live_versions": …}` or
`{"hostname": …}`: they are the structure around the entities.

Entity types are numbers in JSON: 1 `deployment`, 2 `instance`, 3 `node`,
4 `secret`, 5 `plain_value`, 6 `asset`, 7 `network_policy`, 8 `space`, 9 `user`,
10 `vault_directory`, 11 `asset_directory`, 12 `authz_grant_template`,
13 `authz_grant`, 15 `system_config`,
16 `instance_status`, 17 `node_status`, 18 `agent_session`,
19 `user_session`, 20 `nix_store_reset`, 22 `space_domain_policy`,
23 `node_access_policy`, 27 `acme_issuance_attempt`. Empty arrays and zero
values may be omitted in JSON; treat missing fields as empty.

`metadata` holds what is stated about the write that produced the entity,
never the payload: `acceptance.block_seq` and `acceptance.time` (the block of
the write and its time in epoch ms), `authorship.author_kind` and
`authorship.author` (kind 1 is a user and `author` its id, kind 2 is a node,
the primary included, and `author` its node id, kind 3 is the root key),
`authorship.session` (for a user alone: `user_session` or `agent_session`
with the id of the session entity, so a write of an agent is a user's write
whose session is an agent session), `authorship.version` (the count of the
writes of the entity, 1 for its create; for a deployment it is the
deployment's version, and for a secret, a plain value or an asset it is not
the value version, which is the entry's `version`), and `created_time`. Use
`acceptance.block_seq` as the `expected_block_seq` of your next write to that
entity.

There is no incremental replay over JSON. To re-read later, call
`/v1/global/events` again and replace everything you hold with the new
snapshot. The write receipts in section 5 onward carry the same entries, so
you can patch your copy from a response without re-reading.
(`/v1/global/event-stream` does stream live blocks, but it is protobuf-only.)

**Deployments.** A deployment has one entry per version it still holds, with
the same `entity_id` and a different `version`. The current state is the entry
with the highest `version`. Older versions are included while an instance
still pins them. The delete of a deployment is its last version: an entry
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
a space (types 10 and 11), the grants that select your user (type 13) and your
own sessions (types 18 and 19) are in the snapshot. There is no list endpoint
for them.

**Nodes** are entity type 3: `id`, `status` (4 is a normal member),
`operator` (`name`, `roles`, `enrolled_time`), and
`reported` (`identifier`, `underlay_address`, `wg_public_key`,
`host_addresses`). Placement uses the node's `entity_id`, not the display
name. Which spaces a node may run is not on the node: the same message
carries `node_access`, `{"items": [{"node_id": 2, "run_deployment_spaces":
[1, 3]}]}`, with one item per node you can see listing the spaces you can
see that it may run. Place a deployment only on a node whose item lists the
deployment's space. Space `0` is never listed; every node runs it. Enrollment acceptance (operator-only) sends the `metadata.acceptance.block_seq` of the node
entry you reviewed as `expected_block_seq` (0 skips the check).

Per deployment:

- `POST /v1/deployments/history` `{"deployment_id": <id>}` returns `entries`,
  newest first, each holding either a `version` (a config write: `metadata`
  and the `deployment` as that write left it, or `metadata` alone for the
  delete) or an observed `status`, and `instances`, every instance the
  deployment had, oldest first.
- `POST /v1/deployments/versions` `{"deployment_id": <id>}` returns deployable
  git commits, release tags, or image tags for `target_version`, under the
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
  one, from what the log and its nodes still hold. Every other endpoint
  answers `404` for it, and it cannot be changed, started or restored. The
  spec of its last version can seed a separate deployment.

## 5. Deployments

### Creating

```sh
curl -sS -X POST '{{.BaseURL}}/v1/deployments/create' \
  -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"name": "api", "space_id": 2,
       "scheduling": {"running": false, "dedicated_nodes": {"nodes": [1]}},
       "spec": { ... }}'
```

`scheduling.dedicated_nodes.nodes` must name exactly one node, and the node
must allow the space. `name` is unique per (name, space, node) — a clash is
`409 duplicate_deployment`. Create it stopped, then deploy a version with
`version_only_update` below.

Write the `spec` by copying a working deployment's spec out of the snapshot
(or the last version of a deployment from `recently-deleted`) and editing it. It is a large
validated shape and inventing one field-by-field mostly produces `400`s. The
workload lives in `spec.workload.value.container` (`source`, `runtime`,
`version`, `upgrade_strategy`).

Before pointing a spec at a repo or image you have not used here before,
`POST /v1/repos/validate` checks it is reachable:

```json
{"source": {"nix_image_build": {"repo_url": "github.com/owner/repo", "selected_branch": "main",
                                "check_repo": true, "check_branch": true}}}
{"source": {"container_image": {"image": "ghcr.io/owner/app", "refresh_versions": true}}}
```

The response to create, and to every write below, is a **receipt**:

```json
{"block_seq": 3124, "snapshot": false,
 "changes": [{"tree": 1, "path": [2, 2, 2, 25], "entity_type": 1, "entity_id": 25, "removed": true},
             {"tree": 1, "path": [2, 2, 2, 25, 1], "entity_type": 1, "entity_id": 25, "leaf": {"id": 25}},
             {"tree": 1, "path": [2, 2, 2, 25, 2], "entity_type": 1, "entity_id": 25,
              "leaf": {"live_versions": {"values": [1]}}},
             {"tree": 1, "path": [2, 2, 2, 25, 3, 1], "entity_type": 1, "entity_id": 25, "version": 1,
              "leaf": {"deployment": {"metadata": {...}, "deployment": {...}}}}]}
```

A receipt is a frame like the snapshot's, with `snapshot` false. `changes`
holds the entity the endpoint wrote as it is after the write, in the same
entries as the snapshot: for a secret, a plain value or an asset, one entry
per version it holds, and for a deployment one entry per version and one per
instance. An entry with `removed` true says that
what you held at that `path`, and under it, is replaced by the entries that
follow. Read the new `version` and `metadata.acceptance.block_seq` from the entry
with the highest `version`, and replace your copy of the entity with the
receipt's entries. A receipt states the one entity the endpoint is about;
other entities the same write changed are in the next snapshot. A receipt
with no `changes` means the write was accepted and the entity is outside what
your session sees.

### Changing

`POST /v1/deployments/update` with `{"deployment_id": <id>, "expected_block_seq":
<the deployment's metadata.acceptance.block_seq as you last saw it>, "update": {...}}`
where `update` holds **exactly one** of the following fields, selecting what
kind of change it is. Zero or two of them is a `400`.

- `"version_only": {"target_version": "<id from /v1/deployments/versions>"}`
  — deploy that version and mark the workload running, leaving the rest of the
  spec untouched.
- `"running_only": {"desired_running": false}` — stop the workload,
  keeping the current version so a later `true` can reuse it.
- `"restart": {}` — restart the running workload without changing
  anything else.
- `"spec": {"spec": {...}}` — replace the configuration.

No kind changes the space. A deployment keeps its `space_id` for life, and a
spec update that carries another one is a `400`. To move a deployment, see
"Moving to another space".

**`spec` is a full replacement.** There is no merge and no partial update. Any
field you leave out is *dropped*, and the call still returns `200`. So always:

1. Take the deployment's current `spec` from the snapshot and note its
   `metadata.acceptance.block_seq`.
2. Modify that object in place.
3. Send the whole thing back as `update.spec` with `expected_block_seq` set to
   that block.

If the deployment changed after that block the call is rejected — that is the
concurrency check, and it means someone else changed the deployment while you
were working. Re-read and redo your change on top. `expected_block_seq: 0` skips
the check; do not use it for a spec update. Every kind of change bumps
`version`; an update that changes nothing returns a
receipt for the current state without writing.

After any change, poll `POST /v1/global/events` and read the deployment's
instances and their statuses until it settles. A `200` from `update` means the config was accepted, not that the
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
2. If `refusals` is empty, send the move with the two lists exactly as the
   preview returned them:
   `POST /v1/deployments/move` `{"deployment_id": 24, "expected_block_seq": <block_seq>,
   "space_id": 3, "referencing_deployments": [...],
   "referencing_network_policies": [...]}`. The move is refused when a list
   no longer matches; preview again.
3. The receipt holds the new entity. Its `entity_id` is the new id.
   Use it from then on; the old id is deleted.

A deployment must be stopped before it is moved. The new deployment is
stopped, at version 1, with the same definition, and it keeps the old
deployment's data volume. Every deployment that referenced the old one by an
`address` env var or a cross-deployment mount, and every network policy that
named it, is rewritten in the same write, and a rewritten deployment that is
running restarts. The move is refused when one of them could not reference the
new deployment: a referencing deployment must be in the destination space,
unless the destination is the global space. You need `delete` on the old
entity, `create` in the destination, and `update` on everything rewritten.

Secrets, plain values and assets move through their own `/move` endpoints
with a `space_id` (sections 6 to 8). The new entity holds the current value
alone, as `version` 1, and every pin of the old id is rewritten to it. A
deployment that pins an older version must be rolled to the current one first.

### Deleting

`POST /v1/deployments/delete` `{"deployment_id": <id>, "expected_block_seq":
<block_seq>}`. The workload must already be stopped, and nothing else may reference its
address. Ask the operator first (see section 10).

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
- `deployment_id: 0` with `target_node_id` searches that node's own OpenDeploy
  agent log instead of a workload's.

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

`POST /v1/metrics/query` returns one deployment's history on a time grid:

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

To update an existing asset, upload against its stable id:

```sh
curl -sS -X POST '{{.BaseURL}}/v1/assets/upload?asset_id=12' \
  -H "Authorization: Bearer $TOKEN" -H 'Accept: application/json' \
  --data-binary @nginx.conf
```

**Use `?asset_id=`, never `?key=`, for updates.** `?asset_id=` appends a new
version to that exact asset, which is almost always what you want. `?key=`
means "create a new asset" and fails with `400 asset_key_exists` if the key is
taken in that folder — unless you also pass `unique_key=true`, which suffixes it
(`nginx.conf1`) and hands you a *different* asset that no deployment is using.
Only create when the operator asked for a brand-new asset:

```
POST /v1/assets/upload?key=nginx.conf&space_id=2&directory_id=0
```

The upload response is a receipt; the highest `version` among its entries is
the new content version. Uploading bytes identical to the current version is a no-op
that returns the current state. Uploading does not change what deployments
serve; update the spec to pin that version (section 5).

Reading and organising:

- `GET /v1/assets/content?asset_id=12&version=3` — the bytes of one content version, addressed by the asset id and its `version`.
- `POST /v1/assets/rename` `{"asset_id": 12, "new_key": "nginx.conf"}`
- `POST /v1/assets/move` `{"asset_id": 12, "asset_directory_id": 3}`
  (omit `space_id` to keep the space; omit `asset_directory_id` for the
  space root). A `space_id` other than the asset's own makes a new asset in
  that space and deletes this one: add `referencing_deployments` from
  `/v1/moves/preview` and read the new id from the receipt (section 5,
  "Moving to another space"). The content is not uploaded again.
- `POST /v1/assets/delete` `{"asset_id": 12}` — destructive, see section 10.
- `/v1/asset-directories/create` `{"space_id": 2, "parent_id": 0, "key": "nginx"}`,
  plus `/move`, `/rename`, `/delete`. A directory must be empty to delete;
  contents are never cascaded.

## 7. Plain values

A plain value has a stable `id`, with `fs.key`, `fs.directory_id`, `space_id`,
and plaintext `value`, one snapshot entry per `version`. Create and
set return a receipt whose `entity_id` and highest `version` env refs pin.
Plain values and secrets share one folder tree per space (`vault_directory`
entities, root = directory `0`). Names are unique per folder.

- `POST /v1/plain-values/create` `{"key": "log-level", "value": "debug", "space_id": 2}` (add `vault_directory_id` to create inside a folder)
- `POST /v1/plain-values/set` — appends the next version of an existing plain value.
  Setting the current value again is a no-op: the current state is returned
  and no version is created.

```json
{"plain_value_id": 7, "value": "info",
 "update_referencing_deployments": true,
 "referencing_deployments": [{"deployment_id": 3, "expected_block_seq": 120}]}
```

`update_referencing_deployments` re-pins the deployments that use this plain value
to the new version atomically. When you set it you must list **every**
deployment currently referencing the plain value with its **current**
`metadata.acceptance.block_seq`; anything missing, extra, or stale is
`409 referencing_deployments_changed` — re-read and retry. Leave both fields
out to append a version without touching any deployment, then update specs
yourself.

- `POST /v1/plain-values/rename` `{"plain_value_id": 7, "new_key": "log-level"}`
- `POST /v1/plain-values/move` `{"plain_value_id": 7, "vault_directory_id": 3}`
  (same `space_id` rule as assets: another space makes a new plain value
  there and deletes this one)
- `POST /v1/plain-values/delete` `{"plain_value_id": 7}` — destructive, see section 10.
- `/v1/vault-directories/create` `{"space_id": 2, "key": "app"}` (add `parent_id` to nest),
  plus `/move`, `/rename`, `/delete` (must be empty).

**Plain values are not secrets.** Their values are stored in plaintext and are
returned in the snapshot. Never put a credential in one — use section 8.

## 8. Secrets

**The default posture: you can create a secret but not read one.** Secret
metadata is visible to you as `secret` entities (name, folder, value versions
— never plaintext). Everything that would expose or destroy a value is denied
by default: `/v1/secrets/reveal`, `/v1/secrets/set`, `/v1/secrets/create`
(which carries a plaintext value), `/v1/secrets/rename`, `/v1/secrets/move`,
and `/v1/secrets/delete` return `403` unless the administrator has granted
them to you. When they are denied, ask the operator to do those in the
browser.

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
{"block_seq": 3125, "snapshot": false,
 "changes": [{"tree": 1, "path": [2, 2, 3, 30], "entity_type": 4, "entity_id": 30, "removed": true},
             {"tree": 1, "path": [2, 2, 3, 30, 1], "entity_type": 4, "entity_id": 30, "leaf": {"id": 30}},
             {"tree": 1, "path": [2, 2, 3, 30, 2, 1], "entity_type": 4, "entity_id": 30, "version": 1,
              "leaf": {"secret": {
                "metadata": {"acceptance": {"block_seq": 3125, "write_seq": 2214, "time": 1756990000000},
                             "authorship": {"author_kind": 1, "author": 3, "version": 1, "time": 1756990000000,
                                            "session": {"value": {"agent_session": 44}}},
                             "created_time": 1756990000000},
                "secret": {"id": 30, "fs": {"key": "postgres-password"}, "space_id": 2}}}}]}
```

`entity_id` is the stable identity. Pin it with its `version`:

```json
"env_vars": {"POSTGRES_PASSWORD": {"value": {"secret": {"secret": {"secret_id": 30, "version": 1}}}}}
```

and send it through `/v1/deployments/update` as in section 5. The workload
receives the value at spawn time; you never handle it.

- **`length`** defaults to 32 and must be 16–4096. Out of range is a `400`, not
  a clamp.
- **`include_symbols`** defaults to false. Leave it that way unless the operator
  asks otherwise — without `reveal` you cannot read the value back to debug a
  quoting problem in a shell or connection string.
- **The name must be new.** An existing name in that space root is
  `400 secret_name_exists`. `generate` cannot rotate a secret, only create one;
  rotating means `/v1/secrets/set`, so unless you hold that, ask the operator
  to rotate.
- Generated secrets land in the space root. Names are unique per folder, not
  globally.
- `password` is one specification among future others. Send exactly one.

`secrets_status` in the answer of `/v1/global/events` reports whether the
store is unlocked. If `unlocked` is false, every secret operation fails until the operator unlocks
it — that is not something you can fix.

## 9. Spaces

Spaces are entity type 8 in the snapshot (`id`, `name`). You can rename one
(`/v1/spaces/update` `{"id": 2, "name": "staging"}`) and delete one
(`/v1/spaces/delete` `{"id": 2}`), but by default **not create one** —
`/v1/spaces/create` is `403` under the builtin rules. Deleting a space is the
most destructive call in this API; treat it as section 10 and expect to be
told no.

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
same space is rejected as redundant. Create and update return receipts.
`/update` takes the policy's `id`, its `metadata.acceptance.block_seq` as `expected_block_seq`
(a stale value is `409 network_policy_version_conflict`), plus the same
fields; `/delete` takes `{"id": <id>}` and is destructive (section 10).

### Domain policies

Which space may publish which ingress hostname is decided by the cluster's
domain policies, entity type 22. They are cluster-level and human-only by
default: your snapshot normally holds none, and the write routes are `403`.
What you will meet is the refusal. A deployment create, spec update, or move
to another space whose `networking.ingress` names a hostname its space is not allowed is
`403 ingress_domain_not_allowed`, and the message names the hostname and the
deny that refused it, or says that no policy allows it. Choose a hostname the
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

`/v1/space-domain-policies/create` takes `name`, `disabled`, and `rule`;
`/update` takes the policy's `id`, its `metadata.acceptance.block_seq` as `expected_block_seq`
(a stale value is `409 space_domain_policy_version_conflict`), and the same
three fields as a full replacement; `/delete` takes `{"id": <id>}`. Any of
them is refused with `409 space_domain_policy_routes_in_use` when the change
would leave a hostname some deployment already publishes without permission;
the message lists them. A cluster starts with one policy,
`default_ingress_domains`, which allows every space every hostname.

### Node access policies

Which node may run which space's deployments is decided by the cluster's
node access policies, entity type 23. They are cluster-level and human-only
by default: your snapshot normally holds none, and the write routes are
`403` or `404`. What you read is their outcome, `node_access` (section 4),
and what you may meet is the refusal. A deployment create, or a move to
another space, on a node that may not run the space is
`409 node_space_not_allowed`, and the message names the node, the space, and
the deny that refused it, or says that no policy allows it. Choose a node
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
refused. Space `0` is allowed before any policy is read.

A cluster holds two built-ins: `system_everywhere` (`builtin` 1, every node
runs space `0`, always enabled) and `all_spaces_everywhere` (`builtin` 2,
every node runs every space, may be disabled). Neither can be edited or
deleted.

`/v1/node-access-policies/create` takes `name`, `disabled`, `nodes`, and
`rule`; `/update` takes the policy's `id`, its `metadata.acceptance.block_seq` as
`expected_block_seq` (a stale value is `409 node_access_policy_version_conflict`),
and the same four fields as a full replacement; `/delete` takes
`{"id": <id>}`. Any of them is refused with
`409 node_access_policy_placements_in_use` when the change would leave a
deployment, running or stopped, on a node that may no longer run it; the
message lists them.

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
| `POST /v1/deployments/create`, `POST /v1/deployments/update` | yes; host-access deployments require additional permissions (section 3) |
| `POST /v1/deployments/delete` | yes, subject to deletion requirements |
| `POST /v1/deployments/move` | yes; needs delete on the deployment and create in the destination |
| `POST /v1/assets/upload` `/rename` `/move` `/delete` | yes |
| `POST /v1/asset-directories/create` `/move` `/rename` `/delete` | yes |
| `POST /v1/plain-values/create` `/set` `/rename` `/move` `/delete` | yes |
| `POST /v1/vault-directories/create` `/move` `/rename` `/delete` | yes |
| `POST /v1/secrets/generate` | yes |
| `POST /v1/spaces/update` `/delete` | yes |
| `POST /v1/network-policies/create` `/update` `/delete` | yes |
| `POST /v1/space-domain-policies/create` `/update` `/delete` | operator (cluster) |
| `POST /v1/spaces/create` | operator |
| `POST /v1/secrets/create` `/set` `/reveal` `/rename` `/move` `/delete` | operator (secret values) |
| `POST /v1/secrets/unlock` | operator (cluster) |
| `POST /v1/nodes/rename` `/drain` `/evict`, `/v1/nodes/enrollments/*` | operator (cluster) |
| `POST /v1/node-access-policies/create` `/update` `/delete` | operator (cluster) |
| `POST /v1/cluster-settings/update`, `/v1/nix-store/reset` | operator (cluster) |
| `POST /v1/access/grant-templates/*` `/grants/create` `/grants/update` `/grants/delete` | operator (cluster) |

**Sessions**

| Endpoint | |
|---|---|
| `GET /v1/agent-sessions/instructions`, `POST /v1/agent-sessions/request-start` `/get-session` | yes, no auth |
| `POST /v1/agent-sessions/revoke` (your own session_id only) | yes |
| `GET /v1/auth/current/session` | yes, but see below |
| `POST /v1/agent-sessions/approve` `/create` | human-only |
| `/v1/root-key/rotate`, `/v1/auth/passkey/register/*`, `/v1/user-sessions/*`, `/v1/account/*` | human-only |
| `/v1/user-invites/*`, `/v1/user-recoveries/*`, `/v1/users/approve` `/reject` | human-only, cluster admins |
| `/v1/root/admins/*`, `/v1/auth/password/login`, `/v1/auth/passkey/login/*`, `/v1/auth/link/info`, `/v1/auth/invite/accept`, `/v1/auth/recovery/redeem` | browser sign-in and enrolment, not for agents |

`GET /v1/auth/current/session` returns the caller's own session — user id,
session id, expiry, **and the bearer token itself**, since the web UI uses it
to restore a stored session. The response contains your credential: never
print it verbatim.
