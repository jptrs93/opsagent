# Tenant state engine

One writer owns the engine, its pending block and MatDB. The application
owns the event loop, timer, key custody, durable block log and the decisions
to cut a block and sync the materialisation.

## Redacted core state

[CoreVerifier](src/verifier.rs) accepts consecutive core frames from
genesis, including frames with no core writes. Each write sees the
previous write's result. References and unique names or ports are checked
against the complete write, so an atomic swap works. Scheduler events
record ordered instance transitions. If any check fails, the verifier
restores all rows and indexes touched by the frame.

- [Mutation checks](src/verifier/change.rs) share the writer's version
  rules. For unsplit entities, `unredacted` carries the whole record, so
  the verifier uses the primary's value validators and reference walk.
  For split entities, it checks the unredacted fields and compares the
  ordered `commitments` list where an operation must preserve it.
- [Operation shapes](src/verifier/operation.rs) constrain mutation kinds
  and order. The verifier checks visible move substitutions, immutable
  fields and [session transitions](src/verifier/sessions.rs).
- [Proposal checks](src/verifier/proposal.rs) use current unredacted rows,
  tombstone versions, reverse references and claims. An instance retains
  its original file pins and service account binding until finalization.
  A deployment edit cannot change those inputs retroactively.

The default verifier checks consistency of the supplied history.
`CoreVerifier::authenticated` adds [pinned control and seals](src/verifier/chain.rs),
[author proofs](src/verifier/authority.rs) and [visible rights](src/verifier/access.rs).
A verifier at the exact committed head can also use
[`commit_signed`](src/verifier/submit.rs) with a synchronous log. It
preflights a single prepared operation and its consequences against the
same rules, always verifying invitation proofs. This is a native API.
In the asynchronous path each author is checked against the pending
state [before application](src/verifier/admission.rs). The writer uses
the existing record and reference indexes. Only accepted writes reach
the appender. Signed browser operations use the same proposal digest.

Neither mode proves freshness, reproduces scheduling or validates
undisclosed contents. See the [scope and tests](../../../docs/engineering/signed-core.md).

## Shared log

Use one [blocklog](../blocklog/src/lib.rs) appender per log directory.
Create a `Committer<R>` on each engine thread with a clone of the appender.
Assign each tenant to exactly one thread. `R` contains the host's replies
for a batch. The [multi-tenant tests](src/integration/appender.rs) run
several engine threads against one file.

```rust
use blocklog::{Log, TenantId};
use datamodel::block::Block;
use datamodel::entities::core::NonEmptyBytes;
use engine::{Committer, Engine, Proposal, Result};
use std::{io, path::Path};

fn start(
    directory: &Path,
    id: TenantId,
    engine: Engine,
    now: i64,
    verify: impl FnMut(&TenantId, &Block) -> Result<()>,
    sign: impl FnOnce(&Proposal) -> io::Result<NonEmptyBytes>,
) -> Result<(Committer<()>, std::thread::JoinHandle<()>)> {
    // Example chunk and group limits in bytes. Start the thread once per log.
    let (appender, thread) = Log::open(directory, 1 << 30)?.start(1 << 20)?;
    let mut writer = Committer::new(appender);
    writer.attach(id, engine, verify)?;
    writer.run(id, |e| e.start_primary(1, 1, now), sign)?;
    Ok((writer, thread))
}
```

`attach` takes a newly created or reopened engine. It authenticates the
MatDB anchor and missing blocks through the supplied verifier and replays
the missing tail before the first live call. The host must bind signing
and verification to the tenant and protocol. The example uses primary
node 1 and epoch 1.

