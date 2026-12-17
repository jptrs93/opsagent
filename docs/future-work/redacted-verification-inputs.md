# What a redacted verifier needs

This review compares the pre-partition Rust model on 16 December 2026
with the inputs needed for broader checks. For current disclosures see
the [generated field inventory](entity-redaction-report.html) and the
[core mutation fields](../../datamodel/wire/core_stream.dm). The
[worker implementation](../../rust/crates/projection/README.md#local-worker-projection)
now reconstructs the local projection in Entities mode. Both worker modes
with core history run [state checks](../../rust/crates/engine/README.md#redacted-core-state).
For the implemented subset of authentication and permission checks, see
[signed core replay](../engineering/signed-core.md). The tables below also
include broader proposals.

**Recommendation.** Start with the worker's own projection. Share the
primary's permission checks for every operation the worker relies on.
Verify that a recorded choice belongs to the permitted set.
For example, check the signed placement, node eligibility, deployment
version and instance transition. There is no need to choose a node again
or reproduce the scheduler's queue order. Today placement names
[one immutable node](../../datamodel/entities/core/deployment.dm).

| Question | Evidence | Example of a limit |
| --- | --- | --- |
| Did a recognised principal request this exact change? | Independent enrolment, signed delegation, signed operation and protected history | A legitimate user might lack permission to use a host mount. |
| Could that principal make this change? | The above plus all effective permission rules, ownership, scopes and permission-sensitive fields before and after | A permitted operator can still submit malformed private configuration. |
| Was this particular system action permitted? | Typed operation, authorised causes, applicable state transitions and any required external observations | A leader's assertion that a runner stopped is insufficient if the protocol requires the runner's report. |
| Was every byte and protocol invariant valid? | Complete inputs for each law or independently verifiable evidence for hidden predicates | A commitment alone cannot establish path safety, ciphertext correctness or physical storage of an upload. |

Apply the second and third checks to the dependencies of the projection.
A worker must also check the full bodies and artifacts it will actually
apply. The last row is a stronger cluster-wide claim. No field list alone
delivers it.

The tables inventory inputs for a range of checks. The columns labelled
common or public describe what a verifier checking every such operation
from redacted history alone would need. For [redacted verification](../ubiquitous-language.md#redacted-verification)
of a narrower scope, first identify the decisions, then determine which
facts come from full versions the subscriber already receives. Prefer
keeping a branch redactable when the only consumers that need it are
entitled to the full version. Consider all intended subscribers when
choosing the single partition for each type.

## What changes if we add permission checks?

Assume the worker already authenticates signing identities and has the
inputs needed to build its own view. The incremental cost depends on
which operation it is checking.

| Check | Extra disclosure for permission checks alone |
| --- | --- |
| Can this user create in space S? | None after authentication. The proposed space, all grants, templates and user status already travel. Check deployment.write in S without a deployment ID. |
| Can this agent edit D? | No extra grant data. Resolve its owner, approval and expiry, apply delegation flags on both allows and denies, then check view and write using the stored space and D. A service account instead uses its own grants. |
| Can this worker run D? | None. Node status, worker role, D's placement and node policies already travel. The recorded instance determines which eligible node actually hosts it. |
| Can space S publish H? | Include every hostname on every version in use. The full domain selectors and deny rules already travel. |
| Can this edit enable a privileged feature or use a file? | Expose the exact privilege-bearing structure, account and file pins, including old features and old account. Supply the owning spaces of the referenced files. |
| Can this user change a policy, profile or system setting? | Ordinary manage and configure checks need the operation, target and grants. Extra fields govern permitted transitions, such as managed retention, and how the resulting policy is applied. |
| Can this principal change another principal's authority? | Verify the precise delegation, credential changes and permitted side effects. Authority creation and replacement already need independent protection even under the softer claim. |

The [Rust permission checks](../../rust/crates/engine/src/permissions/writes.rs)
and [node and domain decisions](../../rust/crates/engine/src/policies.rs)
are the sources for these examples. These are logical dependencies.
No throughput or disclosure-size estimate is implied.

## Inventory of all 42 roots

These tables record the earlier baseline before protocol 27. Public means visible
to every entitled verifier. It does not imply visibility to ordinary UI users.
At that point every core mutation carried type, ID, version, mutation
kind, clone source and a body commitment. Keep their operation, author, session, ordering,
acceptance time and signature evidence. Use the previous body for deletes.

Of 36 core roots, 14 were sent whole, nine had a split representation
(including conditional splitting of Node), and 13 had only a body commitment.
The tables distinguish permission inputs from extra inputs needed to
check consequences or reproduce the local projection. A full row can still
need a new signature or an operation rule.

### Already sent whole

| Root | Keep in common history | Remaining check or gap |
| --- | --- | --- |
| [Space](../../datamodel/entities/core/space.dm) | Identity, name, default space and lifecycle. | Resolve ownership, visibility and references before deleting a space. |
| [AuthzGrantTemplate](../../datamodel/entities/core/authz_grant_template.dm) | Built-in flag, declared arguments, scopes, effects, permissions and delegation rules. | Re-expand affected bindings when a template changes. |
| [AuthzGrant](../../datamodel/entities/core/authz_grant.dm) | Disabled and built-in flags, exact subjects, all-users exclusions, service accounts, rules and template arguments. | Include every applicable deny. Check grant management and preservation of an approved administrator. Suggested grants on invites confer nothing. |
| [ServiceAccount](../../datamodel/entities/core/service_account.dm) | Account identity and lifecycle. | Evaluate exact account grants independently of all-user grants. Verify the right to run as the account. |
| [SpaceDomainPolicy](../../datamodel/entities/core/space_domain_policy.dm) | Enabled state, space selectors, domain patterns, exclusions and effects. | Policy inputs are complete. The deployment side lacks some hostnames. |
| [NodeAccessPolicy](../../datamodel/entities/core/node_access_policy.dm) | Enabled state, node and space selectors, exclusions, permissions and effects. | Require an eligible worker, an applicable allow and no matching deny. This determines eligibility. Instances identify actual hosts. |
| [Instance](../../datamodel/entities/core/instance.dm) | Node, ordinal, deployment ID and version, target, pending resource and ending. | Check the legal transition and permitted rollout, including historical pins. Some transitions require reported evidence described below. |
| [AcmeIssuanceAttempt](../../datamodel/entities/core/acme_issuance_attempt.dm) | Hostname, method, attempt, initiator, answerers, state, challenges, readiness, failure and issued certificate pin. | Verify who may change each field, route claims, current publishers and the matching secret write. Connection evidence is separate. |
| [RootKey](../../datamodel/entities/core/root_key.dm) | Active and revoked roots, public recovery material and recovery strategy. | Bind public authority for root operations independently. An encryption key alone establishes no signature authority. Check the human-admin rotation and replacement inventory. |
| [CustodialKey](../../datamodel/entities/core/custodial_key.dm) | Scope, epoch, state and public key. | Check reserve, establish and rotate authority. A pending highest epoch blocks new values. |
| [CustodyAssignment](../../datamodel/entities/core/custody_assignment.dm) | Holder, scope selection and system flag. | Specify designation authority and removal consequences. The current self-hosted admission default is a policy choice. Verify explicit customer authorisation for independent custody. |
| [CustodianPair](../../datamodel/entities/core/custodian_pair.dm) | Key and assignment IDs, both points and proofs. | Check holder eligibility, epoch, point bindings, join authorisation and retirement. Retain authenticated join evidence if the exchange is otherwise transient. |
| [CustodianContribution](../../datamodel/entities/core/custodian_contribution.dm) | Signed offer, terms, contribution, proof and recovery hash. | Verify the holder signature, leader, reservation, root and adjacent establishment at mint time. |
| [ControlRecord](../../datamodel/entities/core/control_record.dm) | Complete signed statement and signatures. | Pin genesis independently. Verify successors against the preceding policy and exact parent. Control membership conveys no tenant administration rights. |

### Split bodies

| Root | What Rust discloses | Changes and evidence required |
| --- | --- | --- |
| [Deployment](../../datamodel/entities/core/deployment.dm) | Space, name, service account, scheduling, network, resource requests, volume availability, host mount presence and typed dependencies. | Supply the full pinned versions to their executing worker. Check authority for declared inputs before relying on a pin. |
| [Node](../../datamodel/entities/core/node.dm) | Whole node except any reported key inventory, whose hash is included. | No wholesale addition. Preserve status, worker flag, identity, invite, enrolment, signing and WireGuard keys, endpoints, addresses, capacity, profile ID and both software digests. Check node-owned versus operator-owned edits, upgrade permission and profile assignment. Preserve inventory presence and commitment. Disclose the inventory only to parties checking actual holdings. |
| [Secret](../../datamodel/entities/core/secret.dm) | ID, key name, scope and directory. Seal parts are committed separately. | Keep the internal system-secret distinction. Add visible seal kind, custodial key ID or master version, and keeper version where applicable. Keep value, ciphertext and wraps private. Check new writes against the current established epoch and metadata-only edits against the old seal. |
| [User](../../datamodel/entities/core/user.dm) | Status, identity by ID and invite. Credentials, WebAuthn handle, password hash, name and email are removed. | Add approved credential identifiers or stable bindings, public keys, algorithms, status and credential-change evidence. Bind unchanged private fields separately so approval cannot replace credentials. Keep passwords, hashes and private profile data out. |
| [SystemConfig](../../datamodel/entities/core/system_config.dm) | Custody suite and retention. | Add host kind, authentication policy including referenced values, trusted WebAuthn context, ULA prefix, listener reservations, typed settings pins, repository token reference and storage modes. Bind provider-controlled fields separately. Keep bucket credentials and unrelated settings private. |
| [UserKey](../../datamodel/entities/core/user_key.dm) | Owner, public credential, revocation. | Verify admission or endorsement by a live permanent credential. Check recovery and approval against the exact key set. |
| [UserInviteKey](../../datamodel/entities/core/user_invite_key.dm) | Entire record. The private seed stays in the link fragment. | Check issuer, parent and public key at registration, then authenticate each acceptance by ID. |
| [UserRecoveryKey](../../datamodel/entities/core/user_recovery_key.dm) | Entire record, including target account. | Verify the issuer, parent and account before accepting replacement and revocation. Reported session termination requires a separate reader. |
| [UserSigningKey](../../datamodel/entities/core/user_signing_key.dm) | Owner, permanent parent, session ID, key, expiry and revocation. | Check delegation and the parent on use. The [reported session](../../datamodel/entities/reported/user_session.dm) holds read credentials. |
| [AgentSigningKey](../../datamodel/entities/core/agent_signing_key.dm) | Owner, parent, session ID, key, activation and validity. | Check owner approval, proof of possession and expiry. The [reported request](../../datamodel/entities/reported/agent_session.dm) and pickup secret stay outside core. |
| [InstanceSession](../../datamodel/entities/core/instance_session.dm) | Session, node, instance and service account. Secret hash is cleared. | For signed writes require the optional workload public key and node signature. Verify the exact pinned deployment and account, node, target and 12-hour lifetime from acceptance. Creation requires a running target. Existing sessions can survive Terminate under the current rules. |
| [CustodialKeyRecovery](../../datamodel/entities/core/custodial_key_recovery.dm) | Key, root, suite variant, threshold points where applicable, wrap commitments. | Enough for recipient and coverage checks with the related records. Verify mint binding and rotation separately. Correct recovery of the same private material needs recipient checks or additional proof. |

### Currently only a commitment

| Root | Add to common verification data | What may stay selective |
| --- | --- | --- |
| [PlainValue](../../datamodel/entities/core/plain_value.dm) | Space, directory, name or comparable namespace key and separate value commitment. Expose the actual typed boolean when used by an authentication rule. | Other values. A consumer checks a disclosed value against its exact pin. |
| [Asset](../../datamodel/entities/core/asset.dm) | Space, directory, namespace key and content ID. | Asset bytes. Check the link to the immutable content digest. |
| [NetworkPolicy](../../datamodel/entities/core/network_policy.dm) | Send the whole small record. Include action, typed source and destination selectors, protocols and ranges. | The manage permission is global. The body is needed for legality, moves and deriving network rules. |
| [VaultDirectory](../../datamodel/entities/core/vault_directory.dm) | Space, parent and namespace key. | Labels can be private if equality and reference checks remain possible. Apply the secret or plain-value permission family consistently. |
| [AssetDirectory](../../datamodel/entities/core/asset_directory.dm) | Space, parent and namespace key. | Same namespace caveat. Apply asset permissions. |
| [NixStoreGeneration](../../datamodel/entities/core/nix_store_generation.dm) | Stable repository identity and generation from entity version. | A commitment can identify the repository if workers can match it. Check cluster.configure and tie reset delivery to the committed generation. |
| [SecretKeyslot](../../datamodel/entities/core/secret_keyslot.dm) | Purpose, key version, recipient kind and ID, wrapping scheme and wrap commitment. | Never broadcast the wrapped key. Check eligible replicas, active roots, role changes and complete coverage. |
| [UserInvite](../../datamodel/entities/core/user_invite.dm) | Use count, limit, expiry, revocation and suggested grants. | Legacy link key and label. Verify approval and grants separately. |
| [UserRecovery](../../datamodel/entities/core/user_recovery.dm) | Target user, expiry, revocation and redemption. | Legacy recovery link key. Enforce one use, lock and reapproval. |
| [NodeInvite](../../datamodel/entities/core/node_invite.dm) | Use count, limit, expiry and revocation. | Legacy link key and label. Verify signed admission separately. |
| [NodeInviteKey](../../datamodel/entities/core/node_invite_key.dm) | Entire copy record including issuer, parent, public key and CA fingerprint. | Verify the issuer and enrolment signatures. Only the primary checks the worker possession proofs. |
| [NodeProfile](../../datamodel/entities/core/node_profile.dm) | Profile ID and commitment to machine configuration. | Supply the complete assigned profile to its node so it can verify the exact SSH and sudo settings before applying them. |
| [AgentSessionInvite](../../datamodel/entities/core/agent_session_invite.dm) | Owner, use count, limit, expiry, revocation and public redemption evidence bound to the requested agent key. | Link key and label. A request can only create a pending session. |
| [AssetContent](../../datamodel/entities/core/asset_content.dm) | Content digest, size, lifecycle, uploading session kind and ID, expiry and archive settings version. Bind uploader intent to the digest. | Storage key and bytes. Retain a uniqueness commitment if needed. Check upload eligibility, single claim by the same session, destination permission and atomic attachment. |

Namespace equality is needed for full uniqueness checks, not for ordinary
space permissions. For low-entropy names and values, publishing an equality
hash can reveal guesses. Prefer explicit scoped disclosure when that matters.

### Reported roots and observations

Redacted replay [includes reported-only blocks](../../rust/crates/datamodel/src/replay.rs) with no core events.
A reported head digest commits to history but supplies none of the facts
below. Ordinary permission checks need no complete reported stream.

| Root | Needed for core verification | If verifying the reported writes themselves |
| --- | --- | --- |
| [InstanceStatus](../../datamodel/entities/reported/instance_status.dm) | A signed runner outcome tied to instance, node, version and observation point where a move, promotion or finalisation depends on it. | Check assigned reporting node, permitted target, order and versions. Keep process diagnostics private. |
| [NodeObservedStatus](../../datamodel/entities/reported/node_observed_status.dm) | The ACME manager uses live connection state. A leader-authored observation can record that claim but cannot independently establish reachability. | Check permitted observer, node, connection transition and time. No remote address needed for authority. |
| [NodeReportedStatus](../../datamodel/entities/reported/node_reported_status.dm) | No routine core permission input. | Check reporting node, node and profile versions and reported outcome. Account details are selective. |
| [LogChunk](../../datamodel/entities/reported/log_chunk.dm) | None for launch. After pruning, retained archive references may hold an old settings version. | Authenticate producing node, deployment, day, sequence, level, time range, size, count, digest and location changes. Keep log rows private. |
| [DeploymentMetricsChunk](../../datamodel/entities/reported/deployment_metrics_chunk.dm) | Same future archive dependency. | Check node, deployment, day, sequence, time range, size, count, digest and location changes. Keep metric samples private. |
| [NodeMetricsChunk](../../datamodel/entities/reported/node_metrics_chunk.dm) | Same future archive dependency. | As for deployment metrics without the deployment ID. |

Two options are to move the small required observations into signed core
events or attach verifiable evidence to the dependent action. If a rule
requires the **latest** observation or **all** acknowledgements, one older
signed report is insufficient. Define the eligible reporters and exact
history boundary. The [block model](../../datamodel/block/block.dm) has no
ordering between streams in a block. A reference to a preceding committed
head or an explicit same-block dependency must remove that ambiguity.
A worker verifying every block seal also needs a signed boundary for gaps.

## Deployment fields by decision

### Who needs the environment?

| Consumer and decision | Required evidence |
| --- | --- |
| Worker executing A | Check the exact signed version and its assignment. Check the author's permissions for the declared dependencies, then validate the private indexes against those lists. |
| Worker resolving B's address in A | Check the declared deployment and space, reachability and virtual network mode at admission. The space ID also supports historical replay when B has left the current view. |
| Worker checking a volume mount | Check the declared target, its space, placement and volume availability. Only A's full payload exposes the mount path. |
| Custodian releasing a runtime input | Bind the recipient and current assignment to the exact deployment version and its declared secret ID and version. This check requires no disclosure of the environment. |
| Verifier checking a move or delete | Traverse the visible declarations and ingress pins for reverse references. Check the operation against the pre-write state and the full proposed result. |

A deployment's signed declaration is authoritative for its inputs.
[Local validation](../../rust/crates/datamodel/src/dependencies.rs) requires
a one-to-one correspondence between distinct targets and slots. Several
private uses may share a slot. A redacted reader cannot prove that every
slot has a use. Even a full reader cannot establish runtime consumption.

The [signing code](../../rust/crates/datamodel/src/signing.rs) restores
assigned IDs in visible deployment dependencies and certificate pins
without rewriting private indexes. The [acceptance checks](signed-writes-and-verification.md#acceptance)
still require authenticated authors, fresh history and valid permissions.

### Inputs for the broader checks

The [current split](entity-redaction-report.html#Deployment) exposes the
dependency graph to every redacted consumer. Source, commands, environment
names, literal values and mount paths remain private. The separate
[Ingress](entity-redaction-report.html#Ingress) is entirely visible.
Only its latest live version contributes to the projection and certificate
entitlement.

| Decision | Inputs for the broader check |
| --- | --- |
| Create, edit, delete | The existing space and mutation ID suffice for the basic permission. Check the saved owner before updates and deletes. A create needs a rule covering the space. A grant for a named deployment is insufficient. |
| Host privileges | Host mount presence, network mode, forwarded host ports and TLS passthrough host ports including defaults. Check old and new definitions for an edit. Include the special 443 rule. Validate actual mount paths and IP filters before use. |
| Run as a service account | Already visible. Check run-as on both old and new accounts, when present. |
| Read pinned resources | Every typed ID and version from secret, plain value and asset environment references, asset mounts and certificate sources. Preserve role and mapping to the signed body. Check view permission on proposed pins, existence, scope and reachability. Secret view and reveal are separate. |
| Node inputs | The exact pinned version for each running target. Bind whether the source is Nix or a GHCR image for the current GitHub credential rule. A non-eligible source must never gain that capability through an unchecked summary. |
| Placement and rollout | Restart generation, upgrade strategy, resource requests by type and count, reservation-relevant volume facts and source version presence. Check worker status, draining restrictions, active policies, current versus pinned version, slot uniqueness and allowed predecessors. |
| References and moves | Name or DNS label as needed, effective volume identity, default-volume presence, cross-deployment mount targets, peer address references with spaces and IDs, and where each movable reference occurs. Commit separately to fields that must remain unchanged through a clone. |
| Listeners and ingress | Every hostname, route kind, node/address selectors, host port and protocol, HTTPS path conflict key, certificate source and exact pin or ACME method. Check one current owner per hostname, matching selectors on shared ports, port forwards and the cluster’s reserved listeners. Check both targets on a retarget. |
| Local projection | For DNS and peers include names, network mode, ordinals, placement and serving membership. Send full authorised route details to publishers, including backend port, protocol, path rewriting and limits. An ingress publisher need not see an unrelated workload's command or environment. |
| Execution | The executor needs the exact signed source and artifact identity, build inputs, command, arguments, environment, mounts, network configuration, permissions, resource limits and runtime pins. These can remain selective. Require verified immutable content for executable inputs. |

Relevant Rust paths are [permission selection](../../rust/crates/engine/src/permissions/writes.rs),
[pin enumeration](../../rust/crates/engine/src/deployments.rs), [deployment checks](../../rust/crates/engine/src/validation/deployment.rs),
[resource delivery](../../rust/crates/engine/src/resources.rs), [topology](../../rust/crates/projection/src/node/topology.rs)
and [publisher selection](../../rust/crates/engine/src/operators/certificates/routes.rs).
The certificate manager computes one publishing flag for a deployment
version. A pinned instance or one matching listener can set it for every
ACME hostname in that version. The projection filters listeners route by
route. If only route A matches a node, the manager can still count it as
a publisher for route B. Agree on a per-hostname rule before using that
result to release a certificate.

## Where adding fields is insufficient

### Who established authority?

- The [founding control statement](../../rust/crates/primary/src/genesis.rs)
  establishes who controls leadership. Independently anchor the customer
  authority for [administrator creation and recovery](../../rust/crates/engine/src/permissions/root.rs),
  including initial grants and credential enrolment. The root author field
  and a leader seal alone do not prove customer consent.
- [Account operations](../../rust/crates/engine/src/permissions/account.rs)
  currently issue bearer sessions. For signing sessions verify a fresh,
  one-use delegation binding cluster, account, session key, scope and expiry.
  A verifier needs the public credential and assertion evidence including
  original client data, authenticator data, signature and trusted origin,
  RP ID and user-verification policy. See [WebAuthn assertion verification](https://www.w3.org/TR/webauthn-3/#sctn-verifying-assertion).
  A password checked solely by the primary cannot supply that independent evidence.
- [Invites](../../rust/crates/engine/src/submission/invites.rs) and
  [recovery](../../rust/crates/engine/src/operators/users.rs) currently
  rely on private link material. Choose publicly verifiable redemption
  or an independent approval explicitly signing the key and original
  request. The latter leaves possession of the old link unverified.
  Verify counters, expiries, rejections and revocations. For agents include
  both direct creation and approval of a pending key. For instance sessions
  require the authorised node to bind the workload key to the exact assignment.
- Keep all signing authority and its termination in core even if read
  sessions later move to audit. Check the complete [session termination](../../rust/crates/engine/src/operators/sessions.rs)
  consequences of recovery. Reject an authority change that could create
  or replace a key via a less protected path.

### Can the redacted partition contradict the unredacted fields?

A signed summary and a digest of a private body can commit to two
inconsistent statements. A writer lacking host-mount permission might
sign a summary claiming no mounts alongside bytes that request one.
The [reversible partition](../ubiquitous-language.md#entity-representations)
gives each field one authoritative representation. The executor checks
the actual mounts in the full version. A verifier that must check mount
permission from the redacted version needs the relevant structure in
the unredacted partition.

Field ownership matters even on updates with the same permission.
[User approval](../../rust/crates/engine/src/submission/users.rs) may
change status and grant access without changing an unseen credential.
[Moves](../../rust/crates/engine/src/submission/moves.rs) must preserve
private content while changing IDs and rewriting references. A hash of
the entire old body cannot be compared with a hash of the entire new
body to prove either restriction. If the whole redacted partition
must remain unchanged, compare the `commitments` lists. If a required check
distinguishes changes within it, supply the necessary versions or
reconsider which branches are visible. A re-encrypted secret needs
separate evidence if equality of plaintext is part of the claim.
A matching key ID proves no such equality.

### Which primary decisions need further evidence?

| Operation | Check locally | Further evidence or decision |
| --- | --- | --- |
| [Schedule and promote](../../rust/crates/engine/src/operators/scheduler.rs) | Eligible node, valid deployment version, running intent, valid transition and resource limits. Permit a previous instance to finish its rollout. Reject a fresh start of an obsolete version. | Current promotion checks a running standby or stopped predecessor. Confirmed finalisation and a deployment move consult runner status. Early drains use acknowledgements or restart state. Specify evidence for these conditions or make those timings explicitly discretionary. |
| [Issue a certificate](../../rust/crates/engine/src/operators/certificates.rs) | Eligible hostname and matching method, publisher, initiator, ready reporters and paired certificate secret. | Connected answerers, disconnects and timeout decisions require a specified observation and time model. A valid publisher choice need not be the first candidate. |
| [Claim an upload](../../rust/crates/engine/src/assets.rs) | Active uploader with asset write in a live space, same claiming session, unexpired upload, destination access and matching content ID. | Have the client authorise the digest and size as well as the attachment. The primary registers content today. Workers must check the delivered bytes. |
| [Custody and recovery](../../rust/crates/engine/src/custody.rs) | Membership, assignment, key epoch, recipient, proof and atomic changes to coverage. | Check authenticated handovers and scope changes. Verification of recipient entitlement does not prove remote erasure, possession or plaintext equivalence. |
| [Reads](../../rust/crates/engine/src/query.rs) and [release](../../datamodel/proposed/secret_release.dm) | Evaluate permissions for an exact request at a verified head. For release bind recipient key, version, purpose, requester, expiry and request ID. | Core replay cannot reveal an unlogged read. Enforce before delivery at the custodian or other independent serving point. Auditing every read requires additional records. |

### Can the worker trust the history it sees?

Authenticate stream continuity, leader changes, epochs, operation IDs,
canonical author signatures and the exact versions accepted. Define
one-use protection for creates and delegations, including failover.
A session's later revocation leaves earlier valid writes intact.
A leader controls block time. Specify clock bounds, independent freshness
evidence and a maximum acceptable age for sensitive actions. Persist the
verified head across restarts and prevent a primary from downgrading a
verifying worker to a trusted projection. Comparing signed heads is a
way to detect inconsistent histories, as discussed in [RFC 9162 §11.3](https://www.rfc-editor.org/rfc/rfc9162.html#section-11.3).
A single valid prefix cannot establish that no newer revocation exists.

## Reusing the engine

1. Extract a shared read interface over versioned authority facts.
   [Permission loading](../../rust/crates/engine/src/permissions/rules.rs)
   currently reads engine indexes and full records. Share grant expansion,
   deny precedence, agent delegation, ownership, policy selectors and
   permission selection across full and redacted implementations.
2. Share a validator for the permitted effects of each operation, including
   [special submissions](../../rust/crates/engine/src/submission.rs).
   Resolve rights immediately before the event, including earlier events
   in the block. Check acceptance of each authored mutation and validate
   [primary-authored events](signed-writes-and-verification.md#primary-authored-events)
   under their own rules. Check required companion events and reverse
   references across the staged result. Reject unknown
   operations, missing required fields and unexplained system writes.
3. Keep the scheduler as a producer of proposals. Verify the legal transition
   independently. [Replaying a block](../../rust/crates/engine/src/replay.rs)
   currently applies recorded deltas. It does not call the complete live
   authorisation path. Neither ordinary replay nor a signed seal is a
   substitute for this validator.
4. Build the local view from the verified facts and required disclosures.
   Validate local payloads before handing them to the reconciler, including
   [release updates](../../rust/crates/worker/src/release.rs), profiles,
   inputs and reset commands. Missing data must prevent the affected action.
   Preserve an explicit distinction between trusted and verifying workers.

Test both implementations against the same accepted and rejected operations.
Include a grant followed by use in one block, a hidden deny, a stale session,
a forged credential replacement, a missing inventory commitment, a changed
mount on an edit, an omitted TLS hostname, a mismatched asset digest, a
forged system consequence, an illegal historical restart and a valid
alternative scheduling choice. Measure bytes and memory separately for
common facts and private bodies before adding per-worker filtering.
