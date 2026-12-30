# Tenant state engine

One writer owns the engine, its pending block and MatDB. The application
owns the event loop, timer, key custody, durable block log and the decisions
to cut a block and sync the materialisation.

## Redacted core state

[CoreVerifier](src/verifier.rs) checks the core hash chain from genesis.
Historical frames may skip reported-only blocks. The verifier checks
global write positions. A frame with a control decision follows its exact
predecessor and holds the decision as the first write of its block. All
mutations of a mixed write contribute to its hash. Only its core
mutations advance the verifier's state.

Each write sees the previous write's result. References and unique names
or ports are checked against the complete write, so an atomic swap works.
Scheduler events record ordered instance transitions. If any check fails,
the verifier restores all rows and indexes touched by the frame.

- [Mutation checks](src/verifier/change.rs) share the writer's version
  rules. For unsplit entities, `unredacted` carries the whole record, so
  the verifier uses the leader's value validators and reference walk.
  For split entities, it checks the unredacted fields and compares the
  ordered `commitments` list where an operation must preserve it.
- [Operation shapes](src/verifier/operation.rs) constrain mutation kinds
  and order. The verifier checks visible move substitutions, immutable
  fields and [session transitions](src/verifier/sessions.rs).
- [Proposal checks](src/verifier/proposal.rs) use current unredacted rows,
  tombstone versions, reverse references and claims. An instance retains
  its original file pins and service account binding until finalization.
  A deployment edit cannot change those inputs retroactively.

The default verifier checks consistency of the supplied history. It
accepts [each control decision](src/verifier/chain.rs) against the control
state before it, derives the effects of the decision again and checks the
leadership epoch and the seal of every block under the state that results.
`CoreVerifier::authenticated` adds the pinned cluster ID,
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
and verification to the tenant and protocol. The example starts the
leader on node 1 in leadership epoch 1.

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
  `require_replica` adds a signed receipt from a standby principal
  before MatDB application and publication. The host provides the route. See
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
entity series and ID across both Core and Reported partitions. Each entry
records the preceding version, final version and deletion flag. The
block retains the intervening events. These transient changes identify
affected entries for readers. Consumers can read the published engine for
the corresponding values before advancing the tenant. The runtime owns
subscriber state, filtering and delivery.

## Write a block

After creation or log catch-up call `engine.start_primary(node_id, epoch, now)?`
once. On a founded tenant the node is the one bound to the leader's
principal and the epoch is the leadership epoch. Any other pair answers
`Denied`. All clock inputs are Unix milliseconds. Startup reconciles deployments
and surviving instances, rebuilds certificate deadlines and disconnects
sessions from the previous leader. This can leave writes waiting for commit.

Each operation gets exclusive access for the duration of the call. The first
accepted mutation establishes the block timestamp. Operations and wakeups
share the pending block until the end of the turn. For standalone tools
and tests, `engine.commit(log)?` runs the same seal and apply steps with
a synchronous `BlockLog`. An empty batch leaves the log untouched.
Use only one commit path for a tenant.

