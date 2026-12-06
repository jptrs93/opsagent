# One write endpoint

Discussion from 2026-12-03 and 2026-12-04. The write was built on 2026-12-03 and its operation groups on 2026-12-04, and [api.md](../engineering/api.md#the-one-write) describes them. This note holds the decisions with their standing, what is not built, and the survey of the write endpoints.

Most write endpoints collapse into one write of whole-entity mutations. The caller states the end state of every entity it writes, and the version of each mutation is the conflict check. This note records the survey of the write endpoints that exist, the decisions taken, the shape of the write, what stays a separate endpoint, the consequences for signatures, and the inconsistencies the survey found.

The target changed on 2026-12-04. The phase of 2026-12-03 aimed at one general write path for every combination of mutations, and counted an operation that did not fit as an edge to fit later. The user set that target aside. A write states an operation group, and a group is one pathway with its own definition of the mutations it allows. A specialist operation is a group of its own, and is expected. See [Operation groups](#operation-groups). A second phase on 2026-12-04 built the groups: the group of entity writes, and one group for the move of each of a deployment, a plain value and an asset.

## Status

| Topic | Section | Standing |
|---|---|---|
| One write of mutations replaces the entity write endpoints | [The write](#the-write) | Favoured by the user. Built for the entities of [The one write](../engineering/api.md#the-one-write) |
| A write states an operation group. A group is a definition of the mutation combinations it allows and one pathway of the write with one implementation | [Operation groups](#operation-groups) | Stated by the user on 2026-12-04. Built |
| The id of the operation group is a field of the write and part of the signature input | [Operation groups](#operation-groups) | Stated by the user on 2026-12-04. Built as a field of the write and of the header of its event, which is under the stream hash. The signature is not built |
| Each group validates what it needs. A group whose mutations can affect one law alone checks that law alone | [Operation groups](#operation-groups) | Stated by the user on 2026-12-04. Built: a move group runs the checks of its move |
| One general write path for every combination of mutations, with a named operation as an optimisation | [Validation](#validation) | Set aside by the user on 2026-12-04 |
| No partial writes. The caller vouches for the whole end state of each entity, and a stale version is a conflict to retry | [No partial writes](#no-partial-writes) | Decided by the user. Built. Confirmed on 2026-12-04, with a patch as the payload of a mutation deferred |
| The client computes the referrers of a change and includes them in the write. A referrer added meanwhile, or one the caller cannot see, is not updated | [Referrers](#referrers) | Decided by the user |
| A move or a delete with a referrer the caller cannot see is refused | [Referrers](#referrers) | Decided by the user |
| An id assigned by a create in an event is replaced by the position of that create in the signed input | [Placeholder ids](#placeholder-ids) | Agreed. Built in the request of a move group, in a form the assistant chose. Not built in a signed input, and not for a create of the group of entity writes |
| One signature for each write event in place of one for each mutation | [Signatures](#signatures) | Decided by the user. The docs and data model shapes are aligned to it, and since 2026-12-04 the built hash chain holds the place of a signature in each event. Signatures stay future |
| A leaf of a state tree holds no signature. A consumer of a state tree does not verify. Verification is by a consumer of blocks | [Signatures](#signatures) | Decided by the user |
| The stored bytes of a mutation are the bytes the author sent | [Stored bytes as signed bytes](#stored-bytes-as-signed-bytes) | Not taken. The user holds the position of a canonical signature input encoding |
| A write has no state between its mutations. Rules of one entity are checked for each mutation, and laws are checked on the end state | [Validation](#validation) | Agreed. Built |
| Validation is before any touch, against the current state and a delta that is local to the write. A law is checked for the keys the write made dirty | [Validation](#validation) | Agreed. Proposed by the user. Built |
| Three phases of validation: the payload alone, the entity with its version before, the laws inside the lock | [Validation](#validation) | Stated by the user. Built. Since 2026-12-05 the second phase runs inside the lock too, which the assistant chose |
| The rules are split in two: entity-local validation, and the laws that cross entities with the access policy. The engine owns the second. The caller of the engine does admission | [The engine holds the pathways](#the-engine-holds-the-pathways) | Stated by the user on 2026-12-05. Built on 2026-12-05, with the choices of that section not confirmed. Since 2026-12-06 the split is stated as the four levels |
| A law has one of four levels, by what it reads: value, instance, entity, global. The definition is the one of `../e2edesign` | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06. The data model states its laws by level, and the docs name the built checks by level. The code is as it was |
| A refusal names the law by its numbers and the paths into the written value. The value laws and the identities of every law are in `apigen`. The engine holds the instance, entity and global laws. A group has rules of its own. The engine answers access for a read | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06 as the end state wanted. Not built |
| The data model is the specification, and the engine holds a materialised state that must be able to produce the state tree at a recent block | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06 |
| The engine owns every cache and index a check reads | [Indexes](#indexes) | Agreed. Built for the laws of the write, with the walks and caches the section lists left |
| The server changes no field inside the signed input. A body that is not in normal form is refused | [Normal form](#normal-form) | Decided by the user. Built |
| The client puts a deployment spec in normal form, and the server checks that it is | [Normal form](#normal-form) | Decided by the user on 2026-12-04. Built |
| A write that changes nothing is refused | [Normal form](#normal-form) | Decided by the user. Built for the write. The endpoints that keep a request of their own answer success |
| A default of the cluster settings is written. A field is absent only when nothing is used in its place, or when a later release added the setting and no write has stated it yet | [Explicit defaults](#explicit-defaults) | Decided by the user on 2026-12-04. It replaces the implicit default agreed on 2026-12-03. Built |
| Cascades as reactions, the entities split by visibility | [Cascades as reactions](#cascades-as-reactions), [Entities with hidden parts](#entities-with-hidden-parts) | Proposed. Not confirmed. Not in this phase |

## Built

The phase of 2026-12-03 built the write and moved the pages to it. The phase of 2026-12-04 built the operation groups, moved deployment create and update and the cluster settings to the write, and made the moves of a deployment, a plain value and an asset writes of a group each. [The one write](../engineering/api.md#the-one-write) states the groups, the entity types and kinds the write takes, its rules, its phases and its laws, and [Space moves](../engineering/api.md#space-moves) states the move groups. `frontend/src/state/write.js` is the write as the pages use it ([frontend.md](../engineering/frontend.md)).

- The endpoints of group A of the [Landscape](#landscape) are removed, but for the ones listed under [Not built](#not-built).
- The API had 106 routes before the two phases. 42 are removed and `/v1/write` is added, which leaves 65. 36 of the 65 write.
- `expected_block_seq` remains on the endpoints that keep a request of their own: node evict, enrollment accept, and the referrers of a secret set and of a secret move.

The 36 routes that write:

| Group | Routes | Count |
|---|---|---|
| The write | `/v1/write` | 1 |
| Entity writes outside the write | Asset upload, secret create, set, generate, rename and move, node evict | 7 |
| Users, sessions and sign-in | Root admin create and recover, root key rotate, password login, passkey login and register (start and finish), invite accept, recovery redeem, invite and recovery create and revoke, user approve and reject, account rename, password and passkey delete, agent session request, pickup, approve, create and revoke, user session revoke, enrollment accept | 26 |
| Other | Secrets unlock (writes `machine.key`), Nix store reset | 2 |

The two passkey start routes hold a challenge and write nothing to the log.

## Operation groups

Stated by the user on 2026-12-04, after the phase.

An operation group is two things:

- A definition, in the docs, of the combinations of mutations it allows.
- One pathway of the write: the write dispatches on the group, and the group has one implementation of an operation.

```text
WriteRequest {
    operation_group_id
    mutations: [Mutation]
}
```

- `operation_group_id` is a field of the write.
- It is part of the signature input.

### What a group allows

The concept does not fix how a group states what it allows. The forms the user gave:

| Form | Example |
|---|---|
| A finite set of combinations | One mutation of an entity of type A or B |
| A selector | Up to 5 mutations of any kind (create, update, delete) on separate entities of type A, B, C or D |
| One operation | The move of a secret to another space |
| One mutation | One create of an entity of type A |

- A group at one end covers the plain writes of many entity types. A new entity type joins it with little code and no new endpoint.
- A group at the other end allows one combination. Specialist operations are expected to be groups of this kind.
- The form of the definition, and how the implementation evaluates it, is a matter for each group.

### What a group checks

- Each group checks, inside its pathway, that the write is a combination it allows. Groups need not check it the same way.
- Each implementation validates what it needs. The groups do not share one list of checks.
- A law is a statement of what is always true of the data. A group that allows only mutations that can affect one law checks that law alone.
- Validation that is common to every group may run before the dispatch, or each pathway may call it first. The first two phases of [Validation](#validation), which check the value and instance laws, are the candidate. Either form is an implementation detail.

### What it gives

- The plain cases share a pathway, so their code is written once.
- A specialist operation has a pathway of its own and does not bend the shared one.
- A group is added without a change to the other pathways. Custom entities that a cluster admin defines would be one group, with the checks of a definition run at the time of the write.
- More writes go through the one endpoint, which dispatches on the group. Sign-in, passkeys, invites and the like stay endpoints of their own.

### The groups that are built

Chosen by the assistant on 2026-12-04, within the phase the user approved, and not confirmed in their detail:

| Choice | What was built |
|---|---|
| The ids | 1 entity writes, 2 deployment move, 3 plain value move, 4 asset move. The user approved one group for each moved type |
| Where the write dispatches | In the handler of `/v1/write` until 2026-12-05, and in the body of `Engine.Submit` since ([The engine holds the pathways](#the-engine-holds-the-pathways)). No validation is shared between the pathways |
| Where the log holds the group | The header of the event, which is under the stream hash |
| A write that states no group | Its event holds 0: a write of an endpoint that is not the write, a write the primary authors (the scheduler, the genesis), and every event written before groups |
| How a move group checks its mutations | The pathway runs the move function, which derives the mutations of the move, and requires the stated mutations to equal them. The rules and the permissions of a move are the ones the move endpoints had. Since 2026-12-05 the permissions are checked inside the operation |
| The receipt of a move | Every entity the move touched. The move endpoints answered with the clone alone |
| The concurrency check of a move | The version each mutation states. The move endpoints took `expected_block_seq` for the source and for each referrer |
| A move of a plain value or an asset inside its space | An update through the group of entity writes |

Candidates for further groups, by the rule that the permission or the rules of the write depend on the combination and not on each mutation alone:

| Candidate | Why the combination matters |
|---|---|
| The move of a secret to another space | As the built moves, and the value is sealed again under the id of the clone, which the client cannot do ([Entities with hidden parts](#entities-with-hidden-parts)) |
| The approval of a user | The status of the user and a grant for each grant given |
| The eviction of a node, the rejection of a user, the replacement of credentials | A decision and the entities that follow from it, unless these become [reactions](#cascades-as-reactions) |

### Open points of the groups

Raised by the assistant on 2026-12-04. None is answered.

- A write whose content the client cannot produce: a secret the primary seals, a password hash. A group can dispatch it, and the author still cannot sign mutations it cannot state.
- How the definition of a group changes once writes are signed: a new id, or a protocol version.
- The holders of state outside the engine are told after a block: the secret manager, the settings service. This follows the entity type and not the group, and is not part of the concept.
- Whether the validation that is common to every group moves ahead of the dispatch. The move groups run none of the phases of the group of entity writes.
- A move group derives its mutations and compares. The author states every mutation, and the primary still computes each of them. A pathway that checks the stated mutations against the rules of a move, with no derivation, is the alternative.

## The engine holds the pathways

Stated by the user on 2026-12-05, and built that day. [The engine and a write](../engineering/api.md#the-engine-and-a-write) and [The one write](../engineering/api.md#the-one-write) state what is built.

What the user stated:

- The domain entities are defined in `apigen`.
- The constraints are split in two. The first part is the validation that is local to one entity instance, possibly split again into what needs the request alone and what needs the entity before the write. The second part is the laws that cross entity instances or types, with the access policy.
- `state` owns the second part. Some of the first could live in `apigen`.
- The caller of the engine, a handler or a service, validates admission. The access policy is inside the engine.
- The engine is aware of the domain. It holds the trees, and will hold more indexes.
- The one way in is `Submit`. There is no `Write` beside it for now.
- The dispatch on the operation group can be a switch in the body of `Submit` for now.
- A refusal is a type of the engine's own, `OperationError`, which can separate validation errors, access errors and IO errors. A list of errors is a fine start.
- A receipt that is already resolved is fine for an operation refused before it is queued.
- A `Reaction`, a hook that runs in the engine after an operation, was left open: "no harm starting with it", and it could be dropped later.

Chosen by the assistant while building, and not confirmed:

| Choice | What was built |
|---|---|
| Where the value and instance laws live | `lib/laws/local.go` (`Shape`, `Change`), and not `apigen`. `apigen` is generated code and its hand-written extensions, and the rules call `lib/authz`, `lib/deployrules` and `lib/netpolicy`, which import `apigen` |
| What runs before the queue | The shape alone. Every rule that reads the state runs in the operation: the entity before the write, the version, the permissions. The phase that read the entity before the lock, and the second read of the versions it needed, are gone |
| Who holds which permission | A user holds what its grants give, and less in an agent session. The node of the primary holds every permission. Every other author is refused: another node, the root key, an invite, a recovery |
| What the engine does not check of an author | That the user is active, and that the session is live. The route policy decides both before the handler builds the author |
| The connection of a node | The delete of a deployment asks whether its node is connected. The engine reads the last status of the node in the reported stream. The handler handed it the answer before. A rule of the core stream therefore reads the reported stream |
| The listeners the platform reserves | Derived in the engine from the settings entity of the state the write would leave. The settings service handed them in before. A state with no settings entity reserves none |
| The normal form of a deployment | A rule of the global level, in the engine: it reads the asset of each asset mount |
| Admission | Two checks: the repository of a Nix source and the content of a certificate secret (`deployments.Admission`), and the preparation of a settings write. The handler makes the first only for a mutation the caller holds the permission for, because admission now runs before the engine checks permissions |
| `Reaction` | Not built. The handler does what follows a write, after `Wait` |
| The kinds of a refusal | Invalid, denied and stale, derived from the error of the refusal. No IO kind: a storage error stops the process |
| The moves | The three move groups run in `Submit`, with the permissions, the refusal for a setting that names the value, and the validation of the referrers inside the operation. The guard of the handler against a write between its permission check and the move is gone, and so is `expected_block_seq` in a stated move |
| The move of a secret | Stays a write operation of the queue, because the secret manager seals the clone. It runs the code of the pathway |
| The preview of a move | A read under the read lock of the engine. The preview of a secret is still a queued operation that writes nothing |
| The wait of the handler | With a context that is not the request's, so what follows the write always runs |
| The other writers | Every writer that is not `POST /v1/write` still hands the engine a function (`QueueOperation`, `state.Write`) |
| The access service | `domain/authz` became `domain/grants`, the service a handler asks. The rule functions moved to `lib/authz` |

What still feels awkward, raised by the assistant:

- The engine has two ways in, and the second holds its rules outside the engine. The user's statement names `Submit` as the one way in.
- Admission runs before the permissions are checked, so the handler asks the access service first, for the deployments alone. The engine then checks again.
- `lib/laws` holds three things: the indexes, the refusals, and the value and instance laws. The rules switch on the type of the entity and call three other rule packages. The errors a refusal maps to are spread over those packages and `state`.
- A refusal of the engine is a Go error that a handler maps to a wire error by comparing sentinels. Some rule packages return wire errors (`apigen.ApiErr`) directly.
- The node of the primary holds every permission as an author. A handler of a test with no access service writes as that node.
- Two caches hold the rules of the grants: the engine's and the access service's.
- The asset operation lock and the secret manager's cache are outside the engine, and the handler brackets the write with them.

## Laws by level

Stated by the user on 2026-12-06. The levels are adopted, and [Laws](../engineering/api.md#laws) defines them as this project uses them. The rest of this section is the end state the user wants, which is not built, with how the built code stands against it and the points the assistant raised.

### The levels

The definition is the one of `../e2edesign` (`docs/laws.md` there), and `datamodel/` states its laws by it since 2026-12-06: every law has a level, a tag and an identity, the bounds of a field are scalars or value laws, and a field that is fixed is part of an instance law.

The split of 2026-12-05 maps to the levels:

| 2026-12-05 | Level |
|---|---|
| Validation that is local to one entity instance and needs the request alone | `value` |
| Validation that is local to one entity instance and needs the entity before the write | `instance` |
| Laws that cross entity instances | `entity` |
| Laws that cross entity types, with the access policy | `global` |

### The end state the user stated

- **The violation.** The typed definition of a law violation of `../e2edesign` is adopted, and tweaks are allowed: a law by its numbers (module, level, kind and number of the owner, tag of the law), and paths into the written value as steps of field tags, list indexes, map keys and alternative tags. A final error is these numbers and paths. A text for a reader is not needed now, and can be a package of its own later.
- **The classes of an error.** The error of an operation is one of a few higher classes, and the law violations are under one of them. The write errors of `../e2edesign` can be extended for the others. Stated later on 2026-12-06.
- **`AccessRejection`** is one general class: the author does not hold a permission, or an entity the operation involves does not exist. The error does not say which. Stated later on 2026-12-06.
- **`apigen`** holds the entity types and probably the violation types. The value laws are standalone functions or methods of each entity, and each gives a list of violations. Every write request can run them before it calls the engine. `apigen` also holds the definitions, constants and sentinels of every law tag.
- **The engine** is responsible for the instance, entity and global laws.
- **An operation group** has rules of its own on what is valid for the operation. It rejects a combination of writes that is not valid in it. This is perhaps an error category of its own.
- **Access for a read.** The interface of the engine should expose a method that checks access for a read or a reveal.
- **`lib/laws`** is fine as helper code alone. The instance of an index lives in the engine, is owned by it, and is built again at a start. The user slightly favours specialised structures over one general index, and leaves the design to the assistant.

The framing the user stated for these:

- The data model is the specification of the state, of its laws and of how it may be mutated. Later it also defines the operation groups, and possibly more, such as read queries.
- The engine accepts write operations. It evaluates whether one is valid, and which laws it violates when it is not.
- In the purest model the mutation function of each operation group is specialist code, written for what that operation may do. It builds a staged delta and checks whether a law is violated, in the naive case by a replay of every block. A read query could be answered by a replay too.
- The materialised state is an optimisation of that. It is equal to the state trees in concept, and a snapshot of it at block N is enough for a primary to resume and replay from N alone.
- What the materialised state is in storage can be more, and separate: the tree as structure and metadata, the value data held apart in a form that serves lookups, further indexes, and some denormalised data.
- **The minimum materialised state** is the tree snapshot at a recent block N: the structure, the metadata and all the value data under it. The storage must be able to produce it. Every further structure must be derivable from it.
- Which structures exist is decided by the read queries and the law checks together, so one structure can serve both. An index of which entities refer to a secret is an example.
- All of it is an internal concern of the engine and its storage. The engine may also keep structures in memory alone, and build them from the materialised state at a start.

### Later statements of 2026-12-06

Stated by the user in the same discussion:

- An update that changes nothing is a rule of its group, and not a class of error.
- What an `AccessRejection` carries is left to the assistant for now. The engine's error holds the detail, and what is stripped before the error is sent is a separate concern.
- A rule of the code that the data model states no law for is added to the data model as a prose law.
- The tags of the data model may be changed to match the proto, if the difference is numbering alone.
- The generated validation of the mux is to go. The value laws are written by hand and called explicitly.
- The HTTP status is to be 200 or an IO error. The errors of the API are in its own protocol, and HTTP is the request and reply mechanism alone.
- The eventual goal is to generate the code from the model files of `../e2edesign` and skip the proto. Until then, hand-written `_ext.go` files in `apigen` hold what the proto does not generate.

Proposed by the assistant on 2026-12-06 and not confirmed, beyond the two points the first two lines settle:

```text
type OperationError {
    rejection@1: Malformed@1 | GroupRejection@2 | AccessRejection@3 | Stale@4 | LawViolations@5
}
```

| Class | Means | Order |
|---|---|---|
| `Malformed` | The request is not an operation: it does not decode, an entity is named twice, the group is unknown | 1, before the queue |
| `GroupRejection` | It is not an operation its group allows: a type or kind the group does not take, an update that changes nothing, a precondition of the operation. A rule has a number its group defines | 2 for a rule that reads the request alone, 6 for one that reads the state |
| `LawViolations` | A law, as `../e2edesign` defines the error: a list of violations for each mutation, and a truncated flag | 3 for the value laws, before the queue. 7 for the instance laws, then the entity and global laws |
| `AccessRejection` | The author does not hold a permission, or an entity involved does not exist. It replaces a denied refusal and every not-found refusal, and covers a reference the write adds | 4, the first check in the operation |
| `Stale` | An entity is not at the version before the one stated | 5 |

An error is one class: the first in the order that has anything.

What the survey of 2026-12-06 found, by a comparison of every record of the `core` and `reported` modules with the proto messages:

| Compared | Result |
|---|---|
| Field names and tags of 132 records | 130 agree. `RunnerStatus.crash_reason` (number 9) is in the proto alone. `ChunkLocation.archive` is a union in the model and a oneof in the proto, with the same number |
| Alternative tags of 26 union fields | All agree with the field numbers of the proto message that holds the alternatives |
| Optional lists | 14 fields are `?[]T` in the model and a list message in the proto (`AuthzVerbList`, `SpaceIdList` and the like), so a proto path has one step more |
| Enums | 20 of 24 have a 0 in the proto that the model does not have |
| Annotations | The proto files of the model hold 161 validation annotations (`buf.validate`) |
| Rules in the code | More than the 95 sentinels: the deployment rules state about 115 messages under a few codes, and the access rules 46 |

So no tag of the data model needs a new number.

### How the built code stands

| Point | Built |
|---|---|
| The owner of the index | The engine. `state.Trees.Laws` is built with the trees at an open and folded from each applied mutation |
| The shape of the index | One map of keys to holders for every kind (`laws.Index`), with two keys that have no holder and mark a law that walks the state |
| The value laws | `laws.Shape` in `lib/laws`, and the generated `Validate` of `apigen` (443 functions, from the annotations of the proto files). `Submit` runs both on the goroutine of the caller |
| The instance laws | `laws.Change` in `lib/laws`, called by the engine |
| A refusal | A Go error. `lib/*` and `state` declare 95 sentinels, and a handler maps each to a wire error. Three kinds: invalid, denied, stale |
| The rules of a group | A type or kind the group does not take, and a stated move that differs from the derived one, are refused as invalid. No kind of its own |
| Access for a read | Outside the engine: `grants.Service` and `viewscope`, with a cache of the rules beside the engine's |
| Who checks laws | The pathways of `Submit`. Every other writer hands the engine a function and holds its rules outside it |
| The minimum materialised state | The entity tables of the SQLite file, written in one transaction with the block. `asset_store` is outside the log and outside this state |

### Points raised by the assistant

Not decided.

- **A refusal that is no law.** The definition of `../e2edesign` keeps a small set of write errors beside the violations. This write has more of them: a request that is malformed, a rule of the group, a version that is stale, an update that changes nothing, an entity that does not exist for the author. The error of an operation would hold both: the rejections with a kind, and the violations for each mutation.
- **Access as laws.** The data model states no law for a permission, so a denied write has no identity to name. Candidates: prose laws of the global level, one for the write of each root and one for each further permission of a deployment spec, with the path to the part that needs it; or a kind of rejection beside the violations.
- **Which tags a path holds.** A path is field tags. The data model is the target design, and its shapes differ from the proto in places. A path needs one of the two to be the reference, or the two to agree for the entities a write takes.
- **Every refusal needs a law.** The code has rules the data model states no law for, and the data model states laws the code does not check. A table of each sentinel against a law comes before any code, and adds prose laws where the language cannot state a rule.
- **The constants are generated.** The generated identifier types of `../e2edesign` are not implemented. A root with no number (`RootKey`) stops a generator.
- **Two sources of value laws.** The generated `Validate` and the hand-written value laws are of the same level. A bound of a scalar would be stated in both.
- **Who runs the value laws.** The generated mux can run them after it decodes a request, so no handler forgets and the engine checks no value law.
- **The entities a move names.** A refusal of a move lists the entities that block it. The definition says an error names no stored instance. The list fits a rejection of the group, and not a violation.
- **Preconditions.** Some checks of the engine are not laws of the state: the delete of a deployment that needs its node connected reads the reported stream. As a rule of the group it is a precondition of the operation, which is what `require` is in `../e2edesign`.
- **The order.** The permissions are checked before the instance laws, so a denied write reveals nothing. The definition checks value and instance laws first. An error that stops early is marked truncated.
- **The other writers.** The engine is responsible for the laws of a write only when the write runs a pathway. About 55 writers do not.

## The write

```text
WriteRequest {
    mutations: [Mutation]    // header { entity_type, kind, entity_id, version, source_id } + body { entity }
}
```

- A mutation is the `Mutation` of the log: a header and the whole resulting entity. A delete has no body.
- The version is required on every mutation. A write of version n is accepted only when the entity is at version n - 1. It replaces `expected_block_seq` (see [Idempotency](event-log-storage.md#idempotency)).
- A create states no id. Later mutations in the same write refer to it by a placeholder (see [Placeholder ids](#placeholder-ids)).
- The write is one event of one author. All its mutations are applied or none.
- The response is one `BlockFrame` receipt holding every entity the write touched, read at the block of the write.

### No partial writes

The endpoints that change one field go: deployment stop, start, restart and set-version, node rename and drain, every rename and same-space move, the value set. The client edits the entity it holds and sends the whole of it.

- A collision needs two writers on one entity between a read and a write. The user judges it rare even with thousands of developers, and a retry cheap.
- The client holds the state tree, so a retry is a rebase of its edit on the newer entity.
- The signed-writes note raises the same point from the other side: the last signer vouches for the whole document, including fields another user set (see [Patch requests and result signatures](user-signed-mutations-and-two-key-secrets.md#patch-requests-and-result-signatures)).

Stated by the user on 2026-12-04:

- For now every mutation carries the whole entity. This holds for a script as for the browser: the partial changes of `/v1/deployments/update` (`version_only`, `running_only`, `restart`) went with the endpoint, which is removed.
- Later the payload of a mutation can be a patch. The input of the signature and of the hash is then the entity after the patch.
- How a patch is represented has cases to work through. It is deferred.

## Referrers

A change that should carry its referrers with it lists them in the same write. The client computes the set from the tree it holds and shows it before the write, for example as a list under a ticked box.

| Case | Rule |
|---|---|
| Repin: a value set that moves deployments to the new version | The client includes the deployments it sees. The others keep the old pin |
| A reference added between the client's read and its write | Not updated. It is a write to another entity, so it does not conflict. Its owner updates the straggler |
| Move or delete with a referrer the caller cannot see | Refused. The invariant that no reference names a deleted entity refuses the write |
| A grant that names a deployment | May name a deleted deployment. A move does not rewrite grants today, and a grant on a deleted deployment grants nothing. This is a rule to state, not an accident to keep |

- A refusal for a referrer the caller cannot see tells the caller that one exists. The move preview tells it today as a hidden count. The user judges this leak minor.
- The client needs the version of each referrer. It holds them in the tree.
- A referrer's update pins the new value version, which the client knows: it states that version in the value's mutation.

## Placeholder ids

A create in a write has no id until the leader assigns one, and a later mutation in the same write can refer to it: the clone of a move named by its rewritten referrers, a secret created in a directory created by the same write, a deployment and its network policy.

The rule, agreed on 2026-12-03:

- In the signed input of a write event, every id assigned by a create in that event is replaced by the position of that create in the event.
- The leader assigns the ids. A verifier reverses the substitution.
- The substitution is unambiguous. A newly assigned id has never been used, so an occurrence of it elsewhere in the event can only refer to that create. A reference to an unused id before the event would have been refused as dangling.
- It extends the rule agreed on 2026-11-30 that the id of a create is left out of the signed input at version 1 (see [What the author signs](event-log-storage.md#what-the-author-signs)). It applies that rule wherever the id appears in the event.
- It covers every create, not only a clone.

Set aside:

| Option | Why |
|---|---|
| A special case for an event whose first mutation is a clone | Leaves out the other creates referred to in one write |
| Ids chosen by the client | Set aside on 2026-11-30. Random ids would also break what depends on sequential ids, such as the address range of a deployment |
| An id reserved by a request before the write | A round trip and gaps |
| The server rewrites the referrers | The caller would not vouch for the end state |

## Signatures

### The position before this note

| Point | Standing | Source |
|---|---|---|
| The author signs each mutation: the version, the author's time and the canonical encoding of the entity under prune rules | Agreed 2026-11-30 | [What the author signs](event-log-storage.md#what-the-author-signs) |
| The signature is a part of the mutation, hashed apart from the header and the body, so a holder can drop it and keep the chain | Agreed 2026-12-02 | [Signatures apart from what they sign](event-log-storage.md#signatures-apart-from-what-they-sign) |
| Verification is by a holder of the full state. A verifier consumes the raw write events of core and builds the state. A distributor is a verifier. A node that is not a verifier checks nothing | Agreed 2026-12-02 | [Verifier nodes](user-signed-mutations-and-two-key-secrets.md#verifier-nodes) |
| A state tree is not enough to verify from. It shows what the state is and not how it came about | Agreed 2026-12-02 | [What a verifier consumes](user-signed-mutations-and-two-key-secrets.md#what-a-verifier-consumes) |
| A verifier sent some bodies as hashes (redacted write events, for a worker) | The format is kept open. The verifier is not designed | [A verifier that holds some bodies as hashes](user-signed-mutations-and-two-key-secrets.md#a-verifier-that-holds-some-bodies-as-hashes) |
| Verification of a partial projection tree by checking entity signatures | Kept as a possible direction whose complexity is judged not worth it | [Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification) |
| One witness for an event | Set aside on 2026-12-02: a holder with one hidden body could check no signature of the event | [Signatures apart from what they sign](event-log-storage.md#signatures-apart-from-what-they-sign) |

Verification therefore moved to write events on 2026-12-02. The signature itself stayed at the level of an entity. Three things in the notes assumed a check of a single entity, and are changed with this note (see [What this changes elsewhere](#what-this-changes-elsewhere)):

- the author's signature in the `authorship` of a leaf, so that a holder of the leaf checks it without the log (see [The write facts of an entity](entity-state-trees.md#the-write-facts-of-an-entity));
- a leaf hash over the write facts, for a holder of a pruned tree;
- the canonical encoding, which exists so a checker can rebuild the signed input from a typed entity in a leaf.

### One signature for each write event

Decided by the user on 2026-12-03. The docs and the data model shapes are set up for it as part of this work. Signatures themselves stay future work. With every check made on write events, one signature for each event fits better than one for each mutation:

- One write is one decision of one author. A move is a clone, its referrers and a delete. Signed separately, any subset of them is a valid signed statement that the author never made.
- The placeholder rule makes a mutation's signed input depend on its event anyway.
- One signature for each user action, not one for each mutation.

The signed input is over hashes, so a holder of redacted events still checks it:

```text
signed input = H( author kind, author id, session, author time,
                  for each mutation: H(mutation header), H(mutation body) )
```

The objection of 2026-12-02 to one witness for an event does not apply: a holder sent the hash of a body holds the hash this input is built from.

### Stored bytes as signed bytes

Not taken. On 2026-12-03 the user stated the position this phase follows: the signed input is a canonical encoding of the write, a field the server sets is outside it, and the server changes no field inside it (see [Normal form](#normal-form)). The section is kept as the record of the proposal.

A redacted verifier holds the hash of each stored body. It can check the signature only if the stored body is the body the author signed. Two things make them differ: the leader resolves placeholders, and the leader fills server-owned fields.

| Option | Result |
|---|---|
| The log stores each body as the author sent it, with placeholders unresolved and no server-filled field. The leader's facts (assigned ids, the block, its time) sit in headers under its seal. The fold resolves placeholders | Signed bytes, stored bytes and chained bytes are the same bytes. Recommended here |
| The leader records the hash of the author's signed body beside the resolved body | Works. Two forms of every body, and a redacted verifier trusts the correspondence for bodies it does not hold |

With the first option:

- The stored bytes are the signed bytes again, which was the position of 2026-11-23. That position was dropped because a checker had to rebuild the signed input from an entity in a leaf. With every check on write events, that reason goes.
- No canonical encoding is needed for signing. The client signs its own bytes, and the log keeps them.
- The signature is not a write fact of a leaf, whichever option is taken (decided 2026-12-03). A leaf names the event that wrote it by `block_seq` and `write_seq`, as it does now.
- A server-filled field cannot sit in the author's body. See [Entities with hidden parts](#entities-with-hidden-parts).

### What this changes elsewhere

Changed with this note on 2026-12-03, to align the docs and shapes with signatures on write events:

| Place | Change |
|---|---|
| [event-log-storage.md](event-log-storage.md) | The status table, the bullet of [Model](event-log-storage.md#model) on the signature, [Headers and bodies](event-log-storage.md#headers-and-bodies) (the signature in the event hash and not the mutation hash), the option set aside in [Signatures apart from what they sign](event-log-storage.md#signatures-apart-from-what-they-sign), [Idempotency](event-log-storage.md#idempotency), compaction, and [What the author signs](event-log-storage.md#what-the-author-signs), which states the new form and keeps that of 2026-11-30 as the record |
| [user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md) | The status table, [What is signed](user-signed-mutations-and-two-key-secrets.md#what-is-signed), [Write log](user-signed-mutations-and-two-key-secrets.md#write-log), [Acceptance signature](user-signed-mutations-and-two-key-secrets.md#acceptance-signature), and the standing of [Partial projection tree verification](user-signed-mutations-and-two-key-secrets.md#partial-projection-tree-verification), whose check of each entity needs a form of signature no longer kept |
| [entity-state-trees.md](entity-state-trees.md) | The author's signature leaves the write facts, the pair table and the `author` fact. No holder of a tree checks it. [Write metadata in the assignment](entity-state-trees.md#write-metadata-in-the-assignment) loses its reason. A salt is considered for every leaf |
| [node-projection-tree.md](node-projection-tree.md) | The open question on the metadata of an assignment loses its reason |
| [write-log-state-hash-and-protocol-version.md](write-log-state-hash-and-protocol-version.md) | Limits of entity signatures, and the encoding of a leaf hash |
| `datamodel/block_log_proposed/block.dm` | `signature@4` moves from `Mutation` to `WriteEvent`, and the hash formula changes with it. Since 2026-12-04 the header of an event holds `operation_group_id@7` |
| `datamodel/state_trees/write_metadata.dm` | `Authorship` loses `signature@4` |
| [api.md](../engineering/api.md#the-write-log) | States the hash rule of format 6, which is the one of the data model |

The protos need no change: `Mutation` and `WriteAuthorship` already reserve `signature`, and `WriteEvent` gains its field when signatures are built.

The built chain took the form of 2026-12-03 on 2026-12-04, in the phase the user approved: the place of a signature is in the hash of an event and not in the hash of a mutation. The conversion to format 6 writes the seal of every block again under that rule ([Format version](../engineering/api.md#format-version)). Nothing outside the primary's database held a hash, and format 6 is not released. The option set aside was to keep the empty slot in each mutation and add one in the event when signatures are built.

## Validation

Agreed on 2026-12-03, after the user challenged the generic write: a fixed operation knows what to check, a generic write lets a caller try combinations that no operation offers, and the target is a cluster of 100,000 nodes with one primary that serves the writes.

The agreed form is built: a write has no state between its mutations, validity is the value and instance laws of each mutation and the entity and global laws on the end state, the three phases the user stated, the delta that is local to a write, and laws checked for the keys the write made dirty. See [The one write](../engineering/api.md#the-one-write).

The conditions under which every combination of mutations is covered. They are proposed here and not confirmed as rules:

1. Every read of every check goes through the staged view.
2. Every entry of an index is contributed by one entity.
3. Every law states its inputs. A test of random writes requires the verdict on the dirty keys to equal a check of every law over the whole end state. The test is built for spaces, vault directories, plain values and deployments.

The position of 2026-12-03 was that a named operation is then an optimisation and not a rule. The user set it aside on 2026-12-04: an [operation group](#operation-groups) is a pathway of its own, and it checks the laws its mutations can affect. The conditions above are those of the group of plain entity writes.

### Indexes

Agreed on 2026-12-03: the engine owns every cache and index a check reads, folds it from the mutations it applies, and builds it again at a start. A caller outside the engine reads through the engine, inside the lock when it needs to.

Checks that still walk the cluster:

| Law | Walk | Index that would replace it |
|---|---|---|
| A domain policy write strands no hostname | Every deployment of the state the write would leave | Hostname to its holders, ordered by reversed labels |
| The listen claims of a node, the deployments an address or a mount names, the issued names | Every active deployment, the scheduled instances and every member node, with the write laid over them (`View.live`) | One index for each rule |
| A node access policy write strands no deployment | Every key of the `Placement` index | The pairs the selectors of the policy match |

Caches that are not the engine's:

- The secret manager holds the versions of each secret in a cache of its own. A write deletes a secret outside its lock, and the cache is told after the write (`Manager.Forget`).
- The settings service holds the settings and reads them again after a write (`Service.Reload`). Since 2026-12-05 the listeners a deployment may not claim are derived from the settings entity of the state the write would leave, and not read from the service.
- The access service of the handlers (`grants.Service`) holds the rules of the grants as of the last write. The engine holds the same rules for the operations of `Submit`, built from the same trees. The two are separate caches of one input.

### Normal form

Decided by the user on 2026-12-03: the server changes no field that is inside the signed input of a write. A field the server sets is outside it.

| Case | On 2026-12-03 | Rule |
|---|---|---|
| Names with surrounding space, mount paths that are not clean, policy lists that are not sorted and unique | The server rewrites | Refused by a rule of the value level. The refusal names the field |
| A default | The server writes the default into the stored settings | The client states it ([Explicit defaults](#explicit-defaults)). The rule of 2026-12-03, an absent field meaning the default, is replaced |
| The key of an asset in an `AssetEnv` | Copied from the asset at the write. Read by the deployment form alone | The field goes. The browser reads the key of the asset |
| The version of a stopped deployment whose source changed | The server clears it | The client clears it. Refused otherwise |
| The id of a create | The server assigns it | Outside the signed input ([Placeholder ids](#placeholder-ids)) |
| `volume_id` | Refused at a create, kept at an update, set by the server in a move | Absent at a create, fixed after it, stated by the client in a clone |
| `restart_generation` | The server adds one | The client states it. It stays or goes up by one |
| `builtin`, `network_ula_prefix` | The server carries them | Fixed after the create |
| A write that changes nothing | Writes nothing and answers | Refused |

- The encoding in bytes is a separate matter. The server decodes a request and encodes it again, so with signatures the two encoders must give the same bytes for one entity. It is left to the work on signatures.
- The author's time stays the primary's clock until writes are signed.

Decided by the user on 2026-12-04: the rewrites happen in the client, and the server checks that they were applied. The server computes no normal form for a caller. Built: the browser computes the normal form of a deployment (`frontend/src/lib/deploymentNormal.js`), the write refuses a deployment that differs from it with `deployment_not_normal`, and [The one write](../engineering/api.md#entity-writes) lists the rules. The list is longer than the six rewrites this note held: the names of env vars, the paths of every kind of mount, the hostname and the listen addresses of an ingress route, the flake of a Nix build and the readiness signal are rewritten as well.

- The primary computes the normal form to compare with (`state.NormalDeployment`). It reads the asset of each asset mount to do so.
- The rules exist twice, in Go and in the browser. A rule that changes in one place alone refuses the writes of the page.

### Explicit defaults

Decided by the user on 2026-12-04 for the cluster settings. It replaces the implicit default agreed on 2026-12-03.

- The install writes every default.
- A field is absent only when it is optional in fact: nothing is used when it is absent.
- The one exception is a setting that a later release adds. The stored settings of an existing cluster lack it, and absent then means the default.
- Every write of the settings states every setting. The first write after such a release therefore states the added setting, and the exception ends for that cluster.
- The client states the whole of the settings in every write.
- The settings page has a control that returns a setting to its default. It writes the default.

Built on 2026-12-04. The installer already wrote every setting. The settings page states every setting in each write and has a Default control. `FillClusterSettingDefaults` states the default of the four settings a later release added, where the stored settings lack them, at a decode of the settings for a reader. The write reads the stored settings without it.

Chosen by the assistant and not confirmed:

- The settings page holds the defaults it returns to, in a table of its own. The settings whose first value comes from the install (the listen addresses, the hostnames, the ACME email) have no Default control.
- The page shows the default of a setting the stored settings lack, and the first save states it.

Open:

- Whether the client reads a default from the primary in place of a table of its own.
- Whether the rule holds for the upgrade strategy of a deployment. The user stated it for the cluster settings.

## Not built

Left out of the two phases:

| What | Why |
|---|---|
| The move of a secret as a group | The value is sealed again under the id of the clone. `/v1/secrets/move` remains as a write operation of the queue that runs the code of the value move pathway, and `/v1/moves/preview` remains as a read |
| Placeholder ids in the group of entity writes | A plain value that a write creates has no id before phase 3, so a deployment of the same write cannot pin it. The move groups resolve the one placeholder of their clone |
| A patch as the payload of a mutation | Deferred by the user on 2026-12-04 ([No partial writes](#no-partial-writes)) |
| Secret create, set, generate and rename, the session and link revokes, the account rename, the approval and rejection of a user | They wait for [Entities with hidden parts](#entities-with-hidden-parts) |
| Evict and the other cascades, the Nix store reset, the asset upload, and group E of the [Landscape](#landscape) | |
| Signatures and the canonical encoding | |

Found while building, and open:

- A write that leaves a valid state can pass through states that are not: two directories that exchange keys. SQLite checks a unique constraint at each statement, and a storage error stops the process. The tables of the vault and asset namespaces no longer state that a key is unique among its siblings. The law is the one check. A database that reached format 6 before this change keeps the constraints. Format 6 is not released.
- The preparation of a settings write runs before the write and has effects: it can create the local web certificate, and it binds listeners. It checks the permission of the caller first, which the write checks again.
- A write that changes the settings and a deployment together is judged by the rule of the settings, which reads the deployments of the write. Until 2026-12-05 the rule of the deployment read the listeners of the settings before the write. It now reads the settings the write would leave.
- A stored deployment that an earlier release wrote holds `AssetEnv.key` as bytes of a field this release does not know. The primary keeps them and writes them after the fields it knows. The two conversions of the storage format compared the bytes of each deployment with the bytes the earlier release wrote, and refused the database of a cluster with an asset environment variable. They now encode the kept deployments with this release first (`encodeKeptDeployments`). Found on the copies of a v0.0.640 database: 2 of 19 deployments held the field.
- Such a deployment differs from the one the browser sends back, which has no such bytes. Its first write is therefore not taken as a change of the workload version alone, and its spec is validated whole. The write leaves the deployment without the bytes.
- The browser checks a stale form itself: a page that read an entity at a block refuses to write over a later block of it, as `expected_block_seq` did. The version of the mutation is the version the tree holds, so the server's check alone would accept an edit made on an older reading of the entity.
- Three design fixtures (`frontend/fixtures/users-redesign`, `nodes-redesign`, `domain-policies`) patch the endpoints that were removed and write the derived stores. Their write actions no longer work. The app fixture (`frontend/fixtures/app`) implements `/v1/write`.

Chosen by the assistant for the phase and not confirmed by the user:

- A secret set with repinned deployments keeps its endpoint and its one write of the secret and its repinned deployments, without the checks a plain value set has, until secrets are split.
- An old endpoint was removed in the step that moved its page. There was no period with both.
- A duplicate name of a space is refused.
- A grant or a grant template that names a space that does not exist is refused. Before the phase the delete of a space was refused while a grant named it, and a grant could be created naming a space that did not exist.
- The name of a deployment is fixed after the create. No endpoint changed it before.
- `AssetEnv.key` is removed (field 1 is reserved). The browser reads the key of the asset.
- The receipt of a delete holds no change that removes the leaf. The frame of the block on the event stream states the removal.
- A write that sets a plain value and repins deployments is refused when one of the deployments is refused by the rules of a deployment write: a spec that is no longer valid, or a caller without update on it. Before the phase the set rewrote the pin and checked neither. The client chooses the deployments, and one it leaves out keeps its pin.
- A plain value in space 0 is refused. No endpoint made one before.
- The checks of a settings write that have effects stay with the caller of the write and are not rules of the entity type.
- The form of a placeholder: an id at or above 2^52 in a request is 2^52 plus the position of the create in the write. Built for the clone of a move, which is at position 0.
- A stored deployment that holds the bytes of the removed `AssetEnv.key` loses them in the clone and in each rewritten referrer of a move, so that the body a client states can equal the one the move derives.
- A database that reached format 6 before 2026-12-04 does not open: its seals are under the hash rule of format 5 and its events tables lack the column of the group. Format 6 is not released, and no conversion is written for it.

## Entities with hidden parts

Two entities hold fields the browser never receives, so a client cannot state them whole:

| Entity | Hidden part |
|---|---|
| `User` | `authentication`, `password_hash` |
| `Secret` | `sealed` |

Proposed here: split each into an entity the user sees and one it does not, such as the user and its credentials, or the secret and its sealed value versions. A generic write then always carries an entity the author can see in full, and the stored body stays the author's body. This is the pressure point named in [Entities with parts of different visibility](entity-state-trees.md#entities-with-parts-of-different-visibility).

Until the split, secret rename, move and delete and account rename stay on their own endpoints, or the server carries the hidden part from the stored version.

## Cascades as reactions

Three writes derive a set of entities from a user's single decision. Proposed here: each becomes one mutation by the user, and the cascade a reaction of the primary in the same block, the way the scheduler's rules run now.

| Decision | The user's mutation | The reaction |
|---|---|---|
| Evict a node | Node status `EVICTED` | System deployments on the node deleted, instances finalised with status tombstones, node status tombstone, machine keyslots deleted, chunks deleted or marked not local, ACME attempts updated |
| Reject a user | User deleted | The user's sessions and agent sessions deleted |
| Replace credentials | Credentials updated | Every session of the user revoked |

The user signs what it decided. The primary signs what follows from it, which a verifier checks against the rules of core.

## Landscape

The 84 writes surveyed on 2026-12-03, grouped by how they fit.

### A. Plain entity writes

The resulting entity is the whole change. About 45 endpoints.

| Area | Endpoints |
|---|---|
| Deployments | Create, update (`version_only`, `running_only`, `spec`, `restart`), delete |
| Policies | Create, update and delete of network policies, space domain policies and node access policies |
| Access | Create, update and delete of grants and grant templates |
| Spaces | Create, update, delete |
| Directories | Create, rename, move within a space and delete of vault and asset directories |
| Plain values | Create, set, rename, move within a space, delete |
| Secrets and assets | Rename, move within a space, delete (secrets wait on [Entities with hidden parts](#entities-with-hidden-parts)) |
| Nodes | Rename, drain |
| Cluster | Settings update (with a check of the listeners before the write and a rule on the change), Nix store reset (with an effect after the block) |
| Users and sessions | Account rename (waits on the user split), invite revoke, recovery revoke, user session revoke, agent session revoke |

### B. Several mutations in one write

The client already knows the full set: the server requires today that the client's referrer list matches its own. About 6 endpoints.

| Endpoint | Mutations |
|---|---|
| Deployment move | Clone in the destination, referring deployments and network policies rewritten, delete of the source |
| Cross-space move of a secret, plain value or asset | Clone, referring deployments rewritten, delete |
| Secret or plain value set with `update_referencing_deployments` | The value, and each referring deployment repinned |
| User approve | User status, and a grant for each grant given |

A cross-space secret move re-seals the value under the clone's id, so it waits on the secret split or a sealing hook.

### C. Cascades

Evict, reject, and credential replacement. They join group A once the cascade is a reaction (see [Cascades as reactions](#cascades-as-reactions)).

### D. Content the client cannot produce

| Endpoint | Path |
|---|---|
| Asset upload | Splits in two: a content upload that is not logged and returns the storage key, SHA-256 and size; then a generic `Asset` create or update naming them. The server checks the content is stored |
| Secret generate | The client generates the value |
| Secret create and set | The server seals the value with the master key and binds the id. A plaintext side input to a sealing hook, or its own endpoint. With two-key secrets the client seals, and these join group A |
| Root key rotate | Its own endpoint. The key is generated and returned once |
| Secrets unlock | Its own endpoint. Writes `machine.key` |
| Password change | Its own endpoint. A proof of the current password, and the hash computed on the server |

### E. Protocols

Proofs, authors other than the session's user, and secrets returned once. About 20 endpoints, which stay their own:

- password login, passkey login start and finish, passkey register start and finish;
- invite accept, recovery redeem;
- root admin create and recover (authored by the root key);
- invite create and recovery create (the token is minted inside the write and returned once);
- agent session request start, pickup, approve and create (request and pickup are authored by the primary);
- node enrollment accept (signs the node's certificate request, and pushes to a waiting session);
- passkey delete (on hidden user fields until the user split).

## What stays its own endpoint

- Group E.
- Root key rotate, secrets unlock, password change.
- Asset content upload, as a content step before the generic write.
- Secret create and set, until a sealing hook or two-key secrets.

## Open points

- The form of a placeholder in the request. The form that is built is the assistant's choice.
- The split of `User` and `Secret`: the entity names, and where the value version of a secret lives.
- The shape of a refusal: one list of refusals for each mutation, as a move returns today. Since 2026-12-05 every operation is refused with a list (`OperationError.Refusals`), and the group of entity writes stops at the first.
- Whether the move preview stays an endpoint, or becomes a dry run of the generic write.
- The [open points of the groups](#open-points-of-the-groups) and of the [explicit defaults](#explicit-defaults).

## Inconsistencies found

Found by the survey on 2026-12-03. Item 1 was checked in the code. Each is a case of a rule that one place would decide once.

1. **A value set with `update_referencing_deployments` rewrites deployments without checking update permission on them and without validating their spec.** `PostV1PlainValuesSet` (`webuihandler/plain_values.go`) checks update on the value only. The secret set follows the same path. A move checks both. A user who can update a value can repin a deployment it cannot update. Fixed for a plain value: the write runs the rules of a deployment write on each repinned deployment. The secret set is unchanged.
2. **A value set repins only environment references.** A move rewrites ingress certificate references and asset mounts as well.
3. **An asset delete does not check references from the cluster settings.** A secret delete and a plain value delete do.
4. **A space create does not check that the name is unique.** Fixed: the name of a space is a key of the `Name` index.
5. **The grants stored on an invite are never read by the server.** An approve takes its grants from the request.
6. **`expected_block_seq` is optional and present on about 10 endpoints.** Fixed for the entities of the write, where the version is required.
7. **A same-space secret move skips the check that the secret store is unlocked.** A rename checks it, though neither re-seals.
8. **Responses differ by endpoint:** a `BlockFrame` receipt, the bare entity (spaces, directories, settings), or empty (deletes). The write answers with a receipt for every kind. The settings endpoint still answers with the settings.
