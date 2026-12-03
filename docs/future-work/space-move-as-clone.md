# Fixed space and a space move as a clone

The plan that gave every entity one space for its whole life. It was built
on 2026-11-30. The note is kept for the reasoning, the departures from the
plan and the open questions. A move to another
space stays an operation for the user. It creates a clone in the destination
under a new id, rewrites the references to the old object, and deletes the old
object, in one write. A deployment's volume gets a name of its own so the
clone keeps the data.

## Status

The plan is built. See [What was built](#what-was-built) for where the code
is and where it departs from the plan. The rest of the note is the plan as
it was written on 2026-11-30, from a discussion and a reading of the code on
that day. Its sections on the code describe the code before the change. The
standing column records what was agreed before the work, and a point marked
proposed was built as proposed without a further discussion.

| Topic | Section | Standing |
|---|---|---|
| Every entity keeps one space for life | [Fixed space](#fixed-space) | Agreed |
| A move is a clone and a delete in one write | [The move](#the-move) | Agreed |
| The clone does not record its origin in state. The user is warned that old history, logs and metrics stay on the deleted object | [What is not carried](#what-is-not-carried) | Agreed |
| The clone starts at version 1 with the current value. A move is refused while anything pins an older version | [Version pins](#version-pins) | Agreed |
| Grants that name the old object are not carried to the clone | [What is not carried](#what-is-not-carried) | Agreed |
| `Deployment.volume_id`, optional, fixed, at the root of `Deployment` | [The volume](#the-volume) | Agreed |
| A created deployment keeps the path named by its own id. A client does not choose a volume key | [The volume](#the-volume) | Agreed |
| The rules of `volume_id` are checked in code. The data model states no law for them | [The volume](#the-volume) | Agreed |
| `volume_id` in a payload is stated by the author and is inside the author's signature. The primary checks it and does not set it | [Who writes the payload](#who-writes-the-payload) | Agreed. The wider rule, that the primary adds no field to a payload, was replaced on 2026-11-30 |
| A `Clone` mutation beside `Create`, used for every kind that can be moved | [The clone mutation](#the-clone-mutation) | Raised by the user. Agreed for every kind on 2026-11-30 |
| The clone names its source in `source_id` | [Why the source is named](#why-the-source-is-named) | Proposed. The user asked whether it is needed and saw little harm in it |
| The delete of the source is in the same write, on the same node, and a `Create` leaves `volume_id` absent | [The clone mutation](#the-clone-mutation) | Proposed; not confirmed |
| A deployment is moved only when it is stopped | [Preconditions](#preconditions) | Follows from the delete rule in force. Not discussed as a separate point |
| A move needs `delete` on the old object, `create` in the destination and `update` on every rewritten referrer | [Permissions](#permissions) | Agreed |
| A deleted deployment stays reachable: a list for each space, and its history, logs and metrics | [Deleted deployments stay reachable](#deleted-deployments-stay-reachable) | Proposed. The warning depends on it |
| A one-time conversion rewrites history so each object has only its current space | [Conversion to format 4](#conversion-to-format-4) | Accepted by the user |
| The conversion rewrites history and does not make it satisfy the rules of its time | [History the rewrite makes inconsistent](#history-the-rewrite-makes-inconsistent) | Agreed. What happens when a rebuild fails on a key collision is proposed |
| The order of the work | [Implementation plan](#implementation-plan) | Proposed |

The earlier statement of the rule is in
[entity-state-trees.md](entity-state-trees.md#an-entity-belongs-to-one-space-for-life).
This note replaces its open point on the origin of a clone.

## What was built

| Phase | Where | Described in |
|---|---|---|
| 1. The volume id | `Deployment.volume_id`, `Deployment.ResolvedVolumeID()`, the `live` leaf as pairs, cluster protocol 17 | [engine.md](../engineering/engine.md), [node-projection-tree.md](node-projection-tree.md) |
| 2. Deleted deployments | `webuihandler/deployments.go` (`readableDeployment`), the paged list, the read-only view in the Web UI | [deployments.md](../product/deployments.md#deleted-deployments), [api.md](../engineering/api.md) |
| 3. The clone mutation | Built as `CoreMutation.clone` with `write_event_mutations.source_id`. Since 2026-12-02 it is the kind `MUTATION_KIND_CLONE` of a `Mutation`, with the source in `MutationHeader.source_id` and in the `source_id` column of the mutation tables of the log. `pq.CloneMutation` builds it | [api.md](../engineering/api.md#clone) |
| 4. The move | `webuihandler/moves.go`, `domain/deployments/move.go`, `domain/values/move.go`, the rewriter in `domain/values/references.go`, `authz.GrantsNamingEntity` | [api.md](../engineering/api.md#space-moves) |
| 5. The true move removed | The update kind `assigned_space`, `Manager.MoveSpace`, `MovePlainValueSpace`, `MoveAssetSpace`, the fold's space change, the browser stream's reset cases | |
| 6. Format 4 | `pq/convert_format4.go`, removed on 2026-12-02. `Instance.space_id` is removed | [api.md](../engineering/api.md) |

Departures from the plan and points the plan left open. None of them was
discussed before it was built.

| Point | What was built |
|---|---|
| Phase 0 | One of the two real databases was measured. 2 deployments and 6 secrets had changed space, all in directories, so none can collide. The other database was not measured |
| The move API | `POST /v1/deployments/move` with the list of referencing deployments and of referencing network policies. `POST /v1/moves/preview` answers the referrers, the refusals and the grants that are not carried, by running the move and rolling it back |
| Refusal codes | A move endpoint answers a refusal with a status and a message. The code of a refusal is readable from the preview alone |
| The stop rule | A deployment move is refused while an instance has not reported `STOPPED`. A delete allows a disconnected node; a move does not, because the clone takes the volume |
| A referrer's permission | `update` on a rewritten deployment includes the host permissions of its saved spec |
| A referrer that no longer validates | A rewritten deployment whose saved spec is refused as an update today stops the move |
| `update_referencing_deployments` | Unchanged. It rewrites env pins alone and checks no permission on each deployment. A move rewrites every reference kind |
| The reference lock | The plan lists a reference lock for removal. The code held none |
| The conversion's check | Step 6 compares the identity and key tables column for column, and every snapshot entry. A comparison of every table was not possible: a rebuild fills setting defaults an older build did not write |
| The copy | `<db>.pre-format-4` from an earlier attempt is replaced. The format 3 conversion keeps an existing copy |
| A second way the conversion stops | Two versions of a deployment that differ only in the space of an Address reference become equal, and later spec versions would be numbered one lower. The check stops on it. No accepted history has this shape, because a move was refused while an Address reference named the deployment |
| The clone's payload | A move request names the object and the destination. The primary builds the payload of the clone, `volume_id` included. A client that signs the clone would send it |
| The deleted list | Paged by `offset` with a `total`. `DeploymentHistory` carries the instances the deployment had |
| Deleted deployments, not built | A log query reads one node. `/v1/metrics/latest`, `/v1/deployments/get` and the prepare output answer for a live deployment alone. The archive is not read |

## Problem

An object can change space today. Four kinds can: a deployment, a secret, a
plain value and an asset. A directory cannot.

### What a move is today

| Kind | Operation | Code |
|---|---|---|
| Deployment | The `assigned_space` kind of `POST /v1/deployments/update`. The id is kept and the version goes up by one | `webuihandler/deployments.go:79`, `domain/deployments/write.go:87`, `validate_layers.go:229` |
| Secret | `POST /v1/secrets/move` with a `space_id`. One event changes the space of the identity | `webuihandler/secrets.go:215`, `secrets.Manager.MoveSpace` |
| Plain value | The plain value move with a `space_id` | `webuihandler/plain_values.go:109`, `values.MovePlainValueSpace` |
| Asset | `POST /v1/assets/move` with a `space_id` | `webuihandler/assets.go:209`, `assets.MoveAssetSpace` |

### What the code holds because a space can change

| Area | What exists for a move |
|---|---|
| Deployment validation | A second branch that repeats the create checks against the destination, and a refusal while an Address reference names the deployment |
| Instances | `Instance.space_id`, a copy of the space for each instance. One line reads it (`storage/secondarydb/state/cache.go:120`). Addresses, DNS names and issued TLS read the space of the pinned deployment version |
| Projection fold | The old space of a deployment remembered for DNS, routes counted for each deployment and space, and a full refresh of rules and the ingress plan on a space change (`lib/projection/fold.go:493`, `fold.go:813`) |
| Values and assets | Three move functions, each with a locality check from the referee's side under a reference lock, and a fix of the secret cache |
| Browser stream | A map from id to space for each kind on each connection, a reset of the stream on a space change, and a delete sent before the update (`webuihandler/visibility.go:165`) |
| History | Versions of one object under different spaces. The permission that governs an old version is unclear |

The scheduler holds nothing for a move. It replaces a placement when the
deployment version changes, and a move raises the version
(`scheduler/scheduler.go:214`). `docs/product/deployments.md` still describes
a comparison of space values. That text is out of date.

### What a move already changes at runtime

The address, the DNS name and the TLS identity of a workload derive from its
space. A move replaces the placement and breaks connections. The id is what
survives, with the history, the volume, the logs and the references that name
it.

## Design

### Fixed space

The space of a deployment, a secret, a plain value and an asset is set at
create and never changes. A directory already has this rule.

| Consequence | Detail |
|---|---|
| A path, an address and a reference never change after create | The projection fold and a state tree place an entity from fields that are fixed |
| A reference may carry the space | `AddressEnv` already holds `deployment_id` and `space_id`. The value stays true |
| Locality is checked once | The rule that a deployment pins values of its own space or the global space is checked when the deployment is written. No move re-checks it from the other side |
| Every version of an object is under one space | The permission on an old version is the permission on the object |

### The move

A move is one server operation for each kind. It runs in one commit.

1. It creates a clone in the destination space with a new id.
2. It rewrites the references to the old object so they name the clone.
3. It deletes the old object.

Each part is validated as the ordinary operation it is: a create in the
destination, an update of each referrer, a delete in the source. The commit
is refused as a whole when one part is refused.

#### Preconditions

| Kind | Precondition |
|---|---|
| Deployment | Stopped, with no live instance. A delete requires this today (`canDeleteDeployment`, `domain/deployments/validate.go:47`) |
| Deployment | Everything a create in the destination checks: the name is free on the node, the node may run the space, the references are local, the ingress hostnames are allowed, the host permissions hold |
| Deployment | Space 0 is excluded in both directions, as today |
| Secret | The store is unlocked. The clone is sealed again because the AAD binds the secret id |
| Secret | Not a reserved `opendeploy.*` secret, as today |
| Secret, plain value, asset | The key is free in the destination directory |
| Secret, plain value, asset | Every live pin is on the current version. See [Version pins](#version-pins) |

A stopped deployment has no container on its volume and holds no host port.
The clone therefore needs no handover in the scheduler or on the node.

#### References that are rewritten

| Referrer | Reference | Rewrite |
|---|---|---|
| A deployment | `SecretEnv`, ingress `cert_source.secret` | The secret id, and the version to 1 |
| A deployment | `PlainValueEnv` | The plain value id, and the version to 1 |
| A deployment | `AssetEnv`, an asset mount | The asset id, and the version to 1 |
| A deployment | `AddressEnv` | The deployment id and the space id |
| A deployment | A cross-deployment mount | The deployment id |
| A network policy | A deployment peer | The deployment id |

A rewritten deployment gets a new version and a new spec version. A running
referrer is replaced through its upgrade strategy.

The rewritten referrers are then validated as any update is. A move is refused
when a referrer would break a rule after it. Two rules decide most cases.

- A deployment pins a value of its own space or of the global space. A
  referenced value therefore moves only into the global space, or out of it
  into the one space that holds every referrer.
- A cross-deployment mount names a source in the same space or the global
  space.

A cluster setting pins a value of the global space. A value that a setting
names cannot leave the global space, as today. No setting is rewritten.

The request lists the referrers with the sequence the caller saw for each, as
`update_referencing_deployments` does today
(`values.SetVersionedValueWithDeploymentUpdates`). The move is refused when
the list does not match the references the primary derives. The dialog shows
the same list before the user confirms.

#### Version pins

The clone starts at version 1 and holds the current value alone. A reference
that pins an older version cannot be rewritten without a change of value. The
move is refused while a live deployment pins a version that is not the
current one. The refusal lists the deployments. The user rolls them to the
current version and repeats the move.

An asset clone points at the storage key of the current version. No content
is copied. The content is kept because a row still names its key
(`SweepUnreferencedStoreRows` in `domain/assets/reconcile.go`).

#### Permissions

Agreed on 2026-11-30.

| Part | Permission |
|---|---|
| The delete | `delete` on the old object. A move needs `update` today |
| The create | `create` in the destination, with the host permissions the spec needs there, as today |
| Each rewritten deployment or policy | `update` on it. A move with a referrer the caller may not update is refused, with the list |

The pin rewrite of `update_referencing_deployments` checks no permission on
the deployments it rewrites. This plan does not change that operation.

#### What is not carried

| Item | What happens |
|---|---|
| The id | The clone has a new id. The old id is never given again |
| Versions and history | The clone starts at version 1. The old object stays as a deleted object in the old space with its history |
| Logs, metrics, chunk records | They stay under the old deployment id |
| Grants that name the old object | They are not carried. They stay and name an id that no longer exists, which is what a delete leaves today. The dialog lists them |
| The origin | The state of the clone does not name the old object. The `Clone` mutation in the log does. See [The clone mutation](#the-clone-mutation) |
| The issued TLS files | The clone is issued a new identity for its space |
| Asset files held on a node | A node holds asset content by asset id and version. It fetches the clone's content again |

The dialog states this before the move. Its text says that the move creates a
new object in the destination, that the volume moves with it, and that the
history, logs and metrics of the old object are read on the deleted object in
the old space.

### The volume

A node names a volume directory by the deployment id today:
`<volumes>/<deployment id>/default`. A delete removes the directory. A clone
has a new id, so the volume needs a name that survives the move.

`Deployment.volume_id` is that name.

| Rule | Statement |
|---|---|
| Place | At the root of `Deployment`, beside `id`, `space_id` and `scheduling`. Not inside `default_volume`, which is part of the spec a client replaces whole and a fork copies |
| Absent | The volume is named by the deployment's own id. Every deployment made by a create is in this state. No existing deployment and no directory changes |
| Present | The volume is named by this number. It is the id of the deployment that first held the volume |
| Fixed | It never changes after the object is written |
| Create | A create with a `volume_id` is refused |
| Clone | The value must equal the resolved volume of the source: its `volume_id`, or its id when it has none. The source is deleted in the same write and is placed on the same node |
| One holder | No two live deployments resolve to one volume. The clone rule keeps this true. It is asserted in code as a backstop |

The resolved volume is one function, `Deployment.VolumeID()`. Every reader
uses it.

```
type Deployment@1 root {
    id@1: u64 [key]
    name@2: string [min_length = 1]
    space_id@3: Space.id [mutable = false]
    spec@4: type DeploymentSpec { ... }
    scheduling@5: type Scheduling { ... }
    // absent: the volume is named by this deployment's id
    volume_id@6: ?u64 [mutable = false]
}
```

This form passed `e2e check` on a copy of `datamodel/` on 2026-11-30.

A client-chosen random key was considered and not chosen. See
[Options set aside](#options-set-aside).

#### On a node

| Reader | Today | Change |
|---|---|---|
| The runner's default volume | `defaultVolumeHostDir(deployment id)` (`lib/engine/runner/container.go:1695`) | The resolved volume of the deployment's config |
| A cross-deployment mount | The source's id names the directory. The node holds no config of a stopped source | The node resolves the source through the `live` leaf, which carries the volume of each live deployment |
| `runner.VolumeSweeper` | Keeps a directory whose name is a live deployment id or the id of a deployment with an instance on the node | Keeps a directory whose name is the resolved volume of one of those |
| The volume usage walk | The directory name is the deployment id of the reading (`lib/metrics/volume.go`) | The reading is given to the live deployment that holds the volume |

The `live` leaf of a node's branch of the projection tree changes from a list
of ids to a list of pairs.

```
live@5: leaf []type LiveDeployment {
    deployment_id@1: core.Deployment.id
    volume_id@2: u64
}
```

`volume_id` is the resolved value here and is always present. The move
deletes the source and creates the clone in one commit. The leaf goes from
the old pair to the new pair in one frame, and the volume is in both. The
sweeper never sees the volume without a holder, and the node is told nothing
else.

### The clone mutation

A replay of the log must be able to check that a deployment took a volume
rightfully. A `Create` cannot show this. The `Clone` mutation names its
source.

```
change@2: type Create@1 { ... } | type Update@2 { ... } | type Delete@3 { ... }
    | type Append@4 { ... } | type Clone@5 {
        entity_id@1: u64
        // the entity it is made from; the same write deletes it
        source_id@2: u64
        payload@3: bytes
    }
```

The sketch is the proposal of 2026-11-30. `Append` was a kind of the model
until 2026-12-02 and is dropped, with its number 4 reserved. In the built
`Mutation` the kind and the source are fields of the header (see
[In the code today](#in-the-code-today)).

| Mutation | What a replay checks for a deployment |
|---|---|
| `Create` | `volume_id` is absent |
| `Update` | `volume_id` and `space_id` are unchanged |
| `Clone` | The source is live before the write. The same write deletes it. The node is the same. `volume_id` equals the resolved volume of the source |

The move of every kind that can be moved writes a `Clone`: a deployment, a
secret, a plain value and an asset. This was agreed on 2026-11-30.

Two points are proposed and not confirmed.

- The delete is in the same write, not only the same block. A block holds the
  writes of many authors. A write is what one author signs.
- Every fold treats a clone as a create. `source_id` is in the mutation and
  not in the entity, so the state of the clone does not name its origin.

#### Why the source is named

Proposed. For a deployment the source can be found without `source_id`: it is
the one live deployment that holds the volume the clone names. `volume_id`
itself is not the link. It names the first holder of the volume, and after a
second move the source is a different deployment.

`source_id` is kept for three reasons.

| Reason | Detail |
|---|---|
| An asset has no field that finds its source | An asset clone takes existing content by its storage key with no upload. Content is shared: `asset_store` holds one row for each SHA-256, so two assets with the same content name one key. The key does not identify the source. With `source_id` the check is direct: the key and hash of the clone equal those of the source's current version |
| One rule for every kind | What a clone takes over is checked against its source: a volume for a deployment, content for an asset. A secret and a plain value take nothing over today |
| It marks a clone in the stored log | A row with `op = CREATE` and a source decodes as a clone. Without it a clone needs a value of its own in `op` |

The cost is one number in the mutation. It is not in the entity and is not
sent to a browser.

#### In the code today

This is the code as it was when the plan was written. Since 2026-12-02 the
type is `Mutation`: a header and a body with the kind as an enum in the
header, and a clone is the kind `MUTATION_KIND_CLONE` with `source_id` in the
header (see [Mutation](../engineering/api.md#mutation)). `CoreMutation`, the
`op` column and `write_event_mutations` are gone. The log holds a mutation
table for each stream, with a `kind` and a `source_id` column.

`CoreMutation` is a oneof of `create`, `update` and `delete`. `Kind()` maps
it to an `AuthzVerb`, and the verb is stored in `write_event_mutations.op`.
Proposed:

| Part | Change |
|---|---|
| `CoreMutation` | A fourth alternative, `clone`, with the fields of a create and `source_id` |
| `Kind()` | Returns `CREATE` for a clone. No verb is added. A new accessor returns the source |
| `write_event_mutations` | A nullable `source_id` column. A row with `op = CREATE` and a source decodes as a clone |
| The browser stream | A clone is sent as a create. The source id is dropped |

Three places need a change and do not fail loudly without one.

- `decodeWriteEventMutation` and `Kind()` treat an unknown value as an update.
- `browserMutation` (`webuihandler/visibility.go:414`) passes a mutation that
  is not a create or an update through without the strip of `browserEntity`.
- `applyEvent` in `frontend/src/state/tree.js` skips an unknown kind, and
  `written()` reads `create` or `update` alone.

### Who writes the payload

`volume_id` in a logged payload is what the author stated. The primary checks
it and does not set it.

This section first stated a wider rule: the logged payload is the payload the
client sent, and the primary adds no field. It was replaced on 2026-11-30.
The author's signature is over the canonical encoding of the entity under
prune rules, so the primary can set a field that a prune rule names (see
[What the author signs](event-log-storage.md#what-the-author-signs)). The id
of a create is such a field. `volume_id` is not: it is inside the signature.

| Mutation | `volume_id` the client sends |
|---|---|
| `Create` | Absent |
| `Clone` | The resolved volume of the source, which the client can read |

The value is determined by the source in both cases. Neither the client nor
the primary has a choice. The value is stated in the payload and not derived
by the fold, because a node receives the payload and mounts the volume.

Once mutations are signed
([user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md)),
the signature covers `volume_id`. Two gaps remain and are outside this plan.

- "Absent means the deployment's own id" is as strong as the binding of the
  id to the signature. The primary assigns the id of a create, and the id is
  left out of the signed input at version 1. An id that the client takes
  before it signs was the fix that note names. It was set aside on
  2026-11-30, so the gap stays for version 1. From version 2 the id is inside
  the signature.
- A primary that colludes with a user can accept a clone without the delete
  of its source. A node refuses it only if it sees the signed delete and
  checks the author's right. That belongs with the acceptance rule.

Fixed space removes one gap that note lists: a node no longer evaluates a
writer's grants against the space-move history of a secret.

### Deleted deployments stay reachable

The warning sends the user to the deleted object for old history, logs and
metrics. Today it cannot be opened.

| Today | Detail |
|---|---|
| What a delete keeps | The id, the config history, the status history, the logs and the chunk records |
| The list | `/v1/deployments/recently-deleted` returns 25 by default and 200 at most, for all spaces. The UI uses it to seed a fork |
| Reading one | `/v1/deployments/history`, `log-query`, `/v1/metrics/query`, `run-report` and `versions` resolve the deployment from the live rows. A deleted deployment answers not found (`findConfigByID`, `webuihandler/deployments.go:480`) |

Proposed:

- A list of the deleted deployments of a space, in pages.
- The read endpoints above resolve a deleted deployment from its last logged
  record. The access check uses the space of that record. The space is fixed,
  so the check is the same for every version.
- A view of a deleted deployment in the UI with its history, logs and
  metrics, reached from that list.

Logs on a node are kept 30 days. Older logs are in the archive, which is not
read yet ([chunk-archive.md](../engineering/chunk-archive.md)).

A secret, a plain value and an asset need no such view. A delete removes
their versions, and the log keeps the rest.

## Options set aside

| Option | Why not |
|---|---|
| A move that rewrites the space of every historic version each time | A rewrite of the log on every move conflicts with a log that is never rebuilt and with signed writes. Without a log rewrite it is the space held once for each entity, which is what values do today, and the costs in [Problem](#problem) stay. History written under one space becomes readable under another |
| A field on the clone that names the old object | A reference across spaces to a deleted object. It shows a viewer of the destination an id in a space it may not see |
| A pointer on the delete that names the clone | The same in the other direction, and a delete gains a payload |
| The worker is told to adopt the volume of another deployment | An instruction that must be ordered against the sweeper and survive a crash during the rename |
| A random volume key chosen by the client at create | Uniqueness must cover every key ever used, or a new deployment takes the directory of a deleted one before the sweep. That needs a set of used keys kept for ever. The id counter gives the same guarantee with one number. The field is optional, so a client key can be allowed later |
| `volume_id` inside `default_volume` | The spec is replaced whole by a client and copied whole by a fork. The primary would carry the field on every update and strip it on every fork. It is identity and not mount config |
| A volume as an entity of its own | It would belong to a space for life and need the same clone |

## Implementation plan

The plan assumes every node of a cluster runs the latest release. Phases 1
and 2 change no behaviour a user sees and can ship first. Phases 3 to 6 ship
in one release.

### Phase 0. Measure the real databases

On copies of the two real databases, count the objects that changed space and
find the ones whose rewritten history would collide. See
[History the rewrite makes inconsistent](#history-the-rewrite-makes-inconsistent).
The result decides whether phase 6 needs a fallback.

### Phase 1. The volume id

| Part | Change |
|---|---|
| Model | `Deployment.volume_id` in `api-contract/model/deployments.proto` and `datamodel/core/deployment.dm`. `VolumeID()` in `apigen/model_ext.go` |
| Primary | A create and an update with a `volume_id` are refused. Nothing sets it yet |
| Projection tree | `NodeDeployments` carries pairs. `refreshLive` (`lib/projection/fold.go:926`), `projection.Live` (`assemble.go:208`), the leaf in `datamodel/state_trees/node_projection_tree.dm` |
| Sweeper | `SetLive` takes pairs. `placed()` uses the resolved volume of each instance's config (`runner/volume_sweep.go`) |
| Runner | `containerMounts` uses the resolved volume. A cross-deployment mount resolves its source through the live pairs (`runner/container.go:1635`) |
| Metrics | The volume walk gives a reading to the deployment that holds the volume (`lib/metrics/volume.go`) |
| Protocol | `ClusterProtocolVersion` 16 to 17. The leaf changes shape |

The runner needs the live pairs before it prepares a container that mounts
another deployment's volume. The list already arrives before the instances of
the same frame (`docs/engineering/engine.md`, Volume removal).

### Phase 2. Deleted deployments

The list for a space, the read endpoints, and the UI view of
[Deleted deployments stay reachable](#deleted-deployments-stay-reachable).

### Phase 3. The clone mutation

The changes of [In the code today](#in-the-code-today), with the three places
that do not fail loudly. `pq.reduce`, the projection fold and the browser
fold treat a clone as a create.

### Phase 4. The move

| Part | Change |
|---|---|
| Rewriter | One function that replaces an id in every reference kind of [References that are rewritten](#references-that-are-rewritten). It extends `replaceDeploymentReferences` (`values/references.go:140`), which rewrites env refs alone today and misses a secret used only as an ingress certificate |
| Secret | `Manager` creates the clone sealed under its new id, rewrites the pins and deletes the old secret, in one commit. The cache drops the old id |
| Plain value, asset | The same in `values` and `assets`. The asset operation lock is held across the commit, as a delete holds it |
| Deployment | `deployments.Service.Move`: the create checks against the destination with the source left out of the live state, the clone with the source's resolved volume, the rewrites, the delete |
| API | `assigned_space` leaves the update oneof and its tag is reserved. A deployment move becomes its own endpoint. The three value and asset move requests keep their shape and gain the referrer list. The same-space directory moves are unchanged |
| Collector | A function that lists the grants naming an entity, for the dialog. `CountSpaceReferences` is the one such collector today |
| Frontend | The space select leaves the deployment edit form (`components/deploymentForm.js:190`). A move is a dialog with the warning, the referrers that restart, the grants that are not carried and the refusals. After a move the UI opens the clone by the id in the receipt. The explorers' Move dialogs and drops call the same endpoints |

### Phase 5. Remove the true move

| Part | Removed |
|---|---|
| Deployments | The space branch of `inLockValidateDeploymentUpdate`. Every update path refuses a changed `space_id` |
| Values and assets | `Manager.MoveSpace` and its cache fix, `MovePlainValueSpace`, `MoveAssetSpace`, and the reference lock taken for a move |
| Projection fold | The old space of a deployment for DNS, the count of routes by space for a deployment, and the refresh on a space change. A leaf of a deployment has one path for life |
| Browser stream | The id-to-space maps, the reset cases for a deployment, a secret, a plain value and an asset, and the delete sent before a move's update |
| History | The "moved to space" line of `frontend/src/components/deploymentHistory.js` |
| Data model | `[mutable = false]` on `space_id` of `Deployment`, `Secret`, `PlainValue` and `Asset` |

### Phase 6. Conversion to format 4

See [Conversion to format 4](#conversion-to-format-4). The
`Instance.space_id` field and its column are removed in this phase,
because the conversion strips the field from the logged payloads.

### Phase 7. Documents and the end-to-end run

- `docs/product/deployments.md`, `docs/engineering/api.md`, `networking.md`,
  `secrets.md`, `assets.md`, `engine.md` and `auth.md` describe a move today.
- `datamodel/`: the changes above, `scheduling.dm` (since 2026-12-01
  `instance.dm`) without `space_id`,
  `Clone` in `block_log_proposed/block.dm`. `e2e check datamodel` passes.
- A full wipe and run of the VM end-to-end suite.

## Conversion to format 4

The conversion shipped in v0.0.636 to v0.0.638 and was removed on
2026-12-02, with v0.0.638 as a required release
([api.md](../engineering/api.md#required-release-v00638)). This section
is the record of it.

The conversion is the migration of the primary's database. It runs once, when
the primary first starts on the release that holds this work and finds its
database at format 3. A worker runs no conversion.

It follows the one to format 3 (`pq/convert_format3.go`). It runs in `pq.Open`
before the schema is applied.

| Step | Detail |
|---|---|
| 1. Copy | `VACUUM INTO <db>.pre-format-4`, kept |
| 2. Final space | For each deployment, secret, plain value and asset, the space of its last logged create or update. A deleted object takes the space it had at its delete |
| 3. Rewrite | `space_id` in every logged payload of the object is set to that space. `AddressEnv.space_id` in every logged deployment payload is set to the final space of the deployment it names |
| 4. Strip | Field 5, `space_id`, is removed from every logged `Instance` payload |
| 5. Rebuild | `RebuildFromLog` in the same transaction. The version rows hold the encoded deployment and take the new space from it |
| 6. Check | Every identity row equals the row before the conversion, without the dropped column. A difference stops the conversion |
| 7. Mark | `format_version` is set to 4 |

The log holds no hash, chain or signature in the built code, so a rewritten
payload breaks no stored value. The leaves of the projection tree change
where a pinned deployment version changes, and a node receives a delta.

The worker database has its own format number. It needs no conversion: no
directory is renamed and a removed field is not read.

### History the rewrite makes inconsistent

Agreed on 2026-11-30: the conversion rewrites history and does not make it
satisfy the rules of its time. The rewritten history states that an object
was in its final space from its create. That was not true, so rules that held at the time can fail
at an old point of the log.

| Rule | How the rewritten history breaks it |
|---|---|
| A value's directory is in its space | An old write names a directory of the old space |
| Sibling keys are unique | The object is at a key of the new space while another object held that key there |
| Deployment identity | Two deployments with one name on one node in one space |
| Reference locality | A deployment in the new space pins a value of the old one |
| Node access | The node was not allowed to run the new space at that time |

Only the sibling key rule can stop a rebuild. `RebuildFromLog` applies each
write in order through `UNIQUE (space_id, directory_id, key)` and the key
tables (`setValueKey` and `setAssetKey` in `pq/materialise.go`, `schema_values.sql`, `schema_assets.sql`). The
other rules are checked when a write is accepted and not on a replay.
Deployments have no such constraint.

A collision needs a root-level key. An old write that names a directory keeps
the directory id, and nothing in the new space ever used that directory.
Clearing the directory was considered and set aside: it moves every such
write to the root and makes a collision more likely.

The rules hold from the conversion on. Earlier history is exempt as
converted. This is the position of the protocol version in
[write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md),
where existing history is version 1.

Proposed for the one rule that can stop a rebuild:

- The directory in an old write is left as it is.
- The conversion proves itself by steps 5 and 6. A database whose rebuild
  fails is left at format 3 and the process stops with the objects named.
- Phase 0 shows whether a collision exists in the two real databases. One
  was measured and holds none. A fallback is designed only if one does. A candidate is a changed key in the
  old writes of the colliding object.

## Tests

| Area | Tests |
|---|---|
| Volume | A clone mounts the source's directory. The sweeper keeps it across the move and removes it after the clone's delete. A create or update with a `volume_id` is refused. A cross-deployment mount of a clone resolves. A volume reading is given to the clone |
| Move | For each kind: the clone, the rewrites and the delete in one commit; each refusal; nothing written on a refusal |
| Clone mutation | Stored and decoded with its source. A rebuild from the log reproduces the tables. The browser receives a create |
| Conversion | A format 3 database with moved objects of each kind converts, rebuilds to the same rows, and re-opens. A database with a root collision stops and stays at format 3 |
| Removed | The tests of a true move are deleted or rewritten: `TestPostV2DeploymentsUpdateAssignedSpace` and its neighbours, `TestCrossSpaceValueMove`, `TestCrossSpaceAssetMove`, `TestSpaceMoveRidesTheRolloverPath`, `TestDeploymentSpaceVersionsAndPlacementPins` |
| End to end | `testing-vms/e2e/cases/space-moves.js` and `network-policy-follows-space-move` are rewritten for the clone. A new case moves a deployment with data in its volume and reads the data in the clone. A new case opens a deleted deployment |

## Costs and limits

| Point | Detail |
|---|---|
| A deployment is stopped for its move | A move through a rollover is no longer possible. The address changed on a move before, so clients reconnected then too |
| Referrers restart | A rewritten pin is a new deployment version, though the value is the same |
| A secret move needs the store unlocked | A move works on a locked store today |
| A clone shows the first holder's id | `volume_id` is the id of the deployment that first held the volume. A viewer of the clone sees that number |
| An old placement of a rewritten referrer | It pins the deleted value. It runs on from the values the node holds. It fails to start again if the node no longer holds them. A delete of a value after a repoint has this limit today, because a delete checks the current version of each deployment and not the versions that instances pin |
| Directories | A directory still cannot change space. A move of a directory would be the same operation over every item in it |

## Open questions

- Is `source_id` kept? See [Why the source is named](#why-the-source-is-named).
- Does the conversion need a fallback for a root collision? The measured
  database has no such case. The second database was not measured.
- Should the pin rewrite of `update_referencing_deployments` check a
  permission on each deployment, as the move would?
- A read of a deleted deployment's logs older than 30 days needs the archive
  to be read. Is that part of this work?

## Sources

- The discussion of 2026-11-30.
- [entity-state-trees.md](entity-state-trees.md), where the rule was first
  recorded.
- [user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md),
  for what a signature covers and the id gap.
- [event-log-storage.md](event-log-storage.md), for the mutation types of the
  proposed block log.
- [node-projection-tree.md](node-projection-tree.md), for the `live` leaf.
