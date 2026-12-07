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
| A law has one of four levels, by what it reads: value, instance, entity, global. The definition is the one of `../e2edesign` | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06. The data model states its laws by level, the docs name the built checks by level, and a rule of the write returns the identity of its law |
| A refusal names the law by its numbers and the paths into the written value. The value laws and the identities of every law are in `apigen`. The engine holds the instance, entity and global laws. A group has rules of its own. The engine answers access for a read | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06 as the end state wanted. Built on 2026-12-06 for the one write, but for access for a read ([The classes as built](#the-classes-as-built)). The other writers are the next phase |
| The HTTP status is 200 or an IO error, and the errors of the API are in its own protocol | [The classes as built](#the-classes-as-built) | Stated by the user on 2026-12-06. Built for `/v1/write`, which answers a `WriteReply`. Every other endpoint answers an `ApiErr` |
| The generated validation of the mux goes. The value laws are written by hand and called explicitly | [The classes as built](#the-classes-as-built) | Stated by the user on 2026-12-06. Built for the one write. The mux runs the generated validation for every other endpoint |
| A refusal of the caller's admission is a rule of the operation group | [The classes as built](#the-classes-as-built) | Stated by the user on 2026-12-06. Built: rules 42 to 45 of a write of the cluster settings, checked by the caller before `Submit` |
| A write enforces what depends on the state alone. A check of what is outside the state, such as the repository of a Nix source or the content of a certificate secret, is a request of its own that changes nothing, which a client calls as a help to the user or before a submit | [Checks beside a write](#checks-beside-a-write) | Stated by the user on 2026-12-06. Built that day for the two checks of a deployment. The settings rules stay, on the user's word to leave what is not clearly the same case |
| The data model is the specification, and the engine holds a materialised state that must be able to produce the state tree at a recent block | [Laws by level](#laws-by-level) | Stated by the user on 2026-12-06 |
| The engine owns every cache and index a check reads | [Indexes](#indexes) | Agreed. Built for the laws of the write, with the walks and caches the section lists left |
| The server changes no field inside the signed input. A body that is not in normal form is refused | [Normal form](#normal-form) | Decided by the user. Built |
| A write of a secret states its raw value, and as a special case the server seals it. An intermediate state until secrets are wrapped twice | [The certificate of an ACME attempt](#the-certificate-of-an-acme-attempt) | Stated by the user on 2026-12-06. Built for the certificate of an ACME attempt, with a field of its own for the stated value, which the assistant chose |
| A rename of a secret and its move inside its space are one operation group with logic of its own: the write states the secret with no value, and the pathway carries the sealed value the state holds. A create and a set of a secret, and the primary's internal secrets, state the value, which the engine seals. The move of a secret to another space is a group of its own, and the certificate of a hostname is not deleted when its last route goes | [The value and the place of a secret](#the-value-and-the-place-of-a-secret) | Agreed on 2026-12-06: the user asked whether a rename and a move could each be a group with custom logic, the assistant proposed one group for both, and the user agreed and asked for the create, the set and the internal secrets with it. The move group and the kept certificate were stated by the user later that day. Built that day, with the choices of the section not confirmed |
| The fields no viewer receives are not sent. Once writes are signed a client receives the hash of each, so an update can be a patch signed over the state that results. Until then a specialist operation group takes these cases | [Entities stated without what no viewer receives](#entities-stated-without-what-no-viewer-receives) | Stated by the user on 2026-12-06. Built as an interim: the group of viewed updates and the group of user approval, in a form the assistant chose |
| A write that an internal component of the primary triggers (the certificate manager, the scheduler, housekeeping) stays an operation of the queue and does not move to `Submit` | [Writers that stay operations of the queue](#writers-that-stay-operations-of-the-queue) | Stated by the user on 2026-12-06. Which writers it covers was counted by the assistant |
| An endpoint outside `POST /v1/write` is not a write outside `Submit`. A request that needs work of its own in the handler, such as checking the token of a link that carries no session, keeps its endpoint and submits a write | [node-writes-on-submit-plan.md](node-writes-on-submit-plan.md) | Stated by the user on 2026-12-07. The plan for the accept and the reject of a request for enrolment, the eviction and the report of a node is that note |
| Replay and verification is a mode of its own, apart from live writing. A verifier works at the granularity of a write and checks that the state it leaves breaks no law. It does not check that the scheduler's logic was applied exactly | [Replay and verification](#replay-and-verification) | Stated by the user on 2026-12-07. Not built, and not an immediate goal. A pathway as complete, check and apply is not adopted |
| A write whose mutations the primary computes ends as a write its author states and signs, or as a write of the primary. The chunk records are writes of the primary | [A write its author did not state](#a-write-its-author-did-not-state) | Stated by the user on 2026-12-07. The chunk records are built so. The other cases are listed and wait for signatures |
| The client puts a deployment spec in normal form, and the server checks that it is | [Normal form](#normal-form) | Decided by the user on 2026-12-04. Built |
| A write that changes nothing is refused | [Normal form](#normal-form) | Decided by the user. Built for the write. The endpoints that keep a request of their own answer success |
| A default of the cluster settings is written. A field is absent only when nothing is used in its place, or when a later release added the setting and no write has stated it yet | [Explicit defaults](#explicit-defaults) | Decided by the user on 2026-12-04. It replaces the implicit default agreed on 2026-12-03. Built |
| Cascades as reactions, the entities split by visibility | [Cascades as reactions](#cascades-as-reactions), [Entities with hidden parts](#entities-with-hidden-parts) | Proposed. Not confirmed. Not in this phase |

## Built

The phase of 2026-12-03 built the write and moved the pages to it. The phase of 2026-12-04 built the operation groups, moved deployment create and update and the cluster settings to the write, and made the moves of a deployment, a plain value and an asset writes of a group each. [The one write](../engineering/api.md#the-one-write) states the groups, the entity types and kinds the write takes, its rules, its phases and its laws, and [Space moves](../engineering/api.md#space-moves) states the move groups. `frontend/src/state/write.js` is the write as the pages use it ([frontend.md](../engineering/frontend.md)).

- The endpoints of group A of the [Landscape](#landscape) are removed, but for the ones listed under [Not built](#not-built).
- The API had 106 routes before the two phases. 42 are removed and `/v1/write` is added, which leaves 65. 36 of the 65 write.
- `expected_block_seq` remains on the endpoints that keep a request of their own: node evict, and enrollment accept and reject.

The 36 routes that write, as the two phases left them. Since 2026-12-06 the asset upload is a content upload that writes no entity ([The content of an asset](#the-content-of-an-asset)):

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
| The approval of a user | The status of the user and a grant for each grant given. Built on 2026-12-06 as group 14 |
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
| Admission | Two checks: the repository of a Nix source and the content of a certificate secret (`deployments.Admission`), and the preparation of a settings write. The handler makes the first only for a mutation the caller holds the permission for, because admission now runs before the engine checks permissions. The first went on 2026-12-06 ([Checks beside a write](#checks-beside-a-write)) |
| `Reaction` | Not built. The handler does what follows a write, after `Wait` |
| The kinds of a refusal | Invalid, denied and stale, derived from the error of the refusal. No IO kind: a storage error stops the process |
| The moves | The three move groups run in `Submit`, with the permissions, the refusal for a setting that names the value, and the validation of the referrers inside the operation. The guard of the handler against a write between its permission check and the move is gone, and so is `expected_block_seq` in a stated move |
| The move of a secret | Stayed a write operation of the queue, because the secret manager seals the clone. Since 2026-12-06 it is a group, and the engine asks the manager to seal the clone ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)) |
| The preview of a move | A read under the read lock of the engine. The preview of a secret is still a queued operation that writes nothing |
| The wait of the handler | With a context that is not the request's, so what follows the write always runs |
| The other writers | Every writer that is not `POST /v1/write` still hands the engine a function (`QueueOperation`, `state.Write`). Since 2026-12-06 the writes of a node, of a secret and of the entities with hidden fields run pathways, and the writers of the primary's own stay on the queue by decision ([Writers that stay operations of the queue](#writers-that-stay-operations-of-the-queue)) |
| The access service | `domain/authz` became `domain/grants`, the service a handler asks. The rule functions moved to `lib/authz` |

What still feels awkward, raised by the assistant:

- The engine has two ways in, and the second holds its rules outside the engine. The user's statement names `Submit` as the one way in.
- Admission runs before the permissions are checked, so the handler asks the access service first, for the deployments alone. The engine then checks again.
- `lib/laws` holds three things: the indexes, the refusals, and the value and instance laws. The rules switch on the type of the entity and call three other rule packages. The errors a refusal maps to are spread over those packages and `state`.
- A refusal of the engine is a Go error that a handler maps to a wire error by comparing sentinels. Some rule packages return wire errors (`apigen.ApiErr`) directly.
- The node of the primary holds every permission as an author. A handler of a test with no access service writes as that node.
- Two caches hold the rules of the grants: the engine's and the access service's.
- The asset operation lock is outside the engine, and the handler brackets a write of entities that states an asset or the cluster settings with it. Rule 5 and rule 42 read the content store, which is outside the state. Since 2026-12-07 the move of an asset holds no lock: a version names the storage key before the move and after it.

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

Proposed by the assistant on 2026-12-06 and not confirmed, beyond the two points the first two lines settle. Built that day as proposed ([api.md](../engineering/api.md#the-reply-of-a-write)):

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

### The rules of the code against the laws

Made by the assistant on 2026-12-06, as the step before any code. The user asked for the prose laws. The class of each rule and the cut of each law are the assistant's and not confirmed.

Every refusal that a write through `Submit` can get was read from the code: 221 rules, in `lib/deployrules`, `lib/authz`, `lib/laws`, `lib/clustersettings`, the policy packages and `state`. Each rule got one class:

| Class | A rule is of it when |
|---|---|
| Malformed | It is of the type of a value and not of its content: a union with no alternative, an enum value that is not a case, a header that does not fit its kind |
| Value, instance, entity, global | It is true of every valid state, at the level that what it reads gives |
| Access | It reads the grants of the author, or it is that an entity the write names or adds a reference to exists |
| Stale | It is the version of an update or a delete |
| Group | It is a rule of the operation and not of the state: other writers do what it refuses, or it reads what is outside the core stream |
| Admission | The caller checks it before `Submit`, since it reads what is outside the state: the content of a secret, a repository, the sockets of the host |

How the cases that could go either way were classed:

- **A rule that the primary's own writers break is no law.** No deployment of a user is in space 0, no write of a user states a built-in, and no user deletes or names an internal secret. The first and the last are access, and the second is a rule of the group. The two rules of the self deployment that hold of every state (it runs, and it is not restarted) are laws.
- **A rule on what one operation may change is a rule of the group.** An entity write changes the name and the status of a node, and the key and the directory of an asset. Other writers change the rest, so no law fixes it.
- **A precondition that reads the reported stream is a rule of the group**: the delete and the move of a deployment that must be stopped.
- **A reference to a missing entity is access. A reference to a missing version is a law** (`version_exists` on the three reference types), since an author who may view the entity may know its versions.
- **Normal form has no identity of its own.** Each rule of the normal form is the law of its value: a clean path, a trimmed key, a canonical hostname, a sorted list. `NotNormalErr` goes, and the check says which law broke.
- **The same rule inside one value and across instances is two laws**, since the level is part of the identity: the routes of one deployment are distinct (value), and the routes of the deployments of a node are distinct (entity).
- **A rule that two types hold from two sides is one law** in the law group `deployment_and_scheduling@G2`: `placements_allowed`, `published_hostnames_allowed` and `listeners_not_reserved`. A deployment write that breaks one lists it with a path, and a policy or settings write lists it under its record with no path.
- **A bound that a reference check makes redundant gets no law**: a space id of 16 bits, a deployment id that fits an address, an id that is not 0.
- **A law that must name space 0 or space 1 is prose**, since a law of the language cannot name an instance.

The data model gained 100 laws, 73 of them as prose, with no change to an identity it had, and lost one with the decisions below. `core` now states 242 laws (128 value, 50 instance, 36 entity, 28 global) and implies 90. A law marked \* is prose.

| Owner | Laws added |
|---|---|
| `Deployment@R1` | value: `running_needs_version@5`, `issued_names_in_own_zone@6`\*, `listen_node_is_own_node@7`\*, `self_stays_running@8`\*, `internal_image_reserved@23`\*, `protected_host_paths_reserved@24`\*; instance: `self_not_restarted@9`\*, `version_cleared_on_source_change@10`\*; entity: `address_refs_in_reach@11`\*, `mount_sources_in_reach@12`\*, `volume_held_once@13`\*, `host_port_forwarded_once@14`\*, `forward_and_ingress_ports_disjoint@15`\*, `route_claimed_once@16`\*, `one_kind_per_hostname_on_node@17`\*, `cert_source_per_hostname@18`\*, `acme_method_per_hostname_in_cluster@19`\*; global: `issued_addresses_are_own@20`\*, `stopped_after_write_on_draining_node@21`\*, `pinned_values_in_reach@22`\* |
| `Node@R3` | value: `primary_not_drained@1`; entity: `node_name@2` |
| `PlainValue@R5` | value: `not_in_system_space@4`\* |
| `NetworkPolicy@R7` | global: `peers_in_different_spaces@1`\* |
| `Space@R8` | instance: `builtin_space_not_updated@2`\*, `builtin_space_undeletable@3`\* |
| `VaultDirectory@R10` | value: `not_in_system_space@5`\*; entity: `no_parent_cycle@6`\* |
| `AssetDirectory@R11` | value: `not_in_system_space@5`\*; entity: `no_parent_cycle@6`\* |
| `AuthzGrant@R13` | instance: `fixed_after_creation@5` |
| `NodeAccessPolicy@R23` | instance: `builtin_read_only@3`, `builtin_undeletable@4`, `fixed_after_creation@5` |
| `AuthzUserSelector@C13` | value: `users_distinct@3`\* |
| `ContainerSpec@C16` | value: `nix_version_is_commit@2`, `readiness_env_key_reserved@3`, `readiness_only_with_rollover@4` |
| `CrossDeploymentMount@C18` | value: `permission_read_write_or_read_only@1` |
| `NetworkingConfig@C19` | value: `port_forwards_distinct@3`\*, `passthrough_routes_distinct@4`\*, `https_routes_distinct@5`\*, `one_kind_per_hostname@6`\*, `acme_method_per_hostname@7`\* |
| `NodeSelector@C26` | value: `max_256_values@3`\*, `sorted_unique@4`\* |
| `NodePermissionSelector@C27` | value: `max_256_values@3`\*, `sorted_unique@4`\* |
| `DomainSelector@C31` | value: `max_256_values@3`\*, `sorted_unique@4`\* |
| `IPv4Prefix@C32` | value: `no_host_bits@2`\* |
| `IPv6Prefix@C33` | value: `no_host_bits@2`\*, `not_ipv4_mapped@3`\* |
| `SecretRef@C34` | global: `version_exists@1`\* |
| `PlainValueRef@C35` | global: `version_exists@1`\* |
| `AssetRef@C36` | global: `version_exists@1`\* |
| `NixImageBuild@C39` | value: `repo_not_empty@1`, `flake_path@2`\*, `target_is_local_selector@3`\* |
| `RemoteImage@C40` | value: `image_not_empty@1`, `not_internal_image@2`\* |
| `ContainerRuntime@C41` | value: `command_args_normal@1`\* |
| `DefaultVolumeMount@C42` | value: `container_path_clean@1`\* |
| `HostMount@C43` | value: `permission_read_write_or_read_only@1` |
| `AssetMount@C44` | value: `permission_read_only_or_execute@1` |
| `IssuedTLSMount@C45` | value: `no_extra_names_with_ca_only@1`, `extra_names_max@2` |
| `PortForward@C46` | value: `ip_filter_distinct@1`\* |
| `IpFilter@C47` | value: `deny_not_supported@1` |
| `IngressListen@C48` | value: `addresses_distinct@1`\* |
| `TlsPassthroughConfig@C49` | value: `host_port_not_reserved@1` |
| `HttpsConfig@C50` | value: `path_prefix_normal@1`\* |
| `Scheduling@C51` | instance: `restart_moves_by_one@1`, `restart_needs_running@2` |
| `NodeAccessSelector@C52` | value: `spaces_max_256_values@1`\*, `spaces_sorted_unique@2`\* |
| `SpaceDomainSelector@C53` | value: `spaces_max_256_values@1`\*, `spaces_sorted_unique@2`\* |
| `ClusterSettings@C54` | global: `a_web_listener_enabled@1`\*, `listen_addresses_valid@2`\*, `web_listeners_differ@3`\* |
| `BoolSetting@C55` | global: `referenced_value_is_bool@1`\* |
| `Name@S6` | value: `trimmed@3`\* |
| `FileName@S7` | value: `trimmed@5`\* |
| `Hostname@S8` | value: `canonical@3`\* |
| `Label@S11` | value: `not_empty@1`, `trimmed@2`\* |
| `Identifier@S12` | value: `max_length@1`, `lower_snake@2` |
| `EnvKey@S13` | value: `not_empty@1`, `trimmed@2`\* |
| `ContainerPath@S14` | value: `clean_absolute@1`\* |
| `HostPath@S15` | value: `clean_absolute@1`\* |
| `IssuedName@S16` | value: `not_empty@1`, `max_length@2`, `plain@3`\* |
| `DomainPattern@S17` | value: `hostname_or_wildcard@1`\* |
| `deployment_and_scheduling@G2` | global: `placements_allowed@2`\*, `published_hostnames_allowed@3`\*, `listeners_not_reserved@4`\* |
| `access@G4` | global: `admin_remains@1`\* |

The types that changed with the laws: seven scalars are new (`Label` for the name of a space and of a node, `Identifier` for the name of a grant, a template and an argument, `EnvKey`, `ContainerPath`, `HostPath`, `IssuedName`, `DomainPattern`), `Ingress.hostname` is a `Hostname`, `name` joined the fields of a deployment that never change, and `RunnerStatus` of the `reported` module gained `crash_reason`, which the proto had alone.

The rules of a group, for a `GroupRejection`. The numbers are given with the constants in `apigen`.

| Group | Rule | Reads |
|---|---|---|
| Entity writes | The group takes the type and the kind of each mutation | The request |
| Entity writes | A create states no built-in (a grant, a grant template, a node access policy) | The request |
| Entity writes | A create of a deployment states no volume id | The request |
| Entity writes | An update changes the entity | The state |
| Entity writes | An update of an asset changes its key and its directory alone | The state |
| Entity writes | An update of a node changes its name and its status alone | The state |
| Entity writes | An update moves the status of a node from a member status to normal or draining, and the status of the primary's node not at all | The state |
| Entity writes | A deployment is deleted once it is stopped, or while its node has no connection. A system deployment is deleted only while its node has no connection | The reported stream |
| Every move | The mutations are a clone with a source, the updates of the referrers and the delete of the source | The request |
| Every move | The destination is not the space of the source | The state |
| Every move | The referrers stated are the referrers the state holds. The rejection names them | The state |
| Every move | The mutations stated are the mutations the move derives | The state |
| Move of a deployment | The destination is not space 0 | The request |
| Move of a deployment | A system deployment is not moved | The state |
| Move of a deployment | The deployment is stopped and each instance of it has reported stopped | The reported stream |
| Move of a plain value | Every deployment that pins the value pins its current version. The rejection names the others | The state |
| Move of a plain value | A value that a cluster setting names stays in the default space | The state |
| Move of an asset | The store of this machine holds the content | `asset_store` |

The reasons of a `Malformed`: the group is unknown, the write holds no mutation, a header does not fit its kind (a delete with a body, a create with an id or a version other than 1, any other kind with no id or version), a body does not decode or is of another type or id than its header, an entity is named twice, and a value is not of its type.

Where the code and the data model disagreed, and what holds now. Stated by the user on 2026-12-06: the assistant's recommendation for each row, and for the last row that the delete is refused. The recommendations are the assistant's.

| Subject | The data model said | The code does | What holds |
|---|---|---|---|
| Readiness and rollover | A rollover states a readiness signal | A rollover may state none, and any other strategy must state none | The code. The law of the model is removed, and `readiness_only_with_rollover` stays |
| A deny of the access kind | `AuthzRule@C3.1` and `AuthzTemplateRule@C4.1` also refuse a deny that reaches the access kind through `all_entity_types_excluding` | The exact list alone is checked | The model. The check of the code gains the other list |
| `IpFilterMode.Deny` | A case of the enum | Refused | Both: the case stays, and the law `IpFilter.deny_not_supported` refuses it |
| Lengths | `Name` (64) and `FileName` (255) count characters | The hand-written checks count bytes | The model |
| Two siblings at the root of a space | The `unique` laws hold an optional directory, and `../e2edesign` leaves open whether two absent values collide | Two root siblings with one key are refused | The code. The tool needs absent values of a `unique` tuple to collide, which is a point for `../e2edesign` |
| A running deployment with no version | Refused on every write | Checked for a Nix source on every write, and for any other source on an update alone | The model |
| The end of a port range | A `Port`, so at least 1 | The hand-written rule reads 0 as a single port, and the generated validation refuses it | The model |
| An enum value of 0 | No enum had one | Read as accepted for `upgrade_strategy`, `backend_protocol` and the ACME `challenge`. That reading was wrong: the hand-written rules accept 0, and the generated validation of the request refused it before them | The model. The three enums gained `Unspecified@0` on the recommendation and lost it again while building, when the generated validation was found to refuse 0. A 0 is a value that is not of its type |
| `HttpsConfig.flush_interval_ms` | A `PositiveU32` | Not checked. A set 0 reads as absent | The model, so that absent has one form |
| A deployment that a network policy names | The implied law refuses its delete | The delete passes, and the policy stays with a peer that resolves to nothing | The model. Stated by the user |

Left as they are: the sorted lists of at most 256 values hold for the selectors of the two policy types and not for a grant, and no write checks the network prefix or the id the primary gives a space.

Changed by the assistant while building, and not confirmed: two value laws were false of the system deployments, which the primary writes. `RemoteImage.not_internal_image` and `HostPath.not_protected` are removed, and the deployment states them where the exemption can be read: `internal_image_reserved@23` and `protected_host_paths_reserved@24`. `core` states 242 laws as before.

Open after this step:

- **The last admin.** `admin_remains` is stated as a global prose law in a law group of its own (`access@G4`). It is a rule of a change of the whole state, since a cluster may hold no admin, and no level is that. A precondition of the group is the other form.
- **A network policy after a move.** `peers_in_different_spaces` holds of every state now that a space is fixed for life. The move of a deployment rewrites the policies that name it to the clone in another space, which can make the two peers of a policy one space.
- **Admission.** Stated by the user on 2026-12-06: a refusal of the caller's admission falls under the rules of the group in the end. It is a precondition of the operation that reads what is outside the state, as the two rules that read the reported stream and `asset_store` are, and the difference is that the caller checks it before the queue. So an admission refusal is a `GroupRejection` with a rule of its own, which the caller makes, and the reply of the write needs no other place for it. The admission of a mutation runs only when the author may write it, so it answers nobody else. Built on 2026-12-06 as rules 40 to 45, of which 40 and 41 went the same day ([Checks beside a write](#checks-beside-a-write)). Open: the caller checks admission before `Submit`, so an admission refusal is answered ahead of a refusal the engine would give another mutation of the write.
- **`AuthzEntityRef`.** The tool lists no `exists` law for the deployment it names, and the code checks none.
- **The owner of a shared law.** The three laws that two types hold are in the law group of deployments and scheduling. A group of their own for each is the other form.

### How the built code stands

| Point | Built |
|---|---|
| The owner of the index | The engine. `state.Trees.Laws` is built with the trees at an open and folded from each applied mutation |
| The shape of the index | One map of keys to holders for every kind (`laws.Index`), with two keys that have no holder and mark a law that walks the state. The references of every type come from `CoreEntity.References()` |
| The value laws | `CoreEntity.CheckValue` in `apigen`, written by hand, with a path for each violation. `Engine.shape` calls it in `Submit`, on the goroutine of the caller. The one write runs no generated validation |
| The instance laws | `laws.Change` in `lib/laws`, called by the engine. It holds the rules of the group on a change beside them |
| A refusal | A typed error of `apigen` for each class, which wraps the sentinel or the `ApiErr` the rule returned before. `OperationError.Rejection()` states it as the message of the reply |
| The rules of a group | `GroupRule`, 24 rules with a number each. The caller makes the six that read outside the state |
| Access for a read | Outside the engine: `grants.Service` and `viewscope`, with a cache of the rules beside the engine's |
| Who checks laws | The pathways of `Submit`. Every other writer hands the engine a function and holds its rules outside it |
| The minimum materialised state | The entity tables of the SQLite file, written in one transaction with the block. `asset_store` is outside the log and outside this state |

### The classes as built

Built on 2026-12-06, on the user's go-ahead for the recommendations. [api.md](../engineering/api.md#the-reply-of-a-write) states the reply, the classes, the reasons, the rules and the order, and [frontend.md](../engineering/frontend.md) how the browser reads a refusal.

Chosen by the assistant while building and not confirmed by the user:

| Choice | What was chosen | The other form |
|---|---|---|
| The reply | `WriteReply` is a union of the receipt and the `OperationError` | A status field beside an optional body |
| The request type of the rpc | `WriteRequest`, with `cp.go_unvalidated`. The user approved the option on 2026-12-06 and it was added to `cleanproto` that day, released as v1.26.0, which `api-contract/proto_generate.sh` pins. The name of the option is the assistant's | `cp.Empty` with the body decoded by hand, which the first build of the reply used |
| A body that does not decode | Answered by the mux as for every endpoint: a 500 for protobuf, a 400 for JSON | `Malformed` with a reason of its own, or a 400 from the mux for protobuf too, which is a change of `cleanproto` |
| The limit of 4096 mutations | Gone with the generated validation. The 20 MB of a body bounds a write | A reason of `Malformed` |
| The class of an error with refusals of several classes | The first in the order malformed, access, stale, group, law (`OperationError.Rejection()`) | The class of the first refusal found |
| What a refusal holds | Every refusal of the answering class. A group rejection is of its first rule | The first refusal alone |
| An author that writes no group | An `AccessRejection` with no item | A reason of `Malformed` |
| The numbers of the admission rules | 42 to 45, in one sequence with the rules of every group. 40 and 41 were the two checks of a deployment, removed the same day before any release | A range for each group |
| When admission is skipped | For settings that do not validate, or that the author may not write. The engine refuses each | Admission after a dry run of the engine |
| A delete of a referred entity | One violation for each `exists` law among the references that name it (`View.stillNamed`), with no path, since the place is in another entity | The entities that name it, in the refusal |
| A refusal with no class | Answered as the API error it was before the classes. The tests of the handler fail when a write of a test gets one | A sixth class |
| The text of a refusal | The browser states a sentence for each class, reason and rule, and names a law by its name in the data model. An access refusal begins "Access denied" | Text for each law |
| The legacy value rules | `laws.Shape` and `deployrules.CheckShape` stay, called by tests that compare them with `CheckValue` | Removed with those tests |
| Logging | A refused write is logged at the info level | No log line |

What a client of `/v1/write` outside the browser must change: the body of a 200 is a `WriteReply` and not a `BlockFrame`, and a refusal is a 200. An agent session that posts a write reads the new reply once its cluster runs this change.

Not built:

- **Access for a read** answered by the engine (`grants.Service` and `viewscope` stay).
- **The other writers and endpoints.** Stated by the user as the next phase. What is left of them is in [Writers that stay operations of the queue](#writers-that-stay-operations-of-the-queue).
- **The law indexes as structures of their own.** `laws.Index` is one map for every kind, in `lib/laws`.
- **The end-to-end cases** read no class. They pass on the text of a refusal ("Access denied") and on the status of the request. They were not run against this change.

Open points, found while building:

- **A refusal that names no mutation.** An access refusal of a move states the mutation 0 in its item. The move reads its permissions for the move as a whole.
- **Refusals with no class.** Reported by the forks that converted the rules, and not reached by a test: the reserved listeners when the stored settings do not validate (`View.reservations`), a volume held twice with no holder that the write states, and a settings value that is absent where `clustersettings.Validate` requires it.
- **A network policy has no kind of its own.** A policy that does not exist is refused as `view` on a space.
- **The placements law has no path** when a deployment write causes it.
- **A cluster may hold a network policy whose peer names a deleted deployment**, since the delete passed before this change. The law is checked for the keys a write makes dirty, so such a policy stays until a write touches the reference. No database copy was checked for one.
- **A reference is checked twice** where a type states its own check beside the index: a user of a grant, and a pinned value of a deployment.
- **The data model**, from the forks: `AuthzEntityRef` has no `exists` law; `Deployment.space_id` and the space references are not a `SpaceNumber`; `TlsPassthroughConfig.host_port` accepts 0; `IssuedName.max_length` counts characters where the code counted bytes; `DomainPattern` bounds the name after `*.` at 253; `self_stays_running` reads the identity of a system deployment, which a value law cannot name.

### Checks beside a write

Stated by the user on 2026-12-06, after the classes were built:

- The system must cope with a repository or a certificate that is wrong after a write: a branch is deleted, a token expires between the save and the schedule. So a check of such a thing at the write guarantees nothing, and its reason is the experience of the user.
- Such a check is a feature of the frontend. It is a request of its own that changes no state. The frontend calls it as a help to the user, or calls it on a submit and stops the submit when it does not pass.
- The write path enforces what depends on the state alone: that a flake path is not empty and has the right form, and not that the repository holds it.
- The certificate check needs `reveal` on the secret. Agreed by the user, proposed by the assistant: the answer tells a caller what a secret holds.
- What is not clearly the same case is left.

Built that day:

- Rules 40 and 41 and `deployments.Admission` are removed. A write of a deployment reaches no repository and opens no secret.
- `POST /v1/secrets/check-certificate` answers whether a version of a secret is a certificate that a hostname can serve. `POST /v1/repos/validate` existed and is the check of a source.
- The deployment editor already stopped a save on a source its checks rejected. It now asks for the certificate check before it writes a spec.
- A node finds a wrong certificate when it prepares the instance.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The certificate problem in the editor | The first submit stops and states the problem. A second submit with the same problems saves anyway | A hard stop, as the source check is |
| A certificate check that cannot be made (no `reveal`, the secrets locked) | Finds no problem, and the editor says nothing | A notice that the certificate was not checked |
| The source check in the editor | Left as it was: a rejected source stops the save with no way past, and a running deployment needs a checked source | The same save-anyway as the certificate |
| Where a node finds a wrong certificate | The inputs stage of the preparation fails, for a new preparation alone. The rollup is failed, so a rollover keeps the version before it | A status of the route beside a running instance |
| What fails on a node | A value that is no certificate and key, and a certificate that does not cover the hostname. An expired certificate is served | Expiry fails too |
| The answer of the check | A result of four values and `not_after` | The names the certificate covers as well |
| The numbers 40 and 41 | Left free. No release held them | Reserved |

Not the same case, and left:

- **Rules 44 and 45**, the web certificate and the listeners of a settings write. They keep a settings write from making the web UI unreachable, which the UI could not then repair. The same principle would have the primary keep its last working listener when a new one fails.
- **Rule 42**, the large assets all local before the storage target changes. It is a precondition of the integrity of the asset store.
- **Rule 43** exists because rule 44 reads a secret.

A survey of the other writers for a check that reads outside the state found none of this kind. It found a rename of a secret refused while the secrets are locked (`secrets.Manager.Rename`), though a rename encrypts nothing. That is a gate with no reason and not a check of this kind, and it is left.

### The content of an asset

The first of the long tail of writers outside the write, taken on 2026-12-06 with signed writes in mind: what an author signs is the `Asset`, which states the hash, the size and the storage key, and not the bytes.

Stated by the user:

- An uploader is not forced to know the size and the hash before the request. Content can be streamed from somewhere else.
- The flow: the client uploads the content and receives the key, the size and the hash, and then writes the create or the update of the asset, which is the signed part.
- The storage key is random, and that is enough for the rule that an author names content it uploaded or was shown.

Agreed in the discussion, proposed by the assistant:

- The upload is not logged and writes no entity. The write is refused unless the store holds a row of that key with that hash and that size.
- `storage_key` stays a field of the entity. A key derived from the hash and a record of each uploader were considered and withdrawn.
- The client hashes on its side and compares with the answer, so the asset it signs names the bytes it sent and not what the primary says it received.
- Content the store holds is not stored twice. The upload is answered with the key that is there.

Built that day ([api.md](../engineering/api.md#the-content-of-an-asset), [assets.md](../engineering/assets.md)):

- `POST /v1/assets/content` in place of `POST /v1/assets/upload`. An `Asset` takes a create and an update of its content through the group of entity writes. Rule 5 of the group is the check against the store, in place of the rule that the content of an asset is fixed.
- The upload stages and hashes with no lock held.
- The start of the process removes the staging rows alone. Before, it removed every row that no asset named, which would now remove content between its upload and its write.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| Who may upload | A user who may create or update an asset in at least one space | Any user with a session, or a space stated on the upload and checked |
| Where the check of the store is | Inside the engine, in the `Context` of the asset type, as rule 29 of a move reads the store | Admission in the handler, as the settings rules are |
| The check as a rule | A rule of the group (5) | A law of the data model |
| A row that a second upload of the same content finds | Its `created_at` moves to now, so the grace starts again | A column of its own for the last upload |
| The grace | 24 hours, the value that was there | A shorter time, or a setting |
| A free name for a file the picker uploads | Picked by the browser from the names it holds (`freeAssetKey`). `unique_key` of the upload is gone, and a name taken since then is refused by the law of sibling keys | A rule of the server |
| A save that states the content the asset has | Refused by rule 4 as any update that changes nothing. The browser treats it as saved and reads the asset as it holds it | A write that is accepted and writes nothing, as the upload answered before |
| The hash in the browser | A SHA-256 written in `lib/sha256.js`, fed from the stream of the file. `crypto.subtle` takes a buffer whole and needs TLS | A dependency |
| The order of uploads once staged | One at a time (`Store.completeMu`), the S3 put included | A lock for each hash |

Open:

- **The rule reads outside the state.** The content store is a table of the primary that the write log does not hold. A verifier of the core stream cannot check rule 5. The principle of [Checks beside a write](#checks-beside-a-write) would put the check outside the write. It is kept in the write because it is the one place that ties a key, a hash and a size together, and a write that names a wrong key would make an asset that no node can fetch.
- **A key is a capability with no owner.** A user who may view an asset reads its storage key and can name the content in an asset of another space. The user may read that content already, so nothing is disclosed. The store does not record who uploaded a row.
- **The answer of the upload is not signed.** A client that does not hash on its side signs what the primary answered.
- **An upload has no quota.** A user who may write an asset somewhere can fill the disk of the primary a day at a time.
- **A bucket object of swept content stays**, as for a deleted asset ([asset-content-deletion-and-bucket-usage.md](asset-content-deletion-and-bucket-usage.md)).

### The writes of a node

The second of the long tail, taken on 2026-12-06: the writes a node authors, which went to the engine as functions of the queue (`state.Write`) with their rules in the cluster handler.

Stated by the user:

- An operation already has an author, and the author can be a node. A group is defined for the writes of a worker.
- A node trims by the watermark before it sends. A protocol bump is fine.
- The model of what the identity of a node grants is built into the engine.
- The node of the primary behaves as a remote worker does. The one difference is the channel, which does not travel over the wire. A worker database on the machine of the primary and a required release are fine.
- The failure of an ACME attempt is an operation group of its own. A stale version of the attempt is an error, and the manager accounts for the change and tries again.

Built that day ([api.md](../engineering/api.md#status-reports), [The node of the primary](../engineering/api.md#the-node-of-the-primary)):

- Group 5, the instance statuses a node states, with its pathway in the engine. The cluster session submits the write with the node as its author and answers it. Cluster protocol 21.
- What a node may write is read from the state inside the operation (`nodeAccessOf`).
- Group 6, the failure of an ACME attempt on the primary's decision ([api.md](../engineering/api.md#the-one-write)). The manager states the attempt as it read it with its failure. A stale write is refused, and the manager asks for a pass at once and reads the attempt again.
- The primary runs the runtime of a worker for its own node, over a connection inside the process. The code that did by hand for the primary's node what a session does for a worker is removed: the applier of its network, its watch of the projection, its chunk registry, its secret, plain value, asset and issued TLS providers, its ACME reporter, its own status writes, and the reads of its logs and metrics in the web handler.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The group | One group for instance statuses, id 5, with rule 60 for versions out of order | One group for every write of a worker |
| What a node holds | A fixed function of the state: a node writes the status of an instance placed on it that is not finalised. No entity states it | A grant with a node selector, as a user's |
| The status of the node itself | Still written by the primary, which observes the session and reads the hello | A write of the node |
| The group of the ACME failure | Id 6, with rule 70 for its shape and rule 71 for a failure that changes another field. The failure of a closed attempt at the right version breaks the transitions law of the data model | Rules of the group alone |
| Who writes the ACME failure | The primary's node alone. The failure an initiator reports stays a cluster call | One group for both, with the initiator as an author |
| The other writes of the manager | The create of an attempt, and the delete of the attempts of a hostname no route claims, stay functions of the queue. Each reads and checks inside the lock, so neither can be stale | Groups of their own |
| What the manager does with a stale failure | Logs it and asks for a pass at once (after one second, the least wait of the loop) | Wait for the block of the write that made it stale, which wakes the manager anyway |
| The sender on a node | One write outstanding at a time, each answered before the next is stated | Several in flight |
| An access refusal | The node leaves the refused instances out for the rest of the session and states the rest again | End the session |
| Any other refusal | Ends the session. The next snapshot states the versions the primary holds | A repair inside the session |
| The body of a status | The pathway still brings a status to its canonical form, so the primary changes fields the node stated | The node states the canonical form and the pathway compares, as a normal form. A signed write needs this |
| The channel | HTTP/2 without TLS over an in-memory pipe (`lib/inproc`), so the node and the handler run the same client and server code as over the wire | A call interface with a second implementation |
| The identity on the channel | Stated by the listener for every request (`VerifyLocalNode`). No certificate is made for the primary's node | A certificate from the cluster CA |
| The machine key | The node reads the machine key of the primary to encrypt its stored runtime inputs, and cannot establish one | A key of its own |
| The first start | The primary makes `secondary.db` once from its own tables, so the node adopts the containers that run. The code can go in a later release, and this release is then a required release | A node that starts empty and restarts every container |
| The WireGuard key and the underlay address at start | Reported by the session alone: by the hello until 2026-12-07, and since then by a write of the group of the report of a node. The report the primary made of itself before it rendered anything is gone, and so is the check of the address family at start. The genesis states both for a new cluster, so only a restore on another machine has a moment with the old values | Kept |
| Release downloads of the OpenDeploy deployment | The primary's node downloads as a worker does, with no GitHub token | The token of the cluster |
| The remote address of the primary's node | Not recorded: the connection has none | The underlay address |
| Reads of the primary's node while it has no session | Refused as for a worker that is away | A local read |

Open:

- **The other writes of a node.** The four ACME reports are writes of the node since the same day ([The reports of an ACME attempt](#the-reports-of-an-acme-attempt), [The certificate of an ACME attempt](#the-certificate-of-an-acme-attempt)). The chunk calls stay cluster calls that hand the engine a function. Their shape as writes is not decided.
- **What the primary writes for a node.** The connection status and the observed metadata of a node are authored by the primary's node. Under a signed log they are either statements of the node or observations of the primary, and the split is not made.
- **A status is not checked against the state beyond its version.** The pathway does not refuse a status that makes no sense for the target of its instance.
- **The limit of 1,000 statuses in a write** is stated by the protocol and implemented by neither side.
- **The VM suite** ran with the primary's node as a worker's runtime on 2026-12-06, before the group of reports was built.

### The reports of an ACME attempt

The third of the long tail, taken on 2026-12-06. The reports of a node on an `AcmeIssuanceAttempt` were cluster calls that handed the engine a function. The user asked whether they are not just mutations of the attempt. Three of the four are: the challenge, the ready entry and the failure are each an update of one attempt.

Agreed with the user:

- The three reports are one operation group, with the node as the author.
- The projection of a node holds the version of each attempt beside it, so the node can state the next version.
- An answering node writes its own ready entry and nothing else. The primary writes `ChallengeReady` as a second event of the same block.

Built that day ([api.md](../engineering/api.md#the-reports-of-an-acme-attempt)): group 7 with its pathway in the engine, a write over the session of the node in place of the three calls, the leaf `NodeAcmeAttempt` in the `acme` branch of the projection, the rule of the primary that writes `ChallengeReady` after each operation, and the value laws of an attempt in `apigen`.

The first build stated the reports with a request of their own, `POST /v1/cluster/write`. The user asked why they did not go over the session of the node, and the assistant moved them there the same day and removed the request.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The group | One group for the three reports, id 7. The pathway tells them apart by the state the write states and the state the attempt holds | A group for each report |
| The rules | 80 for the shape, 81 for an update that is not one report, 82 for the retry time. A closed attempt and a state the attempt cannot go to break the transitions law of the data model | Rules of the group alone |
| The writes of a session | One numbering for every write of a session. The sender of the statuses keeps one write unanswered at a time, and a report waits for the answer of its own write beside it. The session of the primary submits the writes one at a time, in the order it reads them | One sender for every write of a node, which holds a report back while a write of statuses is unanswered |
| A report with no session | Not stated. The node acts on an attempt only while a session is open, and a write whose session ends before its answer is made again from the attempt of the next session, where a write that was made is refused as stale or as changing nothing | A request beside the session |
| The version in the projection | A leaf of its own type, `NodeAcmeAttempt`: the attempt and its version | The `WriteMetadata` of the attempt, which also holds the time and the author of its last write |
| The place of the leaf | Element 3 of the hostname. Element 2 held the attempt alone, and a node reads it from a projection it stored before the upgrade, so it keeps serving its certificates if the primary is away at that start. That read can go in a later release | One element, and a node that serves no ACME certificate until its first session after the upgrade |
| The retry time of a failure | Stated by the node from its own clock. Rule 82 bounds it by the last write of the attempt, the deadline and the delay of its number, which reads the state alone and allows for a clock that differs | The primary sets it in an event of its own, as it does `ChallengeReady`. Or a bound on the time of the write, which a node whose clock is ahead breaks |
| The time of a ready entry | Stated by the node and not checked | Checked, or written by the primary |
| A repeated report | Refused: stale, or rule 81 for an update that changes nothing. The calls accepted a repeat and wrote nothing | Accepted |
| A stale report | The node waits for the next frame of its projection and makes the report again, if the attempt still takes it | The node drops the report, and the deadline closes the attempt |
| Who may write | Read from the attempt in the state: an answering node its entry, the initiator the challenge and the failure. A node the attempt does not name is answered as if the attempt did not exist | An entity that states it |
| `ChallengeReady` | A rule of the engine that runs after every operation, on the attempts it wrote, in the events of the primary's node. The disconnect of a node still evaluates the same condition in the operation that writes it | The scheduler's pass, or a reaction of the caller |
| The value laws | `CoreEntity.CheckValue` covers an attempt, and the groups 6 and 7 call it. The attempt is still no type of the group of entity writes | Checks in the pathway |
| The delay table and the deadline | In `apigen` (`AcmeRetryDelay`, `AcmeAttemptDeadline`), where the node and the engine both read them | A package of their own under `lib` |

Open:

- **Rule 82 is worth little.** A node can fail every attempt it initiates, and state an early retry time, whatever the bound. The rule stops one thing: a failure that holds its hostname back for longer than a failed attempt does.
- **A report is not signed.** With signed writes an answering node could check that the challenge came from the initiator. The data model notes this as open.
- **The VM suite** ran with the group of reports on 2026-12-06, before the group of the certificate was built.

### The certificate of an ACME attempt

The fourth of the long tail, taken on 2026-12-06. The registration of a certificate was the one report of a node left as a cluster call, because it writes a secret and the primary alone can seal one.

Stated by the user:

- The certificate goes through `Submit`, probably as a group of its own.
- A placeholder id covers a later mutation that names the secret an earlier mutation of the same write creates ([Placeholder ids](#placeholder-ids)).
- An intermediate state for secrets: the writer sets the raw value of the secret in the mutation, and as a special case the server edits that mutation, wraps the value and sets the nonce. This is temporary code on the pathways of the groups that take a secret. Secrets are addressed properly with the double wrapping. In the final state the primary does its side of the wrapping, so it would likely still change such a mutation.
- Mutating secrets on their own can be a group of its own.

The assistant set aside, for now, a public key of the primary in the attempt that the node would seal to: the layer of the primary is symmetric, and in the two-key design the primary applies it.

Built that day ([api.md](../engineering/api.md#the-certificate-of-an-acme-attempt)): group 8 with its pathway in the engine, the write over the session of the node in place of `/v1/cluster/acme/certificate`, `Secret.value` for the stated value, the seal the secrets store registers with the engine, and the rule of the primary that deletes the attempts a certificate makes old.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| Where the write states the value | A field of its own, `Secret.value` (5). The engine clears it and sets `sealed`. A stored secret never holds it | The user's form: the raw value in `sealed.ciphertext`, which the server replaces. One field then holds a plain value in a write and a sealed one in the state |
| The group and its rules | Id 8. Rule 90 for the shape, 91 for a write that changes more or names another secret, 92 for a value that is no certificate of the hostname. Rule 43 (`SECRETS_LOCKED`) of the settings is used again for a locked store | A rule of its own for the locked store |
| The version in the header of the secret mutation | The value version the write makes. A node holds that version, in the `SecretRef` of the issued attempt, and not the version of the last write of the secret | The version of the last write, which the projection of a node would have to carry |
| Create or update | The node decides from its projection: an update of the secret the last issued attempt of the hostname names, else a create. The engine refuses the other one with rule 91 | The engine decides, and the write states one kind |
| The seal | A function the engine holds, which the secrets store sets at `Open`. It is called inside the operation, after the id of the secret is known, because the id is bound into the sealed value. A locked store is a rule of the group that reads outside the state | The caller seals before `Submit`, which cannot be done for a create: the id is not known |
| The certificate check | Rule 92, on the goroutine of the caller: the chain and the key pair, the leaf is of the hostname, and the attempt states the validity of the leaf. It reads the write alone | No check by the primary: a node finds a wrong certificate when it serves it ([Checks beside a write](#checks-beside-a-write)) |
| The value | The chain and the key in one secret, as before | A secret for each |
| The attempts a certificate makes old | Deleted by a rule of the engine that runs after every operation, on the attempts it wrote as issued, in the events of the primary's node | Mutations of the node's write, or the manager's next pass |
| The cache of the secrets store | Removed. The store read every sealed value from memory, which only its own writes filled, so a secret the engine wrote was not found. Every read is now a read of the tables | The engine tells the store of each secret it writes |
| A stale write | The node builds the write again from the attempt of the next frame, as for a report. A certificate whose attempt closed in between is dropped, and the next attempt orders another | The node keeps the certificate for the next attempt |

Open:

- **The write a node states is not the event the log holds.** The log holds the sealed secret, so a replay needs no key. A signature of the node over its write has to account for the difference.
- **A node states a secret of space 0.** The pathway allows one name, the certificate of the hostname of an attempt the node initiates. No permission of the access model expresses it.
- **Rule 92 is a check of content.** It reads the write alone, so it does not break the rule that a write enforces what depends on the state. It is still a check a node could make when it serves the certificate.
- **The secret writes of a user** are two groups since the same day ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)). A generated value is made by the server and keeps its request.
- **The double wrapping** is not built ([the two-key note](user-signed-mutations-and-two-key-secrets.md)): the space keys an attempt would carry, and the primary updating the attempts a space or a policy change affects in the same block.
- **The VM suite** has not run with the group of the certificate.

### The value and the place of a secret

The fifth of the long tail, taken on 2026-12-06. Ten writes of a secret did not run a pathway. Six do since that day, one was removed, and three are left.

Stated by the user:

- A rename and a move inside a space could each be an operation group with custom logic. This was a question, and the user agreed to the form the assistant proposed in answer: one group for both, in which the write states the secret with no `sealed` and no `value` and the pathway carries the stored `sealed` into the event.
- The create of a secret, the set of a value and the internal secrets of the primary go through `Submit` with it, as the writes that fit well.
- The other writes of a secret are discussed afterwards.
- Earlier the same day: mutating secrets on their own can be a group of its own, and a write that states the raw value of a secret is an intermediate state ([The certificate of an ACME attempt](#the-certificate-of-an-acme-attempt)).

Stated by the user later that day, on the four writes that were left:

- The delete of an internal secret: the certificate of a hostname need not be deleted when no route claims the hostname. A secret that is not compromised has no reason to go, a route for the hostname may be added again while the certificate is valid, and the write rate of this state is too low for pruning to matter. This was a question, and the assistant found no need for the delete.
- Generate: `reveal` is rightly needed to create a secret whose value the writer may have seen. Generate stays as it is until the broader work on secrets.
- The move to another space: a dedicated operation group is justified, and is likely still needed after the later work on secrets.
- The keyslots: the user asked for an explanation, and no decision was made.

Built that day ([api.md](../engineering/api.md#the-value-and-the-place-of-a-secret)):

| Write of a secret | Before | Now |
|---|---|---|
| Create with a value | `/v1/secrets/create` | Group 10, secret value |
| Set, with the referencing deployments repinned | `/v1/secrets/set` | Group 10 |
| Rename | `/v1/secrets/rename` | Group 11, secret placement |
| Move inside its space | `/v1/secrets/move` | Group 11 |
| An internal secret of the primary | `Manager.SetInternal`, a write operation of the queue | Group 10, authored by the node of the primary |
| A secret an install or a restore provisions | `Manager.SetByName`, a write operation of the queue | Group 10, authored by the node of the primary |
| Move to another space | `/v1/secrets/move`, a write operation of the queue | Group 12, secret move ([api.md](../engineering/api.md#space-moves)) |
| Delete of an internal secret | `Manager.DeleteInternalWith` | Removed. The ACME manager keeps the certificate and the attempts of a hostname that no route claims |
| Generate | `/v1/secrets/generate` | Unchanged, on the user's word |
| The keyslots | `writeKeyslot` | Unchanged |

`Manager.SetByName` was not in what the user asked for. It was the same function as `SetInternal` for another space, so it moved with it.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The groups | Two: 10 for a write that states a value (a create and a set), 11 for a write that states none (a rename and a move). Rules 110 and 120 for their shapes, and rule 43 again for a locked store. The numbers leave 9 and 100 to 103 to the enrolment request, built by another thread the same day | A group for each of the four writes, as the user first asked |
| How a pathway is built | On the steps of an entity write (`Engine.writeEntities`), with two steps a group can add: one after the entities are read, one after the ids are given. The secret type holds the permissions, the fixed space and the directory rule for every kind. The group of entity writes still takes the delete alone | A pathway written out by hand, as the group of the certificate is |
| What a set may change | The whole secret but its space: a write of group 10 can change the key and the directory with the value | A rule that a set changes the value alone |
| The deployments of a set | Any updates of deployments, checked as entity writes. The client chooses them. No rule requires that each pins the secret, or that every deployment that pins it is in the write. The removed request refused a list that was not every referencing deployment | A rule of the group for each |
| An empty value | Refused by rule 110. A `bytes` field cannot tell an empty value from none. The removed requests took an empty value, and the pages never sent one | An optional field, and an empty secret allowed |
| `reveal` on a create | Kept: an author that states the value of a new secret needs `reveal` in its space, as the removed request did. It is a check of the secret type, so it holds in every group. A set needs `update` alone, as before | `create` alone |
| The internal names | One check in the secret type: a secret of an internal name, before or after the write, is written by the node of the primary alone. The primary's node can therefore delete one through the group of entity writes, which nothing does. The worker runtime of the primary's node states writes over its session as that node | A check of the author in each group, with the delete left refused |
| The version in the header | The version of the secret's last write plus 1, as in every entity write. Group 8 states the value version there | One rule for both |
| When the value is sealed | After the permissions and the versions, before the laws. A write refused for a law has sealed a value nothing keeps | After the laws, which then read a secret with no sealed value |
| A locked store | Refuses a write of a value (rule 43) and not a write of placement. The removed rename refused while locked | A rename refused while locked |
| The key of a secret | The value laws of a file name, checked in `Submit`. The key must be trimmed, which the client does, where the removed requests trimmed it | The server trims |
| The removed requests | `/v1/secrets/create`, `/set` and `/rename` are gone with no period of both. `/v1/secrets/move` went the same day, with the move group | A period in which both are taken |
| The agent manual | States the two groups as denied by default, with the shape of each | |
| The move: the group | Group 12, on the pathway of the plain value and asset moves (`Engine.valueMove`), with the rules of a move. One new rule, 30, for a secret of space 0, which was a refusal with no class | A pathway of its own |
| The move: what the clone states | The key and the destination, with no `value` and no `sealed`. The comparison of the stated clone with the derived one leaves the sealed value out, and a clone that states either differs from the move (rule 23) | A rule of its own for a clone that states a value |
| The move: who seals | The engine asks the secrets store through a second hook (`state.SecretResealer`): the sealed value, the id it is sealed to and the id of the clone. The store opens and seals inside the hook, so the engine holds no plaintext | The handler opens the value and states it in the write, as a set does |
| The move: when it seals | When the source is read, with the id the clone will be given read there, so a preview states a locked store among its refusals. A preview opens and seals a value it does not write | In the step that makes the clone, with a locked store found only by the write |
| A hostname that no route claims | The manager fails an attempt that is open, through the group of the ACME failure, with no delay. An attempt after the hostname is claimed again continues the numbering of that failure | The open attempt is left to its deadline |
| A certificate nobody wants | Nothing deletes the certificate of a hostname, and it stays after it has expired | A request of a cluster admin that deletes one |

Open:

- **The remaining writes.** Generate and the keyslots are not writes of a group. Generate waits for the broader work on secrets. A keyslot holds the master key wrapped under a key that only the primary can make (the machine key, or a root key the server generates), two of its three writers change a file or the unlocked state beside the write, and the root key is planned as an entity of its own ([user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md)).
- **`Manager.Create` stays** for the generated secret, with `CreateWithVersion` as a write operation of the queue. Two paths create a secret until generate moves.
- **The engine reaches a plaintext** through the hook of the move, where before it only sealed. With secrets wrapped twice the client would wrap the value for the destination, and the hook would go.
- **A set by a holder of `update` without `reveal`** overwrites a value it cannot read. This is as before.
- **The primary's node as an author** holds every permission and now the internal names too. A write of the worker runtime in the primary's process is such a write.
- **The VM suite** ran with the groups of the value and the place of a secret from a copy of the tree without the enrolment work of another thread. The pages were also run against the fixture server: create, set, reveal, rename, move, and a set that repins three deployments.

### The request of a node for enrolment

Built on 2026-12-06, the sixth of the long tail. The enrollment listener and
its stream are removed. A machine asks to join with the link of a node
invite, and its request is a write of a group of its own
([Node enrolment](../engineering/api.md#node-enrolment),
[The request of a node for enrolment](../engineering/api.md#the-request-of-a-node-for-enrolment)).

Stated by the user:

- A node invite is an entity a user creates, and the install command names
  its link. The invite is to request enrolment and gives no approval:
  approval stays the separate step of a user.
- One link serves many nodes. It is revoked when the link may have leaked,
  or when the nodes are added.
- The request is a write in the standard format with an operation group of
  its own, authored by the invite as a user invite authors its user. The
  certificate request is a part beside the write and is not stored.
- The certificate is a read endpoint, and the request is a write endpoint.
  The machine asks at intervals: every 2 seconds for a minute, every 15
  seconds for another minute, then every 30 seconds.
- A machine makes one request: the machine id is what a repeat is found by.
  The request endpoint is limited by rate, and an invite can have a budget.
- The budget counts the nodes the invite created. A rejection gives nothing
  back, and a refused repeat spends nothing.
- No storage format step. A cluster is assumed to hold no open request when
  it is upgraded.
- The link in the env file of a worker is fine. A worker that does not
  verify the certificate of the web listener, and checks the reply against
  the fingerprint of the cluster CA in the link, is fine. The answer to a
  request (accept, reject) outside `POST /v1/write` is fine.
- The system deployments of an accepted worker are created in the block of
  the approval. The assistant had found that a worker could read a first
  projection without its netproxy, because the accept and the deployments
  were five blocks, and had begun a retry in the worker. The user asked for
  the same block in its place.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| Who writes the system deployments of an accepted worker | A rule of the primary in its own event of the block (`Engine.systemDeployments`), so the primary's node authors them as it did before. The rule reads the state: a write of a node that leaves a worker `MEMBER_NORMAL` without one of the two deployments creates it. The scheduler places the instances in the same event. The start of the primary still runs `EnsureSystem` and `EnsureNetproxy` | One operation that the handler composes, in which the accepting user authors the deployments |
| The release of those deployments | `util/version.Version`, read inside the engine | A value the caller hands the engine |
| The invite endpoints | `/v1/node-invites/create` and `/revoke` as writes of the queue, as the user invites are. Replaced later that day by the other form ([Entities stated without what no viewer receives](#entities-stated-without-what-no-viewer-receives)) | Entity writes of `NodeInvite` through `POST /v1/write`, with the token made by the client |
| The link | `<web origin>/node-invite/<token>?ca=sha256:<hex>`, with `n_<id>.<secret>` as the token and the SHA-256 of the public key of the cluster CA as the fingerprint. `http` is taken as well as `https`. No page is served at the path | A token and a fingerprint as two flags |
| The expiry of an invite | Optional, 1 to 365 days. An invite with none lasts until it is revoked | A required expiry, as a user invite has |
| Permissions | `node:create` to create and revoke an invite and to accept and reject a node. `node:view` to be sent the invites | A cluster admin alone, as for user invites |
| The node of a request | Its identifier as its name, the role of a worker, the invite in `Node.invite`. A machine that could not list its host addresses states none (until 2026-12-07 it stated `host_addresses_unknown`) | A name the machine chooses |
| The rules of the group | 100 the shape, 101 the normal form, 102 a closed invite, 103 the address family of the underlay. The identifier and the name of a node as entity laws of `Node` (`LawNodeNodeIdentifier` is new) | The identifier as a rule of the group |
| What the handler checks | The token, the cluster protocol version, the group and the certificate request, each answered as an API error. What the engine refuses is a `WriteReply` with status 200 | Every refusal as a refusal of the write |
| The count of an invite | The primary updates `uses` in its own event of the block (`Engine.invitesUsed`) | The invite as a second mutation of the request |
| What the primary observed | The remote address and the release of the machine are a second write of the handler, by the primary's node, in a block of its own. The status states no connection | The same block as the request |
| The receipt of a request | The leaf of the node as the tree holds it, with no scope applied | A reply that states the id alone |
| The states of the certificate read | `UNKNOWN`, `PENDING`, `ACCEPTED`, `REJECTED`. `REJECTED` covers a rejected, an expired and an evicted node | A state for each |
| A rejection | The node moves to `ENROLLMENT_CANCELLED` and stays, so its identifier is refused from then on | The node is deleted, and the machine can ask again |
| The first projection | Read from the cluster listener (`GET /v1/cluster/projection`) with the new certificate, so nothing a worker stores comes from the web listener unchecked. The cluster protocol version stays 21 | A snapshot in the reply of the certificate read |
| A closed enrolment | The worker logs the reason and waits without starting. The operator sets another link in the env file and restarts | The process exits and the unit restarts it |
| The limits of rate | The request: a burst of 5 and one every 5 seconds for each address. The certificate read: a burst of 40 and 10 a second | |
| The worker | `OPENDEPLOY_NODE_INVITE` in the env file, `--invite` on the installer, and `--cluster-addr` kept beside it | The cluster address in the link |
| `NodeInvite` in `apigen` | No value law and no entry in `References` | |
| The page | The invites and the pending requests in the Enrollments tab of the Nodes page, with the install command shown once after the create | A tab of its own |

Four of these rows were put to the user on 2026-12-06, who left each as it
is: the invite endpoints outside the write, the system deployments as a rule
of the primary, the count of an invite as a field the primary updates, and
the first projection from the cluster listener. On the last the user said to
leave it for now. A worker that starts with nothing stored and takes its
first projection from the session would remove the endpoint. It needs the
runtime of a worker to start before it holds a cluster prefix.

Open:

- **The VM suite** ran with this change on 2026-12-07 and passed: the
  orchestrator installs each worker with an invite the primary does not
  hold, the flow makes an invite in the UI, and the orchestrator sets its
  link on the workers.
- **The first worker of a cluster needs a user.** A cluster admin must exist
  before a node invite can. There is no way to make a node invite on the
  primary machine, as `opendeploy primary new-root-key` makes a root key.
- **The origin of the link** is the origin of the browser that made the
  invite. A worker that reaches the primary at another address needs the
  link edited by hand. With a Web UI certificate from Let's Encrypt the
  host of the link must be one of the web hosts.
- **What a caller without a key learns.** The certificate read answers any
  certificate request with the state of its identifier. An identifier is
  the hash of a public key, so it is not guessed.
- **An attacker on the path to the web listener** reads the token of the
  invite, because the worker does not authenticate that listener. It can
  then create nodes that wait for an approval, up to the limit of the
  invite. A user who accepts by the identifier the worker logged is not
  misled by them.
- **The answer to a request** (accept, reject) is not a write of a group.
- **The built-ins a start writes.** `EnsureSystem` and `EnsureNetproxy`
  still run at the start of the primary for the nodes that lack a system
  deployment. With the rule in the engine they find nothing to do for a
  worker that was accepted by this release.

### The request of an agent for a session

Built on 2026-12-07 ([auth.md](../engineering/auth.md),
[api.md](../engineering/api.md)). Stated by the user that day:

- An `AgentSessionInvite` entity works as the links of a user invite and a
  node invite do, for the agent sessions of one user.
- A user makes a link before an agent may ask for a session of that user.
  The request that named a bare user id is removed.
- The request of an agent is a write the link authors.
- The user still approves each request. Answered to a question of the
  assistant.
- A link is used many times, with an expiry and an optional limit of uses.
  Answered to a question of the assistant.
- The primary builds the write in the handler from the token. An agent
  signs nothing and builds no mutation, so its side stays as simple as it
  was.
- The create of a link goes through the write with a token the browser
  makes, and the session a signed-in user creates at once stays. Proposed
  by the assistant and accepted.

Chosen by the assistant while building, and not confirmed:

| Choice | What was built |
|---|---|
| The numbers | Entity type 36, author kind 8, operation group 18 with rules 180 to 183, rule 12 for the form of a create, `AgentSession.invite` |
| The token | `ai_<id>.<secret>`, with the SHA-256 of the secret in the invite. Never accepted as a bearer. Since later that day the invite holds the key itself ([The key of a link in the clear](#the-key-of-a-link-in-the-clear)) |
| The page an agent is given | `/v1/agent-sessions/instructions?invite=<token>`. The token is in the query of the URL |
| The errors | 401 `agent_session_invite_invalid` for a token that names no invite, 410 `agent_session_invite_closed` for a link that is revoked, expired or used up, 409 `agent_session_request_pending` as before |
| An expired request | Nothing writes its expiry. Stated by the user on 2026-12-07: the time that has passed is enough, and no code or mutation is spent on closing it. Its status stays as written, rule 183 does not count it, a poll answers `REJECTED` for it and the page shows it as expired. The assistant had first built a rejection by the primary as a reaction, and the handler closed it in a write of its own before that. The same was applied by the assistant to an approval that is not collected in 15 minutes. The law of one pending request left the data model, since it reads the time: it is rule 183 |
| Who writes a link | The user alone, and no agent session of that user. A cluster admin sees and writes no link of another user. A service account writes none |
| What an agent session sees | The links of its user, without the hash |
| A locked user | Stopped by the route policy of the write. The engine has no check of its own |
| A rejected user | Nothing of its links. An unapproved user creates no link, since the write refuses a locked user, so the reject has no links to delete. Stated by the user on 2026-12-07: no code for a state that cannot be reached. The assistant had first built the delete |
| A recovered user | Its open links are revoked in the write that replaces its credentials, for a recovery link and for the root key. Raised by the assistant as what a review would find, and agreed by the user on 2026-12-07 |
| A revoked link | Makes no further request. The sessions made through it stay |
| The instance laws of a link | Stated in the data model. Kept by rule 131, which holds an update of a link to its revoke, as for a node invite |
| The defaults of the dialog | An expiry of 7 days, 1 to 365, and no limit of uses. Later that day 90 days and 1,000 requests, with a limit required |
| The longest a link stays open | 366 days from the time of the block that creates it, as part of rule 12 (`state.AgentSessionInviteMaxTTL`): the 365 days of the dialog and a day for the clock of the browser. Agreed by the user on 2026-12-07 as a cap on the server. The rule and the extra day are the assistant's: a value law cannot hold it, since it reads the time of the block. A node invite and a user invite have no such cap |

Open points:

- The token in the query of a URL reaches whatever logs requests in front
  of the primary. The primary logs no query.
- A database of a development build that was already at format 7 holds no
  `agent_sessions.invite` column. A database of a release gets it in the
  conversion to format 7.

### Entities stated without what no viewer receives

Built on 2026-12-06, the seventh of the long tail. An update of an entity
that holds fields no viewer receives is a write of a group of its own, and
so is the approval of a user
([Entities stated as a viewer holds them](../engineering/api.md#entities-stated-as-a-viewer-holds-them)).

Stated by the user:

- The target is that the hidden fields are not sent. Once writes are signed,
  a client receives the hash of a hidden field in its place, so it can sign
  the content it updated.
- An update mutation can then be a patch, with the signature over the state
  that results. That is for later.
- Until then a specialist operation group can take these cases.
- The node invite create and revoke endpoints of the other thread can be
  considered with them.
- The keyslots wait for the root key entity.

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The groups | Two. Viewed updates (13) takes an update of a user, a user invite, a user recovery, a node invite, a user session and an agent session. User approval (14) takes the update of the user and the creates of its grants | A group for each type, or the group of secret placement (11) folded into 13 |
| The hidden fields | One list in `apigen/hidden_ext.go` (`ClearHidden`, `CarryHidden`, `StatesHidden`), which `statetree.Public` reads too. The pathway carries them from the state before any rule reads the entity | A list for the tree and one for the writes |
| What an update may change | One change for each type, as rule 131: the name of a user, `revoked_at` of a link or a user session, the status of an agent session | The instance laws of each type in the data model |
| Who may make it | The `Authorize` of each type in the engine: the user itself, a cluster admin, `node:create`, the user of a session. An agent session renames no user, acts as no cluster admin on users and links, and revokes itself alone | The handler, as `requireHuman` and `requireAdmin` did |
| A stated time | `revoked_at` and `approved_at` are the author's and are not compared with the clock of the primary. A time of a session is in whole seconds (rule 132), since the session tables hold seconds | The time of the block, which the server would write into the entity |
| The time limit of an agent session approval | Rule 133 in the engine, by the time of the block against the create of the request (10 minutes) | An expiry the request states |
| The uniqueness of a user name | The law `User.user_name` through the law index of a write | The check of `users.Rename` in the operation |
| The create of a node invite | A create of the group of entity writes with rule 9 for its form. The browser makes the secret and states its SHA-256. `GET /v1/node-invites/cluster-ca` reads the fingerprint for the link | The create endpoint, which answered with a token the primary made |
| The limit of an expiry of a node invite | Checked by the browser alone (1 to 365 days) | A rule of the create against the clock |
| A refused approval of a user | A user that is active: rule 4. A recovering user with grants, a grant for another user, another field changed: rule 141 | A rule for each |

Three requests stay and build a write of the group on the primary:

- `POST /v1/account/rename` and `POST /v1/user-sessions/revoke` are reached
  by a locked user. A locked user has no stream, so its browser holds
  neither its user nor its sessions to state, and `POST /v1/write` takes the
  scope `full` alone.
- `POST /v1/agent-sessions/revoke` is how an agent ends its own session,
  with the id of the session and no tree.

Open:

- **A stream for a locked user**, of its own user and sessions, would let
  the first two requests go. Not decided.
- **The create of a user invite and of a recovery** can follow the node
  invite: the browser makes the token and states its hash. The tokens of
  those two are hashed whole, id included, so the form of a token changes.
- **What did not fit**: a write that states new credentials (a password, a
  passkey, the accept of an invite, the redeem of a recovery, the root key
  requests), the sign-in, the request and the claim of an agent session,
  and the reject of a user, which deleted its sessions. The reject is built
  since ([The rejection of a user](#the-rejection-of-a-user)).

The VM suite ran with this change on 2026-12-07 and passed.

### The rejection of a user

Built on 2026-12-07. A cluster admin rejects a user who followed an invite
and was not approved with one update of the user, to the status `REJECTED`,
as a write of the group of user approval
([auth.md](../engineering/auth.md#approval-and-rejection)). The request
`POST /v1/users/reject` and the queue writer `users.Reject` are removed.

Stated by the user:

- A reject is one update of the user to a status of its own, `Rejected`,
  through the write. Nothing is deleted.
- The sessions of a rejected user are dead because the user is rejected. No
  write touches them.
- A rejected user stays. A prune rule for rejected users can be decided
  later.
- A rejected user does not hold its name: it is left out of the law that
  keeps a name unique.
- The pages can hide a rejected user.
- A user who is no cluster admin should see the enrolled users alone, and
  not one that waits for an approval or was rejected. This is how the scope
  works already: a user that is not active is sent to itself and to the
  cluster admins.
- A user who was not approved holds no grant, a rejected one included. A
  grant for every user does not count such a user, and the law that a
  cluster keeps a cluster admin means that an approved user holds the
  grant, with no promise that the user can sign in: it may be in recovery.
  The assistant proposed to refuse a grant that names such a user at the
  write, and the user agreed and added that a grant for every user must
  leave such users out as well. Both are built
  ([auth.md](../engineering/auth.md#authz-layer-backendlibauthz-backendappprimarydomaingrants)).

Chosen by the assistant and not confirmed:

| Point | Chosen | The other form |
|---|---|---|
| The group | The group of user approval (14) takes the rejection as its second write: the update of one user, no grant | A group of its own, or the group of viewed updates |
| What is refused | Rule 141 for a rejection of a user who is not unapproved, a rejection with a grant, and an approval of a rejected user. A second rejection is a write that changes nothing | An instance law for each transition, checked by the engine. The data model states them (`rejected_from_unapproved`, `rejected_is_final`) and no code names them, like `not_unapproved_again` |
| A grant for an unapproved user | Refused for `exact_users` alone, as a law of the selector (`exact_users_approved`). The list of `all_users_excluding` may name a user of any status, since leaving a user out gives nothing | Both lists |
| Where a grant for every user leaves them out | In the evaluation (`Rules.Selects`), against the set of approved users the trees hold (`Trees.Approved`), which the law that a cluster keeps a cluster admin reads too. A grant that names users is not checked again there: the law of the write decides | A check of the status for every grant at every evaluation |
| A grant that names an unapproved user in a cluster of an earlier release | Left as it is and still evaluated. None is expected: the pages offered no such grant for a user who waits | A migration that removes it |
| Where a rejected user stops | The lookups of a user for a token, a sign-in and a recovery do not find it (`users.found`), so a session of it resolves to nobody and its password signs nobody in | A check at each route |
| The email | Left out of the law that keeps an email unique, like the name. No request sets an email | Kept in |
| No user is deleted | Stated as a law of the data model (`never_deleted`), like the laws of the links and the sessions | Left unstated until the prune rule |
| The pages | A rejected user is left out where the pages derive their list of users (`state/derive.js`), so no page lists it. The tree of a cluster admin holds it | A filter on the Users page with a control that shows them |

Open:

- **The law that a cluster keeps a cluster admin does not say the admin
  can sign in.** An approved user who lost its credentials counts. The root
  key is what recovers such a cluster. Accepted by the user.
- **A prune rule for rejected users**, on the user's word for later.

### The key of a link in the clear

Stated by the user on 2026-12-07 and built that day
([auth.md](../engineering/auth.md#link-keys)). It replaces what the
sections above say of the hash of a token: an invite and a recovery hold
no field that a viewer does not receive.

| What the user stated | |
|---|---|
| A link holds a simple key in plain text, and the primary returns it | The field that held the hash is given over to the key. An existing link stops working and is revoked in a migration |
| The same for every invite link | The user invite, the recovery, the node invite and the agent session invite |
| Security is not the concern | The event log is not public: it is held by the primary. A link is made to be shared. The admins decide when to rotate a link and how strict to be |
| A limit of 1,000 is forced | Stated of the agent links on 2026-12-07, before the request to build |
| An existing link can be copied in every place that lists invites | Sessions, Users › Invites, Nodes › Enrollments |

| Chosen by the assistant while building, not confirmed | |
|---|---|
| The field | A new string field `link_key` in each entity, with field 3 (`token_hash`) reserved. The user said to re-purpose the hash field. A new field keeps an old payload of the log readable as a link with no key, where bytes of a hash read as a key would be a key nobody holds |
| The recovery link | It holds its key in the clear as the invites do. The assistant had proposed to leave it hashed, and the user asked for one approach for all links |
| The limit | Every invite states 1 to 1,000 uses at its create, the user invite and the node invite as well as the agent link, and each form starts at 1,000. An invite with no limit can no longer be made |
| The key | 32 to 128 characters of the URL-safe base64 alphabet, as a rule of the form of a new invite (rules 9 and 12). The browser and the primary make 32 random bytes |
| Who makes the key | Unchanged: the browser for a node invite and an agent session invite, in the create it states, and the primary for a user invite and a recovery, whose creates are requests of their own |
| The revoke | Stays a write of the group of viewed updates, which holds it to the one change. The four links hold no hidden field any more, so the name of the group fits them less |
| The migration | `users.RevokeLinksWithoutKey`: at each start, one queued write of the primary's node that revokes every link with no key that is not revoked. A redeemed recovery is left. No format step, since no table changes its form |
| Who is sent a key | Whoever was sent the link before: a cluster admin (user invites, recoveries), a viewer with `node:view` (node invites), a user and its agent sessions (agent session invites). No scope changed |
| The copy of a node invite | The row reads the fingerprint of the cluster CA once (`node:create`). A viewer with `node:view` alone is sent the key and has no copy button |
| The token kept in `localStorage` | Removed. It was built the same day, before the key was in the state |

Open points:

- **A viewer with `node:view` and no `node:create` reads the key of a node
  invite** from the stream and can make a machine ask to join. The request
  still waits for an accept. A scope that sends node invites to
  `node:create` alone would close it.
- **An agent session reads the agent links of its user**, since it takes
  the branch of sessions of its user. It can ask for further sessions,
  each of which the user must approve.
- **The step that revokes the old links** stays in the code until a release
  that requires this one.

### Points raised by the assistant

The later statements and the table above settled most of the list of 2026-12-06: the classes of an error, access as a class and not as laws, the model as the reference of a path, the value laws written by hand and called by the handler, the entities of a move in a rejection of the group, and a precondition as a rule of the group. What is left:

- **The constants are generated.** Built on 2026-12-06 (api.md, Laws): the generated identifier types of `../e2edesign` are not implemented, so `apigen/lawgen` reads the output of `e2e laws` and writes a constant for each law, and a table of names for the browser. A root with no number (`RootKey`) has no constant. The messages of the error are in the proto and in `datamodel/wire/write.dm`, with the numbers of the rules of a group and the reasons of a malformed write, which the assistant chose.
- **The order.** The permissions are checked before the instance laws, so a denied write reveals nothing. The definition checks value and instance laws first. An error that stops early is marked truncated.
- **The other writers.** The engine is responsible for the laws of a write only when the write runs a pathway. About 55 writers did not on 2026-12-06. Stated by the user: they are the next phase, and the other endpoints move to the reply of the write with them. Since then the writers of an internal component stay on the queue by decision, and 13 writers of a request are left ([Writers that stay operations of the queue](#writers-that-stay-operations-of-the-queue)).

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

## Writers that stay operations of the queue

Stated by the user on 2026-12-06: a write that an internal component
triggers, such as the certificate manager, the scheduler, or cleanup and
housekeeping, goes through `QueueOperation` permanently and not through
`Submit`. Such a write has no caller that states a version, holds a
permission or reads a refusal.

The writers this covers, as the assistant counted them in the code on
2026-12-07. Each is authored by the node of the primary:

| Kind | Writer | Triggered by |
|---|---|---|
| A decision of the primary | `instances.ScheduleAll` | The start of the primary |
| | `instances.SweepDraining` | `instances.RunSweep`, after a block that drains an instance |
| | `acmeissue.Create` | The ACME manager, for a hostname that needs a certificate |
| | `chunks.markArchived` | The archive, once the bucket holds the object of a chunk |
| What the primary observes of a node | `Engine.RecordApplied`, `Engine.ForgetNode` | The rollover barrier: the block a node applied, and the end of its session. They state no mutation. They change what the rules of the scheduler read, and the rules write |
| | `nodes.observe`, behind `nodes.Connected`, `nodes.Disconnected` and `nodes.Requested` | The `NodeObservedStatus` of a node: its session starts or ends, the primary starts, or the machine asks for enrolment |
| The installer and the first open of a release | `systemconfig.AppendRevision`, behind `InitializeService` and `Service.UpdateSettingsInternal` | The first settings of a cluster, and the settings a restore states |
| | `nodes.InvalidateNodeRuntimeState` | A restore: an empty status as the next version of each instance of the primary's node and of its connection, since the machine that reported them is gone |

That is 4, 3 and 2 writers. A third writer of the last kind,
`secrets.promoteFormerRootKey`, moved the root key of a cluster of an
earlier release into a `RootKey` at the first open of v0.0.644, and went
with the release after it. `users.RevokeLinksWithoutKey` is a writer of
the same kind since 2026-12-07: it revokes the links of a release up to
v0.0.644 at a start
([The key of a link in the clear](#the-key-of-a-link-in-the-clear)), and
goes with a release that requires the one that holds it. The three writers of the built-ins at a start
(`grants.upsertBuiltinGrantTemplate`, `grants.ensureBuiltinGrants` and
`nodeaccesspolicies.EnsureBuiltins`) were removed on 2026-12-07, on the
user's word: the genesis holds the built-ins, and a later change of a
definition is a migration
([the genesis note](primary-node-identity-and-genesis.md)). The rules of the primary that run in its own
event of a block (`challengesReady`, `invitesUsed`, `attemptsSuperseded`,
`nodeEvicted` and the scheduler's reconcile) are inside the engine already
and are not in the count. `instances.EnsureRunInstance` had no caller
outside the tests and was removed on 2026-12-07.

Not decided:

- **One writer the primary authors because the request has no author**:
  the claim of the token at pickup (`ClaimAgentSessionToken`). A request of
  an agent triggers it, and no internal component does. Two more left on
  2026-12-07: the insert of an agent session at `request-start` became a
  write an invite authors
  ([The request of an agent for a session](#the-request-of-an-agent-for-a-session)),
  and the close of an expired request (`SetAgentSessionStatus`) was removed,
  since nothing writes an expiry. The final form of a session
  ([Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions))
  moves a sign-in out of core, so the assistant would leave it and
  `users.InsertUserSession` until that work.
- **The failure of an ACME attempt** is a decision of the primary and runs
  through `Submit` as a group of its own
  ([The writes of a node](#the-writes-of-a-node)). The manager decides on a
  read it made outside the engine, and the stale refusal tells it to read
  again. Raised by the assistant, who would leave it.
- **The laws.** A queued operation applies its mutations itself, so the
  engine checks no law for them, and its event states group 0.
  [Replay and verification](#replay-and-verification) holds what the user
  stated on this and how the code stands.

What is left on the queue and is the write of a request, 13 writers. The accept and the reject of a request for enrolment and the eviction left it on 2026-12-07 as updates of a node through the write, the report of a node the same day as group 15 ([the plan](node-writes-on-submit-plan.md)), and the reject of a user the same day as a write of the group of user approval ([The rejection of a user](#the-rejection-of-a-user)):

| Area | Writer | What it waits for |
|---|---|---|
| Users and credentials | `users.Create` (the root key creates a cluster admin), `users.Update` (password change, passkey delete), `users.UpdateMatching` (passkey register) | A decision: a write that states a new credential. The server hashes a password, so a client cannot state the stored entity |
| Links | `users.CreateInvite`, `users.CreateRecovery` | A decision: the token is hashed with the id, so the server makes it. A token the browser makes changes the form of the token |
| | `users.AcceptInvite`, `users.RedeemRecovery`, `users.RecoverWithRootKey` | With the credentials: each states a new credential |
| Sessions | `users.InsertUserSession` (sign-in), `InsertAgentSession` for a session a user creates | The final form of a session |
| Secrets and other | `secrets.writeKeyslot`, and the writes of a `RootKey` (`secrets.replaceRootKeys`) | The root key is an entity since 2026-12-07. Its writes stay on the queue until the key has public halves, accepted by the user that day |
| | `secrets.CreateWithVersion` (generate) | The broader secrets work, on the user's word |
| | `nixstores.RequestReset` | A decision, below |

Found by the assistant on 2026-12-07, in the two writers it had first
counted as needing no decision:

- **`chunks.Sync` is not a write a node can state.** A node lists the
  sealed files of a range of days, and the primary derives the creates, the
  updates and the deletes from the records it holds. A node holds neither
  the id nor the version of a chunk record. Decided by the user later that
  day: the records are writes of the primary
  ([A write its author did not state](#a-write-its-author-did-not-state)),
  and the sync is counted with what the primary observes of a node.
- **`nixstores.RequestReset` does not fit the group of entity writes.** The
  entity holds the repository alone, and the time of a request is the time
  of its write. A second request for a repository is an update with the
  same body, which the group refuses as a write that changes nothing. The
  service also holds the list in memory and sends it to every session after
  the write. A group needs a field that a second request changes, or a
  group of its own.

## Replay and verification

Stated by the user on 2026-12-07. The position is in
[What a verifier checks of a write](user-signed-mutations-and-two-key-secrets.md#what-a-verifier-checks-of-a-write),
with what is not decided. In short:

- Replay and verification is a mode of its own, apart from live writing. A
  verifier applies a write and stops at a violation.
- It works at the granularity of a write, and checks that the state a write
  leaves breaks no law.
- It does not check that the logic of the scheduler was applied exactly. It
  checks that what was scheduled is a valid decision.
- A write the primary makes as a reaction is a standard write of the
  identity of the primary.

The code that exists cannot take a written block and process its writes: a
queued operation is a function and not a stated write. The user counts this
as an implementation detail. A mode of the engine that replays and verifies
is not an immediate goal, and no step towards it is asked for.

How the built code stands, as the assistant read it on 2026-12-07:

| Part | Where | For a verifier |
|---|---|---|
| The value laws | `CoreEntity.CheckValue` in `apigen` | A function of one entity |
| The instance laws | `laws.Change(before, after)` | A function of an entity before and after |
| The entity and global laws | `Engine.checkLaws` over the law index, for a set of keys | A function of the state a write leaves |
| The rules of a group, the version, a write that changes nothing | Inside each pathway | A pathway is one function that validates and then applies. Its checks read the state before the write from the tables, so they run before the apply alone |
| Completing a stated write: the ids, a sealed secret, the fields carried from the state | Inside each pathway, between its checks | Not needed |

- **A queued operation is checked by no law.** It calls `Block.Apply`
  itself. The law index takes its mutations once they are applied. Some
  queued writers hold a copy of a law: `users.AcceptInvite` reads the names
  of the users itself.
- **Every operation leaves an event of the primary's node.** The rules of
  the primary run after the event of the author, and `Submit` alone states
  a group. So that event states group 0, for an operation of `Submit` too.
- **The keys a write makes dirty are marked in one place**, the pathway of
  entity writes (`writeEntities`). `Block.Apply` marks none. The laws
  cannot be checked for what a block touched outside that pathway.
- **The rules of the scheduler read what the log does not hold**: the block
  each node applied (`scheduler.applied`, in memory) and the reported
  stream. A verifier of core cannot compute what they write. This agrees
  with the base case the user stated.

Proposed by the assistant and not built. The user asked for none of them:

- **A check in the tests.** After every operation of the test suite, the
  event of the primary included, check every law over the whole index. It
  makes "the writes of the primary break no law" a tested property.
- **Marking at the apply.** `Block.Apply` marks the keys, so the laws can
  be checked for what any writer touched. Not worked out: whether the marks
  of every law can be computed there.
- **One operation group for the writes of the primary's node**, defined as
  the types and kinds that node may author. Group 0 would then mean a
  writer of a request that is not on `Submit`.

Not adopted, on 2026-12-07: a pathway as three steps, complete, check and
apply. What it would take, as the assistant read it:

- The five groups that run `writeEntities` (1, 10, 11, 13, 14) have the
  step that completes a write as the `forms` hooks. Their checks run on
  both sides of it. One order changes the documented order of refusals: a
  secret would be sealed before the permission of its author is checked.
- The other groups check and then apply already. Naming the check of each
  is contained in its file.
- Not contained: the `pathway` type and its 17 constructors, the tests
  and the docs that state the order of the checks, and the reads of the
  state before a write, which each check would take as an argument.

## A write its author did not state

Stated by the user on 2026-12-07. The event of a write names an author. Once
writes are signed, the author signs what it stated. A write whose mutations
the primary computes then has one of two ends: its author states and signs
it, or the primary is its author. Today such a write names an author who
never saw its mutations.

The goal the user measures a case against: with signatures, a compromised
primary cannot reveal a secret and cannot force execution on a machine of
the customer. Until then the primary is fully trusted.

### Chunk records are writes of the primary

Stated by the user on 2026-12-07:

- The component that manages logs and metrics is an internal component of
  the primary. Its identity is the primary's, and that identity may write the
  chunk records.
- `chunks.Sync` stays an operation of the queue, with the primary's node as
  its author. Built that day: it was authored by the calling node before.
- A verifier accepts a chunk write of the primary that is valid in shape and
  whose references resolve. The records are in the reported stream, which a
  verifier of core does not consume.
- Later the manager of logs and metrics becomes a role or an identity of its
  own, and possibly a specialist group of nodes. Not designed.
- The edge is accepted: a chunk record holds no secret and starts no
  execution.

Noted by the assistant for the work on local deletion, which is not built: a
node deletes a file on its own knowledge that its upload succeeded, and not
on the archived mark of the primary.

Set aside in the discussion: the records of a node in its projection (the
projection is built from core), a worker that tracks what the primary
acknowledged, the mutations built in the handler and submitted (the read and
the apply are one operation today, and the identity of a chunk is unique as
an SQL index alone), a record split by author, and a node that reads its
records and states the changes.

### The other cases

Read by the assistant on 2026-12-07. Each is a writer of the queue whose
event names an author other than the primary:

| Writer | Author | What the primary computes | With signatures |
|---|---|---|---|
| Invite accept | The invite | The id of the user, the password hash, the status, the use count | The signature of the link |
| Recovery redeem | The recovery | The whole update of the user, the end of each of its sessions, the redeemed mark | The signature of the link |
| A cluster admin created or recovered with the root key | The root key | The user, its password hash, the cluster admin grants | The signature of the root key |
| Password change, passkey delete | The user | The check of the old password, the hash of the new one | The signature of the user |
| Passkey register | The user | The stored credential, after the WebAuthn check | The signature of the user |
| Sign-in | The user | The session token and its hash | Leaves core in the final form of a session |
| An agent session a user creates | The user | The token and its hash | The user states the key of the session |
| The create of a user invite or a recovery | A cluster admin | The token, hashed with the id | The browser of the admin makes the secret of the link and states its public half |
| Secret generate | The user | The value, sealed | Gone once a client generates and wraps |
| A rotation of the root key | A cluster admin | The key and its wrap | The browser makes the key and states its public halves |
| Nix store reset | The user | Create or update, and the id | A client can state it |

Most of these set who can act, so the primary as their author is the attack
the goal excludes. The chunk records are the exception.

- **The agent session request** left this list on 2026-12-07: the request is
  a write that an `AgentSessionInvite` authors
  ([auth.md](../engineering/auth.md)). The primary still builds its
  mutation in the handler, which the user accepts while the primary is
  trusted, so that an agent signs nothing.
- **The root key** is a record since 2026-12-07
  ([Root key](user-signed-mutations-and-two-key-secrets.md#root-key)). Its
  writes are still computed by the primary.
- **Invites and recoveries** keep the design of
  [Invites, recoveries and approvals with keys](user-signed-mutations-and-two-key-secrets.md#invites-recoveries-and-approvals-with-keys),
  with the points that section lists.

## Not built

Left out of the two phases:

| What | Why |
|---|---|
| The move of a secret as a group | The value is sealed again under the id of the clone. `/v1/secrets/move` remained as a write operation of the queue that ran the code of the value move pathway until 2026-12-06, when the group was built. `/v1/moves/preview` remains as a read |
| Placeholder ids in the group of entity writes | A plain value that a write creates has no id before phase 3, so a deployment of the same write cannot pin it. The move groups resolve the one placeholder of their clone |
| A patch as the payload of a mutation | Deferred by the user on 2026-12-04 ([No partial writes](#no-partial-writes)) |
| Secret generate | Left as it is on the user's word until the broader secrets work. Secret create, set, rename and both moves are built since 2026-12-06 ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)) |
| The keyslots | They wait for the root key entity. Stated by the user on 2026-12-06 |
| The rejection of a user, and the writes that state new credentials | The link and session revokes, the account rename and the approval of a user are built since 2026-12-06 ([Entities stated without what no viewer receives](#entities-stated-without-what-no-viewer-receives)), which lists what did not fit |
| The cascades other than the eviction (built on 2026-12-07), the Nix store reset, and what is left of group E of the [Landscape](#landscape) | The writers of a request that are left are listed in [Writers that stay operations of the queue](#writers-that-stay-operations-of-the-queue) |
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

- A secret set with repinned deployments kept its endpoint until 2026-12-06. It is now a write of the group of secret values, with the checks a plain value set has.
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

Seven entities hold fields the browser never receives, so a client cannot state them whole:

| Entity | Hidden part |
|---|---|
| `User` | `authentication`, `password_hash` |
| `Secret` | `sealed` |
| `UserInvite`, `UserRecovery`, `NodeInvite`, `UserSession` | `token_hash` |
| `AgentSession` | `token.hash` |

Proposed here: split each into an entity the user sees and one it does not, such as the user and its credentials, or the secret and its sealed value versions. A generic write then always carries an entity the author can see in full, and the stored body stays the author's body. This is the pressure point named in [Entities with parts of different visibility](entity-state-trees.md#entities-with-parts-of-different-visibility).

Stated by the user on 2026-12-06: the target is that the hidden fields are not sent, a client receives the hash of each once writes are signed, and until then a specialist operation group takes these cases. Built that day as the group of viewed updates ([Entities stated without what no viewer receives](#entities-stated-without-what-no-viewer-receives)), whose pathway carries the hidden fields from the state. The account rename keeps its endpoint for a locked user and builds a write of that group. For a secret the server carries the hidden part from the stored version since 2026-12-06: a write of the group of secret placement states a secret with no sealed value, and the pathway gives it the one the state holds ([The value and the place of a secret](#the-value-and-the-place-of-a-secret)).

Since 2026-12-06 two groups take a secret whose value the writer states and the primary seals: the group of secret values and [the certificate of an ACME attempt](#the-certificate-of-an-acme-attempt). The user stated it as an intermediate state, to be replaced when secrets are wrapped twice.

## Cascades as reactions

Two writes derive a set of entities from a user's single decision. A third, the reject of a user, left the list on 2026-12-07: it deletes nothing ([The rejection of a user](#the-rejection-of-a-user)). Proposed here: each becomes one mutation by the user, and the cascade a reaction of the primary in the same block, the way the scheduler's rules run now.

| Decision | The user's mutation | The reaction |
|---|---|---|
| Evict a node | Node status `EVICTED` | System deployments on the node deleted, instances finalised with status tombstones, node status tombstone, machine keyslots deleted, chunks deleted or marked not local, ACME attempts updated |
| Replace credentials | Credentials updated | Every session of the user revoked |

The user signs what it decided. The primary signs what follows from it, which a verifier checks against the rules of core.

The eviction was built this way on 2026-12-07 ([the plan](node-writes-on-submit-plan.md), api.md, Nodes): an update of the node to `MEMBER_EVICTED` in the group of entity writes, refused by rule 10 while a deployment of a user is placed on the node, and `Engine.nodeEvicted` as a rule of the primary in the event after it. The chunks of the node are released as before, deleted when no archive holds them and marked not local otherwise. There is no force.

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

A cross-space secret move re-seals the value under the clone's id, so it waited on the secret split or a sealing hook. It was built with a sealing hook on 2026-12-06.

### C. Cascades

Evict, reject, and credential replacement. They join group A once the cascade is a reaction (see [Cascades as reactions](#cascades-as-reactions)). Evict joined it on 2026-12-07.

### D. Content the client cannot produce

| Endpoint | Path |
|---|---|
| Asset upload | Built on 2026-12-06 ([The content of an asset](#the-content-of-an-asset)). Splits in two: a content upload that is not logged and returns the storage key, SHA-256 and size; then a generic `Asset` create or update naming them. The server checks the content is stored |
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
- agent session request start, pickup, approve and create (the pickup is authored by the primary). The approve is a write of the group of viewed updates since 2026-12-06, and the request is a write an `AgentSessionInvite` authors since 2026-12-07;
- node enrollment accept and reject, and node invite create and revoke. The create and the revoke of a node invite go through the write since 2026-12-06. Since 2026-12-06 the accept signs nothing and pushes to no session: the machine reads its certificate ([The request of a node for enrolment](#the-request-of-a-node-for-enrolment));
- passkey delete (on hidden user fields until the user split).

## What stays its own endpoint

- Group E.
- Root key rotate, secrets unlock, password change.
- Asset content upload, as a content step before the generic write.
- Secret generate, until the broader secrets work. Secret create and set are writes of a group since 2026-12-06.

## Open points

- The form of a placeholder in the request. The form that is built is the assistant's choice.
- The split of `User` and `Secret`: the entity names, and where the value version of a secret lives.
- The shape of a refusal. Since 2026-12-06 a write is refused with one class ([The classes as built](#the-classes-as-built)). The value laws are stated in full, and a later phase of the pathway stops at the first refusal it finds.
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
8. **Responses differ by endpoint:** a `BlockFrame` receipt, the bare entity (spaces, directories, settings), or empty (deletes). The write answers with a receipt for every kind, inside a `WriteReply` since 2026-12-06. The settings endpoint still answers with the settings.