```rust
use blocklog::TenantId;
use datamodel::{block::Block, entities::core::NonEmptyBytes};
use engine::{Committer, Engine, Proposal, Result};
use std::io;

fn service<R>(
    writer: &mut Committer<R>,
    id: TenantId,
    drain_ready: impl FnOnce(&mut Engine) -> Result<R>,
    sign: impl FnOnce(&Proposal) -> io::Result<NonEmptyBytes>,
    mut publish: impl FnMut(TenantId, Option<Block>, R),
) -> Result<()> {
    while let Some(done) = writer.try_accept()? {
        publish(done.tenant, Some(done.block), done.replies);
    }
    // The caller's queue stays intact while this tenant is busy.
    if writer.ready(&id).is_some()
        && let Some(replies) = writer.run(id, drain_ready, sign)?
    {
        publish(id, None, replies);
    }
    Ok(())
}
```

- Drain a bounded batch of available operations inside `run`. Include
  ordinary per-request refusals in `R`. Returning an error from the
  closure abandons the whole batch. Propagate operator failures this way.
  Keep all externally visible effects outside the closure.
- With no writes, `run` returns the replies immediately. Otherwise it seals
  once, queues the signed block and retains the replies. Queue incoming
  writes and timer events for that tenant until it becomes ready again.