The engine re-exports `datamodel::operations::{Change, Entity, EntityType, EntityView, Mutation}`.
Convert a generated record with `.into()` to mix types in one operation.
An operation holds each mutation as a `Change`: the canonical bytes of
its entity under a view. A `Mutation` that this process authored becomes
a `Change` with `.into()`, which encodes it once. The write of a peer
becomes one with `Change::validated`, which keeps the bytes of its frame.
The accepted `datamodel::block::Mutation` has a header and a complete
encoded entity, absent on deletion. The [physical block encoding](../../../spec/index.html#mutation-body-encoding)
uses `header@1` and `full@2`. Block format 5 rejects the reserved patch tag.

To regenerate the unions and external operation IDs from the repository root, run
`bunait inspect datamodel | python3 rust/crates/datamodel/generate_operations.py`.

This example takes a proposal signed by a temporary user key. The
signature binds the `ENTITY_WRITES` header, including the author's
time and fresh 8-byte nonce, and the complete space creation shown here.

```rust
use datamodel::block::{Block, EventHeader};
use datamodel::entities::core::{Label, NonEmptyBytes, Space, SpaceNumber};
use engine::{BlockLog, Caller, Mutation, Engine, Operation, Result, submission};

fn add_space(
    engine: &mut Engine,
    log: &mut impl BlockLog,
    time: i64,
    author: EventHeader,
    proof: NonEmptyBytes,
    name: Label,
    caller: Caller,
) -> Result<(u64, Block)> {
    let request = Operation {
        signing_context_hint: None,
        header: EventHeader {
            operation_id: submission::ENTITY_WRITES,
            ..author
        },
        changes: vec![Mutation::Create(Space {
            id: SpaceNumber(0),
            name,
        }.into()).into()],
        signature: Some(proof),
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
  The [replay window](src/verifier/admission.rs) covers signed and
  unsigned proposals. A second acceptance with the same author kind,
  author, time and nonce is refused. `RegisterLinkKey` uses this same
  window. Copy public keys must also remain unique across all four
  link types, including after the parent closes.
- `submit_protected` takes the value of a secret and the scope of the key
  it is sealed to. The client supplies encrypted parts and the secret guard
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
operation. The secret guard seals the new inner wrap under the assigned ID.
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

A node states its addresses in one form: no IPv4 address mapped into
IPv6, and its host addresses in the ascending order of their text, none
twice. [`reported_form`](src/validation/enrollment.rs) checks it at the
request for enrolment and at every node report, on the leader and in a
verifier. A request out of form is refused with `Rule::NodeEnrollmentForm`
and a report with `Rule::NodeReportForm`. The WireGuard public key of a
node is 32 bytes by its type and has no check of its value. No two member
nodes hold the same key (`law::NODE_MEMBER_WG_PUBLIC_KEY`). The index
holds the key of each node whose status is `MemberActive` or
`MemberDraining`, so the law is checked when a request is accepted and
when a member reports. A request, a cancelled request and an evicted node
hold no key in it.

A value a node reports has a bounded form, which the laws of its
[scalar](../../../datamodel/entities/core/scalars.dm) state:
`SoftwareVersion`, `ImageReference`, `DeviceId`, `DeviceModel`,
`AccountName`, `AcmeToken` and `AcmeKeyAuthorization`. The helpers in
[validation.rs](src/validation.rs) check them in the node, the status of
a node, the status of an instance and an ACME attempt. A node states at
most 256 host addresses, 64 devices and 256 missing accounts, and a run
at most 64 devices. A status holds no text: a failure is a value of an
enumeration.

A write that states what the engine holds is refused with
`Rule::Unchanged`. This includes the status of an instance and the status
of a node, whose version is otherwise the only thing a repeat would
change. Within one write of instance statuses, a status that equals the
one before it of the same instance is refused the same way
([`instance_statuses`](src/submission.rs)). A reset of a Nix store is the
one write that may repeat its value. Versions stay consecutive after a
refusal, because a refused write changes nothing.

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
  each law of the block, core, reported and control modules, and the table
  the browser names a law from. Run it after a law is added, removed or
  renumbered.
- `Access` names an access law by its constant in the same file. The
  generator writes one for each access law of `ControlWrite`. Every other
  access check answers `Denied`.
- `Rule` names a rule of the operation of the write.
- `Form` states why a write is not in the form of a write.
- `Denied`, `Version`, `Stale`, `Missing`, `Referenced`, `Unavailable` and
  `Busy` state access, a version or a read that is out of date, a reference
  and the state of the leader. A control decision or a write of the root
  under another control sequence number, and a key request under another
  control head, answer `Stale`.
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
  starting the leader during a block or bootstrapping a tenant that is not
  empty is a fault of the host code. The engine asserts.
- **A block is not one a leader forms.** The verifier reads blocks that
  another process wrote. It answers `Chain`, which ends the replay.
- **What the host configured does not fit the state.** A control decision
  that removes the standby of the configured durability peer answers
  `Host`. At startup the [member listener](../edge/src/cluster.rs) also
  rejects a local TLS key that differs from the verified leader pin.

An entry point that serves one operation does not test the operation again.
The dispatcher chooses the entry point from the operation of the request,
and `WriteContext::submit` checks that the mutations fit that operation.

The [runtime](../runtime/src/tunnel.rs) sends each class as the refusal of
the [write contract](../../../datamodel/wire/write.dm). The
[dispatcher](../runtime/src/dispatch.rs) prints one line for each refused
write: the tenant, the author, the operation by its name in the data model,
the header of each of the first eight mutations, the number of the rest and
the refusal. For a write with no session it prints the number of mutations
in place of their headers. It prints no body, and no line for `Busy`.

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
session on every ordinary write and matches the author kind and ID.
Only workloads name their session in new proposals. In both trust
modes the node signs the session creation, including the workload public
key. Every service account write must carry a proof from that key.
Member proposals also need a node signature, even for status reports
that affect only the reported stream. Node and invite callers can only
use their specific operations. The leader requires a signature on new
human and agent core proposals in both trust modes. The trusted
leader still constructs an unsigned write for a Nix store reset.
Historical `TrustedLeader` blocks can contain unsigned writes and
instance sessions without a signing key.
A control decision after the founding one always carries the signatures
that the control state before it requires.

The [grant index](src/permissions/index.rs) distinguishes users, all
users, space accounts and cluster accounts. Two account types can have
the same numeric ID. The [evaluator](src/permissions/rules.rs) loads
matching grants and templates once per operation. Exact targets cannot
cover creation. A matching deny takes precedence. Agents additionally
need delegated allows.

A space account can act only in its own space. A cluster account can
hold cluster grants and separate space grants. Check the account kind
and ID against the instance's pinned deployment version. Evaluate its
current grants on each use. Changing a deployment requires permission
to run as both the old and new accounts. Deleting one with a cluster
account also requires `cluster_service_account.run_as`.

A space is visible through an effective permission there, `space.manage`
or the power to recover its administration. Only users may manage access
or recover administration. The last-administrator check counts approved
users with `cluster_access.manage`. The two
[built-in templates](src/permissions/builtin.rs) list their permissions. The [write checks](src/permissions/writes.rs)
use the saved entity for ownership and the proposed values for new access.
A grant can affect the next operation in the same block. It cannot authorize
its own creation. The complete proposed state must preserve an existing
last administrator.

For a new tenant, trusted provisioning can call `bootstrap_access` after
the founding decision and before the first commit to install initial
users, sessions, templates and grants with explicit IDs, and the first
guard key with its recovery copy for the guard recipient. This entry
point is unavailable through connection requests.

## Cluster identity

[Cluster provisioning](src/cluster.rs) runs after the founding decision,
which may also admit a local worker. `bootstrap_cluster` reserves the first
epochs of the ingress scope and of the leader scope. System 9 installs two
sealed secrets in one write. They are system secrets: secrets with no space,
under `cluster.view` and `cluster.configure` in place of the permissions of
a secret. There is no space 0. The workload CA certificate and key
are sealed to the key of the leader scope under their assigned IDs.
User writes, reveal,
deployment pins and system settings cannot use the `internal.*` system
secrets. A system secret with another name is the cluster admin's: the
settings may pin it and a holder of `cluster.configure` may reveal it. No
deployment pins a system secret and none moves.

`enrollment_state` resolves the TLS key fingerprint through the existing
committed node index. Approval and rejection are ordinary node updates.
A cancelled request or evicted member cannot collect an accepted
result. No certificate issuance or log event is needed at collection.

The engine states `principal_id` on every stored node: the live principal
with the signing key of a member, none otherwise (`law::NODE_NODE_IDENTITY`).
An update by an author leaves it as stored (`Rule::NodeFieldsFixed`).
Approval creates no custody entitlement. Eviction is refused while the principal of the node
leads, is a standby or holds an entitlement
(`law::NODE_EVICTION_NEEDS_NO_APPOINTMENT`).

[Member inputs](src/resources.rs) use the placement index and the exact
deployment versions each running instance pins. Serving, standby and
draining targets can start sessions and fetch inputs. Existing sessions
can finish during termination. The [observability reads](src/observability.rs)
resolve log access, historical placement and run metadata at the committed head.

[Chunk inventory](src/archive.rs) uses a node and day index for reconciliation
and a pending subset for upload assignment. A missing kind leaves its rows
alone. An empty list releases local copies in the range. The leader authors
System 11 on change. System 12 marks verified objects after checking ownership,
identity, size and digest again against staged rows. Retries that change
nothing produce no event. One inventory lists at most 4,096 chunks and one
report of uploads names at most 64. A node holds at most 100,000 chunks of
each kind without an archive copy. The count includes the writes of the
open block, and a chunk over it is refused by the law of its kind.

## Invites, approval and recovery

Before sharing a link, the issuer registers a fresh public key with
`RegisterLinkKey`. A live `UserSigningKey` signs this ordinary create.
The leader assigns a `UserInviteKey`, `UserRecoveryKey`, `NodeInviteKey`
or `AgentSessionInviteKey` ID. Registration consumes no use. The holder
keeps the copy's private key and identifies the registered key by ID.

A registered copy survives the temporary signing key's expiry or
revocation. At each use the [engine](src/permissions/links.rs) checks
the issuer's permanent `UserKey`, active user, current permissions and
the parent policy. User invitations and recovery require a cluster
administrator. [Node invitations](../../../docs/engineering/signed-core.md#node-invitations)
require `node.enrol`. Only the owner can issue an agent invitation.
The [authenticated verifier](src/verifier/authority/links.rs) checks
registrations and core redemptions in `VerifiedWrites`.

The pending entity in an [invite request](src/submission/invites.rs)
has ID zero. The event author and the new entity's invite field identify
the same parent. The caller supplies no invite version or counter.

| Operation | Author | Created entity |
|---|---|---|
| `ENROLLMENT_REQUEST` | Node invite | Node requesting enrolment |
| `REQUEST_AGENT_SESSION` | Agent session invite | Pending session for the link owner |
| `ACCEPT_INVITE` | User invite | Locked user awaiting approval and the initial user key |

An agent signs a request intent naming the copy key, parent invite and
proposed agent signing key. The runtime verifies the signature and
supplies the authenticated copy ID to the engine. The engine checks
the parent binding against staged state before accepting the request.
After admission the responsible operator increments `uses` in a separate
event of the leader before the next request. Rejection during admission consumes
nothing. Rejecting the resulting user, node or session leaves the use spent.

[User approval](src/submission/users.rs) takes one user update
from a cluster administrator and any chosen grant creates for that user
alone. The engine checks the complete user, assigns grant IDs and keeps the supplied
signature on the single approver event. Rejecting an invited user and
reactivating a recovering user each require just the status update.

In either mode, activating a user after invitation or recovery,
creating a service account, approving a worker's enrolment, changing
the public origin or changing any grant or grant template requires the
author's permanent `UserKey` to sign the entire proposal.
This includes deployment moves that edit grants. The writer and verifier
[select the key type](../datamodel/src/authority.rs) using the mutations
and preceding state. User approval also binds the pending user's unrevoked
keys. Rejection and agent approval use a temporary signing key.

Permanent keys are Ed25519, native P-256 or WebAuthn ES256. The
application checks a fresh login challenge. The [engine](src/permissions/account.rs)
rechecks the active account and key before issuing a read session. A
read bearer cannot sign a write. The permanent key signs `EnableWrites`
to delegate to a temporary signing key and signs all permanent key
registrations and revocations. Explicit revocation must leave an active
user with at least one live permanent key.

Every new `User` is followed by a `UserProfile` with the same ID.
`EntityWrites` permits the active owner to update their `UserProfile`
to change their name. The account and profile have separate versions. For user invitations and recovery, `CheckSignedLink`
requires proof over the operation and registered copy ID before returning
the copy record and any recovery plan. The holder signs the complete
redemption with the copy key.

Each explicit revocation updates one complete record at the next version. Only the status changes.
The leader authenticates read-session updates using the bound connection
in both modes. Signing keys and links use the ordinary core rules. Approval
and collection of a requested agent key each trigger a reported session
update in the same block. A core verifier needs only the key history
for signing authority. Pending requests expire after ten minutes and
approvals after fifteen minutes without a timer write.

A [control decision](src/control.rs) is the first write of its block, by
`System.ApplyControl`. `Engine::apply_control` accepts the next version of
`ControlWrite` through the [control crate](../control/README.md) against
the control state before it and stages the state that results. That state
governs the rest of the block and its seal, and `Engine::control` returns
it once the block is published. The [specification](../../../spec/index.html#applying-a-control-write)
owns the rules. A decision that changes the leader or the signing key of
the leader updates `LeaderAssignment`, and that update opens the next
leadership epoch. Its `resume_from` names the exact head, and
`control::resume_from` reads it for the leader, a replica and the
redacted verifier. A decision that opens an epoch is alone in its block:
the engine answers `Busy` to any other write until it commits the block, and
a replica and the redacted verifier refuse a block that holds more. The
redacted verifier reads the final write position, which counts the
reported-only writes that a core frame leaves out. Any other decision keeps
the epoch and may share its block with the writes that follow. The host
uses `ControlInput` for optional node admissions and for the incoming
machine's key material on a leader replacement. A leader or standby
can serve without an enrolled node.

The same write holds the [effects](src/control/effects.rs) that the
[`control_effects` laws](../../../datamodel/entities/core/control_write.dm)
require, including rekeying nodes, admitting or evicting a
control-only node, reserving key epochs or deleting pairs after a loss of
coverage, revoking temporary signing keys and deleting instance sessions
on a change to `VerifiedWrites`.
The leader, full replay and the redacted verifier use the same functions
to select the public records from the state before the decision and to
derive the list. Both replay paths compare the public effects with the
write. Full replay also checks the hidden fields, while the redacted
verifier checks the commitments for fields that must stay unchanged.
`Engine::control_effects` gives the commitment that the signers of a
leader replacement sign in `ControlChanges.effects`.

Custody authority comes from the control state. A node acts for the
principal it is bound to. `acquire_custody` requires the custody
entitlement of that principal for a key of a space or of ingress, and
the leader alone acquires a key of the leader scope. `check_key_request`
requires the same entitlement for a share of such a key, and the standby
assignment of the principal for a guard version, a leader share or a key
of the leader scope. The leader, full replay and the redacted verifier
each check the possession proofs of a mint contribution and of a pair in
the write that creates it, under the control head current for that write.
The pairs of a leader replacement are proven under the head before the
decision, because the decision commits to them. A later decision leaves a
live pair valid. The proofs show that a party knows each share. They do
not show who that is.

[`RotateGuardKey`](src/custody/guard.rs) creates the next guard version
with no commitment. The leader calls `establish_guard_key` with the
commitment and one recovery copy for the current guard recipient. A
decision after which a leader or standby holds neither role
[reserves](../../../spec/index.html#rotation-after-a-leader-or-standby-leaves)
the next guard version and the next epoch of the leader scope in its own
write, unless one is pending. A key record enters the state only through
the operation that owns it.

A [recovery copy](src/custody/recovery.rs) names one version of a wrapping
recipient, and a new copy names the current recipient of its purpose.
`rewrap_custody` records the copy that a holder signed, `rewrap_guard_key`
the copy of the leader and `rewrap_recovery` the copies in a write of the
root. `retire_recovery_copies` deletes a copy for an earlier reference
where a copy of the same material for the current one exists.
`recovery_copies` reads the copies of one recipient reference. The
[key reconciler](src/custody/reconcile.rs) derives the pending key work
and the recovery coverage from the control state, the stored keys, pairs
and copies and the holdings that nodes report. It stores nothing.
`Engine::key_work` and `control_status` return its result.

The signers of the [root](src/verifier/proof.rs) sign creation or recovery of
an administrator and the two writes of recovery copies in a
`RootWriteProof`. The author ID of the write is the current control
sequence number and the proof binds the control head. The writer, full
replay and the authenticated verifier check it in either trust mode.
The engine accepts a write of
the root for seven days after its author time. Recovery replaces every
live permanent key. A link
recovery locks the user until approval and root recovery leaves the
administrator active. The [session operator](src/operators/sessions.rs)
closes sessions and revokes open agent invitations in the immediately
following write of the same block when needed. A full replay of signed recovery checks the
complete cleanup. A verified core replay checks the exact set of open
invitations and the visible fields of any accompanying session changes.

## Ingress

[Ingress](../../../datamodel/entities/core/ingress.dm) is a separate core
record. Create its target first. The [validator](src/validation/ingress.rs)
checks ownership, space, ports, domain allocations and certificate pins against
the staged proposal. Each hostname has a single owner in
`names.ingresses`. Reverse references from the target deployment locate
its publications. Allocation edits must keep all surviving hostnames covered.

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
headers describe the caller's own writes. The leader records its instance
mutations in a separate core event in the same block. Replay applies those
events directly.

Dynamic placement is limited to stateless workloads. Prefer the eligible
incumbent, then the lowest eligible worker ID with capacity. A move
allocates a fresh instance. The validity checks cover eligibility,
capacity and listener conflicts independently of that preference.
The [source checks](src/sources.rs) use the pinned definition for
input approval and the live definition for availability and credential
release. See [approving a source input](../sources/README.md).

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
  `node_connected`, `node_requested` and `node_disconnected`. The leader
  writes these observations under `System.ObserveNode@3`.
  `invalidate_node_runtime` resets a node's
  observations after restore. Eviction also retires its instances,
  removes local-only chunks and clears the local flag on archived
  chunks.
- Signal key availability with `engine.set_secrets_unlocked(now, unlocked)?`.
  The [certificate manager](src/operators/certificates.rs) tracks current
  and pinned HTTPS routes, answering nodes, open attempts, retry times and
  renewal at two thirds of certificate lifetime. It requests work through
  state changes. Issuers perform ACME I/O outside the writer.
- Submit challenge, readiness and failure reports through `submit`.
  Use `submit_certificate` to record the certificate and its secret in
  one operation. The issuer checks the key and encrypts it to the key of
  the ingress scope. The leader checks the public chain, hostname and validity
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
batch. The same callback handles replay. A separate pending version
index points to the encoded mutation in the open block as soon as it
is accepted, including during a scheduling pass. The committed entity
index only sees published state.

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

The log owner must authenticate blocks. [`Engine::authenticate`](src/control.rs)
checks a block before its replay: the pinned cluster ID, the decision the
block opens with, the leadership epoch, the owner of each key record,
each mint and the seal. `recover_controlled` does this for each block
after the committed head. `verify_next` checks the sequence,
epoch, mutations, stream hashes and state roots without applying a block.
`replay` and `replay_encoded` perform the same checks and materialise the
result without sealing secrets or appending again. Both accept each
control decision with its signatures, derive its effects again and check
each write of the root.
The [format 5 calculation](../../../spec/index.html#state-root-calculation)
incorporates retained versions, next IDs and prune counters. A series
with counters alone still contributes. [Authorisation history](src/authorisation.rs)
advances once for each changed set in each accepted write. Rebuild
it in global write order, including changes in the same block. Reopening
checks the stored partition digests. Log recovery authenticates the
recent suffix, including the seven-day root window, to reconstruct
unexpired request identities missing from the state file. The extra
scan is proportional to recent traffic.

Use fresh development clusters for this revision. Earlier development
checkpoints and signatures can use incompatible encodings even within
the unreleased format number.

## Read state

The [generated views](../../../docs/engineering/encoded-entity-views.md)
read selected fields from an encoded record. `engine.latest_view::<Deployment>(id)`,
`engine.version_view::<Deployment>(id, version)` and
`engine.history_view::<Deployment>(id)` return versions with shared
buffers. Nested records borrow from the root. The corresponding
`latest`, `version` and `history` methods decode owned records.
Each version has write metadata and an optional value. A retained
delete has metadata alone.

`context.view()` resolves lookups against the proposed operation, then
accepted writes in the open block, then committed state. A pinned lookup
selects the exact requested version at each step. `indexes().laws` exposes committed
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
instance sessions, invite requests, account renames and user approval.
Other authored operations are rejected. Remaining specialist operations
and full model validation still need ports. Genesis records a
`RetentionPolicy` with every class set to `Forever`. The engine rejects
finite retention and keeps every version. MatDB compaction is independent of retention.