- After each successful sync the appender sends one ordered notice batch
  per participating committer and unparks its engine thread once. Drain
  `try_accept` before taking new input. Each call applies one block to MatDB
  and returns the block, entity changes and replies. Refresh the tenant's
  timer and project the committed block before processing its next batch.
  `require_replica` adds a signed receipt from a named standby before
  MatDB application and publication. The host provides the route. See
  [planned handover](../../../docs/future-work/primary-replication-and-acceptance-rule.md#rust-implementation).
- At shutdown, stop admitting work and drain `wait()?` until it returns
  `None`. Process the completions, `detach` and `close` each engine, drop
  every committer and appender handle, then join the appender thread.

## Committed reads and changes

`Engine::query(now, caller, query)` reads the committed head and committed
permission grants. Queries create no events. Authored writes continue to
use `submit` and include earlier accepted operations in the open block when
checking permissions. Application-only queries can return sensitive results
to the trusted host. See the [runtime protocol](../runtime/README.md).

A successful `Committer` completion includes `EntityChanges`, indexed by
entity series and ID across both core and reported streams. Each entry
records the preceding version, final version and deletion flag. The
block retains the intervening events. These transient changes identify
affected entries for readers. Consumers can read the published engine for
the corresponding values before advancing the tenant. The runtime owns
subscriber state, filtering and delivery.

## Write a block

After creation or log catch-up call `engine.start_primary(node_id, epoch, now)?`
once. All clock inputs are Unix milliseconds. Startup reconciles deployments
and surviving instances, rebuilds certificate deadlines and disconnects
sessions from the previous primary. This can leave writes waiting for commit.

Each operation gets exclusive access for the duration of the call. The first
accepted mutation establishes the block timestamp. Operations and wakeups
share the pending block until the end of the turn. For standalone tools
and tests, `engine.commit(log)?` runs the same seal and apply steps with
a synchronous `BlockLog`. An empty batch leaves the log untouched.
Use only one commit path for a tenant.

The engine re-exports `datamodel::operations::{Entity, EntityType, Mutation}`.
Convert a generated record with `.into()` to mix types in one operation.
The wire and log codecs still use `datamodel::block::Mutation` with a
header and encoded payload.

To regenerate the unions and external operation IDs from the repository root, run
`e2e inspect datamodel | python3 rust/crates/datamodel/generate_operations.py`.

```rust
use datamodel::block::{Block, EventHeader};
use datamodel::entities::core::{Label, Space, SpaceNumber};
use engine::{BlockLog, Caller, Mutation, Engine, Operation, Result, submission};

fn add_space(
    engine: &mut Engine,
    log: &mut impl BlockLog,
    time: i64,
    author: EventHeader,
    name: Label,
    caller: Caller,
) -> Result<(u64, Block)> {
    let request = Operation {
        header: EventHeader {
            operation_id: submission::ENTITY_WRITES,
            ..author
        },
        changes: vec![Mutation::Create(Space {
            id: SpaceNumber(0),
            name,
        }.into())],
        signature: None,
    };
    let applied = engine.submit(time, caller, request)?;
    let accepted = engine.commit(log)?.unwrap();
    Ok((applied[0].entity_id, accepted))
}
```

- `submit` takes the authenticated caller and an authored operation. The
  operation handler checks the request shape. The [engine](src/permissions.rs) checks
  the author, session and permissions against the state before the operation.
  It then checks version order, ownership of reports and entity laws.
- `submit_secret` takes a sealer for primary credentials. Space writes use
  `submit_protected`. The client supplies encrypted parts and the keeper
  seals the inner wrap under the assigned ID. Only sealed values reach
  storage. Placement updates reuse the stored ciphertext. The
  [custody suites](../custody/README.md) share these entry points.
- Specialist engine methods use the crate-private `Engine::write` directly.
  The closure sees the latest accepted writes through `&mut WriteContext`.
  It can return without writing if there is no work.
- For authored entity creates, supply ID zero. The engine assigns IDs
  from the tentative series counters. Deployment and instance IDs start
  at 2 because the node proxy uses 1. Status creates use the subject ID.
  Internal operations supply explicit IDs and can peek at
  `context.next_id(series)`.
- `EntityWrites` can batch independent creates. References must target
  entities already live before the write, including earlier writes in
  the open block. Pins may use a version updated in the same write.
- `Update { entity, version }` and `Delete { entity_type, id, version }`
  specify the version they produce. A rename writes a new version under
  the same ID. At commit the index reads the previous committed version
  and uses the final version in the batch to update name ownership.
- Rejected requests preserve earlier accepted operations. An error during
  reconciliation after acceptance returns `Error::Operator` and discards
  the batch. The next write or wakeup rebuilds the transient operator
  state from the committed head. All results are tentative until commit.

## Cross-space moves

The four [move operations](src/submission/moves.rs) require a cluster
administrator. Moving a secret used for HTTPS also requires permission to
manage that ingress and view secrets in the destination. Update each
affected certificate pin to the clone in the same operation.
The client computes any preview locally and sends one authored write.
For a deployment, first update or delete any grants or grant templates
that name its old ID. Delete or retarget each ingress in the original
space before the move. An unchanged reference blocks the move.

Next clone the source with ID zero and its new space, update each referring
deployment or network policy exactly once, then delete the original.
References to the clone use `2^52 + position` with a zero-based mutation
position. A deployment must be stopped and keep its resolved volume ID.
A file may change directory. All pins must reference the current source
version and become version 1 of the clone. An active instance that still
needs the old file blocks deletion.

The engine checks the supplied rewrites and validates the final state
against the staged reverse-reference index before accepting any mutation.
Use `submit` for deployment, plain value and asset moves. Asset moves
preserve the source content ID. A new asset or a content replacement
claims one [registered upload](src/assets.rs) in the same block. The
upload belongs to one session until its deadline. For `submit_secret_move`
the authorized client opens the source and encrypts under the destination
space key. The clone carries placement. Encrypted parts travel beside the
operation. The keeper seals the new inner wrap under the assigned ID.
Replay uses the stored result.

## Entity validation

Operation handlers prepare the full set of mutations with
`WriteContext::prepare_changes`. Calling `apply` validates, accepts and
records the proposal. The handler then calls any operators that need to
see the result. Rejection skips those calls.

Authored and internal writes share two passes in
[validation.rs](src/validation.rs). `validate_change` checks individual
values and transitions. `validate_proposal` checks uniqueness and
relationships against the complete staged operation. Both dispatch on
the generated entity union. The [deployment module](src/validation/deployment.rs)
lists the checks for a deployment and the checks on its dependants.

Split records carry both partitions directly. For a deployment the
[local check](../datamodel/src/dependencies.rs) validates the private
indexes against `deployment.unredacted.dependencies`. The second pass
checks those targets against the proposed state. Permission checks,
reverse references, pin indexes and worker input grants use the same
declaration. An environment variable and a mount can share an asset pin.
Changing a target during a move preserves the private indexes.

## Refusals

A check that refuses a write names what the write breaks. `Error` has one
variant for each class:

- `Law` names a state law of the data model by its constant in
  [`datamodel::laws`](../datamodel/src/generated/laws.rs).
  [generate_laws.py](../datamodel/generate_laws.py) writes one constant for
  each law of the core and reported modules, and the table the browser names
  a law from. Run it after a law is added, removed or renumbered.
- `Rule` names a rule of the operation of the write.
- `Form` states why a write is not in the form of a write.
- `Denied`, `Version`, `Stale`, `Missing`, `Referenced`, `Unavailable` and
  `Busy` state access, a version or a read that is out of date, a reference
  and the state of the primary.
- `Request` is a request that is not a write of entities and is out of form
  or out of place, such as a second subscription.
- `Exhausted` is a counter of ids or of versions that is spent.
- `Invalid` remains at the checks the data model has no law or rule for.
  [Remaining work](../../../docs/future-work/rust-primary-remaining-work.md#refusal-detail)
  lists them. A check leaves this class when its law is written.

Each check holds one law. A condition that covers two laws is written as
two checks, in the order the data model lists them. A helper that several
entity types share takes the law from its caller. `hold(condition, &law::X)`
is the short form of a check.

The engine stops at the first law a write breaks. A refusal names no
mutation and no field path.

Three kinds of condition are not refusals:

- **The host calls the engine out of order.** Attaching a tenant twice,
  starting the primary during a block or bootstrapping a tenant that is not
  empty is a fault of the host code. The engine asserts.
- **A block is not one a primary forms.** The verifier reads blocks that
  another process wrote. It answers `Chain`, which ends the replay.
- **What the host configured or restored does not fit the state.** A
  restored custody inventory that differs from the keys of the tenant, or a
  control statement that removes the configured durability peer, answers
  `Host`. It ends the start or the turn.

An entry point that serves one operation does not test the operation again.
The dispatcher chooses the entry point from the operation of the request,
and `WriteContext::submit` checks that the mutations fit that operation.

The [runtime](../runtime/src/tunnel.rs) sends each class as the refusal of
the [write contract](../../../datamodel/wire/write.dm). The
[dispatcher](../runtime/src/dispatch.rs) prints one line for each refused
write: the tenant, the author, the operation by its name in the data model,
the header of each mutation and the refusal. It prints no body, and no line
for `Busy`.

```text
Refused write: tenant 8b92…4505, UserSession(4), Client.EntityWrites, create Ingress: Ingress.hostname_unique (core.entity.Ingress@R43.3)
Refused write: tenant 8b92…4505, UserSession(4), Client.EntityWrites, delete Deployment 31 at v3: Deployment 31 is still referenced by Ingress 12
```

A create states no id, because the engine assigns it after the checks. A
referenced entity names the first entity found that holds the reference.

## Authorization

The host authenticates the credential and supplies a tenant-local `Caller`
independently of the request. A connection binds one user, agent or
instance session. The engine resolves the owner and expiry, checks the
session on every write and requires the header to match. Node and invite
callers can only use their specific operations. The control policy selects trusted primary admission or verified core writes.
Control successors always require signatures from the preceding policy.

The [grant index](src/permissions/index.rs) stores enabled grant IDs by
user, service account and the all-users selector. The evaluator loads the
matching grants and templates once per operation. A [rule](src/permissions/rules.rs)
is an effect and the rule of one entity kind, with the permissions of that
kind and the scope that the kind has: spaces or exact deployments for a
deployment, spaces for a secret, a plain value and an asset, and all or
exact service accounts. The evaluator has one question per kind. A rule with exact
deployments or accounts does not cover a create. Deny takes precedence.
A space is visible to whoever holds, after the denies, any permission on
anything in it or on what is made there later, or holds `space.manage`. A
rule on exact deployments shows the space of each deployment it names.
Agents need delegated allows. A cluster administrator is a user who holds
`access.write`, in person or through an agent session with a delegated allow
of it. The two
[built-in templates](src/permissions/builtin.rs) list their permissions. The [write checks](src/permissions/writes.rs)
use the saved entity for ownership and the proposed values for new access.
A grant can affect the next operation in the same block. It cannot authorize
its own creation. The complete proposed state must preserve an existing
last administrator.

For a new tenant, trusted provisioning can call `bootstrap_access` after
`start_primary` and before the first commit to install initial users,
sessions, root keys, templates and grants with explicit IDs. This entry
point is unavailable through connection requests.

## Cluster identity

[Cluster provisioning](src/cluster.rs) runs after `start_primary`. System 9
creates the configured primary if needed and installs six
sealed secrets in one write. They are system secrets: secrets with no space,
under `cluster.view` and `cluster.configure` in place of the permissions of
a secret. There is no space 0. The cluster CA, primary and independent
workload CA each have a certificate and key. Each secret is sealed under its
assigned ID. System 10 replaces only the primary certificate. User writes, reveal,
deployment pins and system settings cannot use the `internal.*` system
secrets. A system secret with another name is the cluster admin's: the
settings may pin it and a holder of `cluster.configure` may reveal it. No
deployment pins a system secret and none moves.

`enrollment_state` resolves the public key identifier through the existing
committed node index. Approval and rejection are ordinary node updates.
A cancelled request or evicted member cannot obtain certificates. Collection
and renewal require no per-node certificate table, stored CSR or log event.

[Member inputs](src/resources.rs) use the placement index and the exact
deployment versions each running instance pins. Serving, standby and
draining targets can start sessions and fetch inputs. Existing sessions
can finish during termination. The [observability reads](src/observability.rs)
resolve log access, historical placement and run metadata at the committed head.

[Chunk inventory](src/archive.rs) uses a node and day index for reconciliation
and a pending subset for upload assignment. A missing kind leaves its rows
alone. An empty list releases local copies in the range. The primary authors
System 11 on change. System 12 marks verified objects after checking ownership,
identity, size and digest again against staged rows. Retries that change
nothing produce no event.

## Invites, approval and recovery

Node invitations use `ENTITY_WRITES` for the policy and `VIEWED_UPDATES`
for revocation. In the [signed flow](../../../docs/engineering/signed-core.md#node-invitations)
each copy carries an independent `NodeInviteKey` create. Registering
it assigns an ID without consuming a use. The copy signs the node
request using that ID. The [primary](src/permissions/links.rs) and
[authenticated verifier](src/verifier/authority/links.rs) recheck
the issuer’s live signing authority, `node.enrol` and the parent policy.
Approving the pending node requires a separate user write.

The pending entity in an [invite request](src/submission/invites.rs)
has ID zero. The event author and the new entity's invite field identify
the same parent. The caller supplies no invite version or counter.

| Operation | Author | Created entity |
|---|---|---|
| `ENROLLMENT_REQUEST` | Node invite | Node requesting enrolment |
| `REQUEST_AGENT_SESSION` | Agent session invite | Pending session for the link owner |
| `ACCEPT_INVITE` | User invite | Locked user awaiting approval and, on the signed path, the initial user key |

The engine checks the link at the request time.
After admission the responsible operator increments `uses` in a separate
primary event before the next request. Rejection during admission consumes
nothing. Rejecting the resulting user, node or session leaves the use spent.

[User approval](src/submission/users.rs) takes one user update
from a cluster administrator and any chosen grant creates for that user
alone. The engine preserves hidden credentials, assigns grant IDs and keeps the supplied
signature on the single approver event. Rejecting an invited user and
reactivating a recovering user each require just the status update.

In `VerifiedWrites`, activating a user after invitation or recovery,
creating a service account, approving a worker's enrolment, or changing
any grant or grant template requires the author's permanent `UserKey`
to sign the entire proposal.
This includes deployment moves that edit grants. The writer and verifier
[select the key type](../datamodel/src/authority.rs) using the mutations
and preceding state. User approval also binds the pending user's unrevoked
keys. Rejection and agent approval still use a session key.

`VIEWED_UPDATES` also handles account renames and session decisions. Pending agent
requests expire after ten minutes without a timer write.

For [account recovery](src/operators/users.rs), the host checks the link
or root key and supplies an already hashed password, or `None` for
passwordless recovery. `redeem_recovery` locks the user until approval.
For `recover_with_root_key` the engine checks that the target is an
administrator and leaves the account active. Both clear passkeys. The
[session operator](src/operators/sessions.rs) then closes sessions and
revokes open agent invites in a primary event when needed.

## Ingress

[Ingress](../../../datamodel/entities/core/ingress.dm) is a separate core
record. Create its target first. The [validator](src/validation/ingress.rs)
checks ownership, space, ports, selectors and certificate pins against
the staged proposal. Each hostname has a single owner in
`names.ingresses`. Reverse references from the target deployment locate
its publications. Domain policy edits check all current owners.

The [certificate operator](src/operators/certificates/routes.rs) follows
current ingress and node inventory changes independently of scheduling.
A stopped target can still publish. Ingress updates never keep old routes
alive through pinned instances. [Member input access](src/resources.rs)
uses the exact custom pin or the last successful ACME issuance only while
the node publishes the name. A replacement issuer or challenge method
invalidates reports for the old order immediately.

## Scheduling

An entity write collects deployment IDs and node evictions while preparing
the proposal. After acceptance, eviction cleanup adds any other affected
deployments. The [scheduler](src/operators/scheduler.rs) reconciles the
combined set once in ID order. A secret value write only invokes the
scheduler if it also updates deployments.

Reconciliation finishes before the next operation. The returned mutation
headers describe the caller's own writes. The primary records its instance
mutations in a separate core event in the same block. Replay applies those
events directly.

For a recreate upgrade the old instance holds its reservation until the
node confirms it stopped. For rollover the new instance can run in standby
while the old one serves. Promotion starts a drain. A drain can finish
only in a later block.

### Driving the writer

After each interaction with the engine, including startup, commit and
drain release, read `engine.next_wakeup()`. Arm or replace one timer
for the returned absolute time. Cancel it on `None`. A write can bring the
next wakeup forward. If already due, run the writer again immediately.

On timer delivery, call `engine.wake(now)?` with the current clock and read
the deadline again. The engine checks which operators are due. An early or
superseded timer is harmless. A due assessment can leave no pending writes.
A wakeup shares the same batch policy as other operations.

- The [runtime tracker](../runtime/src/drains.rs) determines which drains
  have no outstanding worker sessions. At the start of the next writable
  turn call `engine.wake_with_releases(now, instances)?` before ordinary
  requests, even when no timer is due. The scheduler reconciles deployments
  with released or expired drains. Publication retires the releases.
  Live drains expire 30 seconds after acceptance. The startup sweep moves
  inherited drains to `Terminate` immediately. Standby promotion still
  follows the normal readiness rules.
- Feed the [node lifecycle operator](src/operators/nodes.rs) through
  `node_connected`, `node_requested` and `node_disconnected`. The primary
  writes these observations under `System.ObserveNode@3`.
  `invalidate_node_runtime` resets a node's
  observations after restore. Eviction also retires its instances,
  removes machine keyslots and local-only chunks, and clears the local
  flag on archived chunks.
- Signal key availability with `engine.set_secrets_unlocked(now, unlocked)?`.
  The [certificate manager](src/operators/certificates.rs) tracks current
  and pinned HTTPS routes, answering nodes, open attempts, retry times and
  renewal at two thirds of certificate lifetime. It requests work through
  state changes. Issuers perform ACME I/O outside the writer.
- Submit challenge, readiness and failure reports through `submit`.
  Use `submit_certificate` to record the certificate and its secret in
  one operation. The issuer checks the key and encrypts it under system
  custody. The primary checks the public chain, hostname and validity
  interval. Each publisher checks the recovered key against the chain.
  For a new secret the authored reference uses the first mutation's
  placeholder ID `1 << 52`. The engine assigns the actual secret ID.

## Index staging

Each specialist index keeps its committed entries and a reusable buffer
of key changes. An accepted length separates earlier operations from the
current proposal. A rejected operation truncates only the proposal.
Releases precede claims so two entities can exchange names in one write.

Use `context.view().deployment_owner(space, &name)`, `context.view().space(&label)`
or `context.view().vault_entry(&key)` to see accepted changes in the open
block. Outside a block, the corresponding committed indexes are
`engine.indexes().laws.deployments.names`, `engine.indexes().laws.names`
and `engine.indexes().laws.files`.

Discarding a pending block clears staging. On commit, MatDB's
`TenantIndexes::apply` clears it before deriving changes from the published
batch. The same callback handles replay. The entity index only needs
committed state.

## Durability and recovery

A write is atomic across all its mutations. During normal operation the
runtime processes queued writes and replies to live callers. Only shutdown
or a crash can abandon work without a decision or lose a decision on a
still-live tunnel. A missing reply does not establish whether a write
committed. See the [runtime contract](../runtime/README.md#write-and-shutdown-contract).

The synchronous adapter uses the caller’s `BlockLog` to sign and durably
append a block. A successful append precedes
one MatDB commit for both streams. Only then does the engine return the
accepted block. An append with an uncertain outcome, a failed materialisation
or a failed sync stops further writes. Reopen and check the accepted log.

Use `sync` periodically for committed state. Commit or discard the pending
batch before `close` on graceful shutdown. Dropping an engine
does no final sync. Use `open` to read the last durable MatDB root, then
`catch_up` with the matching head block and its successors. For an empty
file start with block 1. `rebuild` creates and syncs a new file from genesis.
Recovery advances one complete block at a time.

The log owner must authenticate blocks. `verify_next` checks the sequence,
epoch, mutations, stream hashes and state roots without applying a block.
`replay` and `replay_encoded` perform the same checks and materialise the
result without invoking authorization, sealing secrets or appending again.
The group hash uses the provisional additive SHA-256 calculation from the
replay benchmark. Each series digest additionally binds the next entity ID
and the counts of pruned entities and versions. A series with only these
facts still contributes to its stream root. See the [hash scheme](../../../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
for the byte order and input selection. Logs sealed with the previous
element-only roots require rewriting and rebuilding their checkpoints.
The production set hash and signature protocol remain open.

## Read state

Read a generated record with `engine.latest::<Deployment>(id)`,
`engine.version::<Deployment>(id, version)` or `engine.history::<Deployment>(id)`.
Each `Version<Deployment>` has write metadata and an optional value. A
retained delete has metadata alone. `indexes().laws` exposes committed
claims, references and enabled policy IDs. `indexes().entities` holds latest
version numbers, tombstones and instance membership by deployment.
Use `context.view()` for staged name ownership, references and policy checks.

The [history queries](src/history.rs) check deployment view access against
the last live space. A deployment keeps its space throughout its lifetime.
`deployment_history` includes finalized instances and all retained status
versions. `recently_deleted` scans a disposable index of deletion write,
deployment ID and space. Only the selected page loads bodies. On deletion
and index rebuild the engine reads the last live version to recover the
space. Retention must keep that version while the deletion is listed.

The [minimum materialised state](../../../datamodel/materialised/min_materialised_state.dm)
describes the information needed to recompute each stream root. Its
[hash scheme](../../../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
fixes how the inputs combine. The physical layout and indexes are local
choices. The [projection crate](../projection) derives viewer and node
forests from published state. The engine never constructs full nested
trees or uses presentation paths for validation or hashing.

## Scope

The [entity series](src/series.rs) have typed storage and replay. The authored operations
implemented here are entity writes, cross-space moves, instance statuses, secret values,
secret placements, repository store resets, node reports, node statuses, ACME attempt writes,
instance sessions, invite requests, viewed updates and user approval.
Other authored operations are rejected. Remaining specialist operations
and full model validation still need ports. Genesis records a
`RetentionPolicy` with every class set to `Forever`. The engine rejects
finite retention and keeps every version. MatDB compaction is independent of retention.
