# Project Ubiquitous Language Definitions

Use these terms across OpenDeploy, including the [system specification](../datamodel/README.md),
[system design](../user-docs/src/routes/design/introduction/+page.svelte) and [design principles](design-principles.md).
The linked declarations give the exact fields, laws and protocol transitions.
The definitions describe the intended system. Implementation-specific uses
are labelled.

- [Cluster and roles](#cluster-and-roles)
- [Control](#control), including [control entities](#control-entities)
- [Identity and authority](#identity-and-authority)
- [Secret custody](#secret-custody)
- [Entities and state](#entities-and-state), including [entity representations](#entity-representations) and [minimum materialised state](#minimum-materialised-state)
- [Writes and the log](#writes-and-the-log)
- [State commitments and recovery](#state-commitments-and-recovery)
- [Projections and distribution](#projections-and-distribution), including [redacted verification](#redacted-verification)
- [Workloads and reconciliation](#workloads-and-reconciliation)
- [Communication](#communication)
- [Laws](#laws)

## Cluster and roles

| Term | Meaning |
| --- | --- |
| Tenant | An organisation whose cluster is hosted by the managed service. |
| Cluster | The nodes governed by one leader and their shared state recorded in one logical write log. |
| Space | A boundary within a cluster for grouping entities and granting access. One organisation can use different spaces for different environments. |
| Node | A machine identified by its key and represented by a [Node](../datamodel/entities/core/node.dm) record. A worker becomes a member by enrolment. A control-only node becomes one through the control decision that makes its principal the leader or a standby. Enrolment grants no control role and no custody. Losing connectivity leaves membership unchanged. |
| Leader | The role that accepts writes, schedules work, builds and seals blocks, and distributes state. The [leader assignment](#control-entities) names the principal that holds it, and the node bound to that principal performs it. |
| Standby | The role that replicates the full log and retains the control material needed to take over at an exact block. A [standby assignment](#control-entities) names a principal that holds it, and the node bound to that principal performs it. |
| Control material | The guard key versions, the keys of the leader scope and, under TDH2a, the leader share of each live pair. The leader and each standby retain them for continuity across a change of leader. |
| Machine keys | Independent signing, TLS, WireGuard and local storage keys stored in the private file `node.keys`. The root phrase cannot recover them. |
| Worker | A node that reconciles workloads and reports outcomes. The leader or a standby can also be a worker. |
| Verifier | A participant that replays the log and checks that the history conforms to the protocol. |
| Distributor | A principal appointed to verify history and serve trusted worker projections across the cluster. |

## Control

**Control** is what a cluster decides about its own authority: who leads,
who may hold secret material and who may change either. The
[control module](../datamodel/control/) declares its entities and laws.
The [specification](../spec/index.html#control-sequence) gives the rules.

| Term | Meaning |
| --- | --- |
| Control sequence | The decisions of a cluster about its own authority, in order. Core stores it as the versions of the singleton [`ControlWrite`](../datamodel/entities/core/control_write.dm). A reader verifies it without reading any other write. |
| Control decision | One version of `ControlWrite`: its [operation](../datamodel/control/write.dm), the ordered control mutations and the signatures that authorise it. In a leader replacement it also commits to its effects. The proposed and the stored bytes are the same. |
| Control operation | The operation that a decision states as part of its signed changes. Every decision states `Control.EntityWrites` (`0x00050001`), which permits any valid combination of control mutations. The write that stores the decision has [its own operation](../spec/index.html#applying-a-control-write). |
| Founding decision | Version 1 of `ControlWrite`. Its position alone identifies it. It applies to empty state, creates the first control entities and carries no signature. |
| Control state | The live control entities with their versions and the last allocated ID of each type ([`ControlState`](../datamodel/control/state.dm)). Each reader derives it by applying the decisions in order. The log does not store it. |
| Control sequence number | The version of `ControlWrite`, written `control_seq`. The founding decision has 1. Each accepted decision adds one. |
| Control head | The [digest](../spec/index.html#control-digest) of a decision. It commits to the preceding control head, `control_seq`, the changes and the resulting control state. Every signature of a decision covers its control head. |
| Cluster ID | The control head at sequence 1. The nonce of the [cluster identity](#control-entities) makes it unique. It is fixed for the life of the cluster. A verifier that starts at genesis trusts it as its [anchor](../spec/index.html#trust-anchor). |
| Leadership epoch | The version of the leader assignment. A decision opens an epoch exactly when it updates that assignment, which happens only when the leader or the signing key of the leader changes. Each [block](../datamodel/block/block.dm) states its leadership epoch. |
| Promotion | A decision that makes the principal of a standby the leader. The root or a grantee with `Promote` authorises it. It opens the next leadership epoch at an exact block. |
| Leader replacement | A decision that replaces the signing key of the leader's principal and updates the leader assignment. Only the root authorises it. Its signed changes commit to its effects. |
| Control checkpoint | A [later starting point](../spec/index.html#control-checkpoints) for replay of the control sequence ([`ControlCheckpoint`](../datamodel/control/state.dm)). It holds the cluster ID, a `control_seq` with its control head, an accepted block, the control state and the constraints that history places on later decisions. |
| Trust pin | What a participant obtains independently of the history it checks: the cluster ID, or the `control_seq` and digest of a control checkpoint ([`CheckpointPin`](../datamodel/wire/control_sequence.dm)). It is distinct from the pin of an [entity version](#entities-and-state). |
| Effects of a decision | The changes to operational entities that a decision requires, such as updating a shared transport key or reserving the next epoch of a key. The leader derives them and writes them in the same write as the decision. A full verifier derives them again and compares. The [`control_effects` laws](../datamodel/entities/core/control_write.dm) list them. |

### Control entities

The control state holds eleven [entity types](../spec/index.html#control-entities).
A decision names an entity by its type and ID. A singleton has no ID and
exactly one instance from the founding decision on.

| Term | Meaning |
| --- | --- |
| Control principal | A stable identity in control: an ID with a replaceable signing key ([`ControlPrincipal`](../datamodel/control/principal.dm)). Root signing, grants, assignments and entitlements name it by ID, so replacing its key keeps them. An active or draining member node is bound to the principal that has its signing key. Use *principal* only for this identity. |
| Root | The highest authority of a cluster: the principals of the singleton [`RootSigning`](../datamodel/control/policy.dm) acting by its threshold. The root can authorise every decision that the laws allow. A decision that changes root signing also needs the threshold of the incoming signers. The root authorises a few operational writes with a [root write proof](../spec/index.html#root-write-proofs). |
| Root signer | One principal of `RootSigning`. A decision of the root needs signatures of at least the threshold of distinct signers. |
| Phrase | The 24 words that derive one signing key and two recovery keys. The cluster never stores it. A phrase keeps deriving the same keys after a rotation. |
| Root bundle | The [installation file](../datamodel/entities/core/root_bundle.dm) a founder prepares before genesis: the signers, the threshold and the two wrapping recipients, signed by every signer. The founding decision creates the control entities from it. The bundle is no entity and no part of the log. |
| Control grant | The [control permissions](../spec/index.html#delegated-control-permissions) that one principal exercises alone, with one signature (`ControlGrant`). Permissions are not pooled and a grantee cannot delegate. It is distinct from the [grant](#identity-and-authority) of access rules. |
| Control permission | `Promote`, `ManageStandbys`, `ManageDistributors` or `ManageCustodyEntitlements`. |
| Assignment | The appointment of a principal to a role. An assignment gives no control permission and no custody entitlement. Qualify other uses, such as *instance assignment*. |
| Leader assignment | The singleton that names the principal that leads (`LeaderAssignment`). Its version is the leadership epoch. Every version after the first states `resume_from`, the last block of the preceding epoch with its final write and both branch heads. |
| Standby assignment | The appointment of one principal as a standby (`StandbyAssignment`). A standby names it when it requests control material. |
| Distributor assignment | The appointment of one principal as a distributor (`DistributorAssignment`). |
| Custody entitlement | The scopes whose keys a principal may hold, in every retained epoch ([`CustodyEntitlement`](../datamodel/control/policy.dm)). It gives no permission to read a value. Enrolment creates none. No entitlement covers the leader scope. |
| Selector | One element of a custody entitlement. `AllSpaces` covers every space scope, including later ones, and excludes ingress. `ExactScope` covers one space or ingress. |
| Wrapping recipient | A [destination of recovery copies](../spec/index.html#recovery-recipients): an ID with a public wrapping key ([`WrappingRecipient`](../datamodel/control/recovery.dm)). Its version is the version of its key. It has no signing key and no control permission. |
| Recovery policy | The singleton that selects the wrapping recipient for custodial keys and the one for guard keys (`RecoveryPolicy`). A change takes effect with its decision. |
| Verification policy | The singleton that states the write trust and the worker minimum (`VerificationPolicy`). |
| Write trust | The [trust mode](../spec/index.html#trust-modes) of a cluster. `TrustedLeader` relies on the leader for admission and permits history without author proofs. Under `VerifiedWrites` a full verifier checks each required author proof against the preceding state. Both require the authorisation of every control decision. |
| Verification minimum | The lowest level permitted for a worker, `Projection` or `Entities`. Remote workers with custody always verify operational history. |
| Cluster identity | The singleton that holds the founding nonce (`ClusterIdentity`). The nonce is 32 random bytes and never changes. |

## Identity and authority

**Authentication** establishes who is making a request. **Authorisation**
decides whether the author may perform the requested action. The
[authentication guarantees](engineering/auth.md#what-authentication-guarantees-to-the-access-laws)
describe the evidence the leader checks. The [access laws](../datamodel/entities/core/authz.dm)
use the established author and any delegation.

| Term | Meaning |
| --- | --- |
| Identity | A user, node or service account recognised by the cluster. |
| User | An identity representing a person. |
| Agent | Software authorised to act on behalf of a user within the permissions delegated to it. |
| Service account | A [workload identity](../datamodel/entities/core/service_account.dm) owned by one space or by the cluster. A cluster account can receive grants in individual spaces. Each instance that signs writes uses its own session key. |
| Author | Who or what the protocol identifies as responsible for a request or write. An author may be a user, service account, node, the [root](#control-entities), invitation or recovery link. The [write header](../spec/index.html#authors) names the user for an agent write and the service account for a workload write. |
| Signing key | The cryptographic key used to sign on behalf of an author. |
| Authority | The right to perform an action under the protocol's rules. |
| Session | A context for acting as a user or service account. [User and agent read sessions](../datamodel/README.md#sessions-and-signing-authority) live in Reported. An instance session lives in Core and binds a workload instance to a service account. |
| User key | A permanent verification credential belonging to one user. A live key can authorise an additional credential or a temporary signing key. |
| User signing key | A temporary write key authorised by a permanent user key, with an independent lifetime. The bearer resumes the tunnel. The signing key proves authorship. |
| Agent signing key | A key generated by an agent and approved by the owner. Its lifetime is independent of read access. Its authority is limited to the user's delegated permissions. |
| Invitation or recovery key | A `UserInviteKey`, `NodeInviteKey`, `AgentSessionInviteKey` or `UserRecoveryKey` for one link copy. The issuer registers the public key before sharing the URL. The recipient uses the private seed to sign a redemption or agent request. See [signed core replay](engineering/signed-core.md#copies-approval-and-recovery). |
| Access law | A [condition](../spec/index.html#access-laws) the author must satisfy to perform an action. It can require permissions on several entities. |
| Permission | An independent [enum value](../spec/index.html#permissions-and-scope), such as `deployment.view`, whose meaning comes from the access laws that require it. |
| Permission target | The entity or context on which a permission is required, such as a deployment or the space in which it would be created. |
| Rule scope | The [set of targets](../spec/index.html#permissions-and-scope) an access rule covers. |
| Rule | In access control, an allow or deny for permissions within a given scope. |
| Grant | The [rules](../datamodel/entities/core/authz_grant.dm) given to selected users or service accounts, directly or through a template. A [control grant](#control-entities) is a different record. |
| Delegation | An agent exercising a user's permissions through an agent session. The access rules determine which permissions the user may delegate. |

A [connection](../datamodel/protocols/client/tunnel.dm) can remain open
after logout. A session can survive a disconnect.
In [route draining](engineering/route-flips-and-instance-draining.md#terms),
*worker session* refers specifically to a live projection connection.

## Secret custody

| Term | Meaning |
| --- | --- |
| Custodian | A principal that holds a private key or share that helps open a secret, on the node bound to it. Its [custody entitlement](#control-entities) states the scopes it may hold. Permission to request a reveal is separate. A custodian with no node is **planned**. |
| Scope | What a custodial key covers ([`CustodyScopeId`](../datamodel/control/scope.dm)): one space, ingress or the leader scope. The ingress scope holds issued ingress certificates. The leader scope holds every other system secret. The leader and the standbys hold its keys by role. |
| Scope key | The [public encryption key](../datamodel/entities/core/custodial_key.dm) for one scope. A rotation starts a new epoch. Existing values retain their key IDs. |
| Data encryption key (DEK) | A fresh key that encrypts one new secret value. The writer encrypts the DEK under the scope key to produce a [wrap](../datamodel/protocols/client/secrets.dm). |
| Secret guard | The [mechanism](../spec/index.html#secret-guard) that seals the wrapped DEK before storage and opens the outer seal for release. The leader and each standby run it. |
| Guard key | The symmetric key the secret guard uses. It has versions, and a [`GuardKey`](../datamodel/entities/core/guard_key.dm) states a commitment to each. It is distinct from the scope keys needed to recover the DEK. |
| Guard seal | The [encrypted wrap](../spec/index.html#guard-seal), nonce and guard key version stored in `sealed_dek_wrap`. Opening it yields the still-encrypted DEK and its supporting evidence. |
| Pair | Under TDH2a, the two shares that together open values of one key for one holder ([`CustodianPair`](../datamodel/entities/core/custodian_pair.dm)): the custodian share and the leader share. The holder is one custody entitlement, or the leader and the standbys for a key of the leader scope. A pair is never updated. Its two [proofs of possession](../spec/index.html#custodian-pairs) cover the holder and a control head, so an earlier proof cannot serve for a new pair after a decision. |
| Recovery key | The private half of the wrapping key of a [wrapping recipient](#control-entities). Its holder keeps it outside the cluster. |
| Recovery copy | A scope private key, the two shares of a pair or a guard key version, sealed to one version of one wrapping recipient and stored in core ([`CustodialKeyRecovery`](../datamodel/entities/core/custodial_key_recovery.dm), [`GuardKeyRecovery`](../datamodel/entities/core/guard_key_recovery.dm)). Only the holder of that recovery key can open it. |
| Recipient reference | The ID of a wrapping recipient with one of its versions (`WrappingKeyRef`). Each recovery copy names the reference it is sealed to. |
| Key reconciler | The function the leader runs over the control state, the key inventory in core and the holdings that nodes report. It returns the work that is missing and the recovery coverage. The desired holdings are derived at each run and stored nowhere. |
| Rewrap | Sealing a recovery copy of existing material to the current recipient reference. The material keeps its ID and its epoch or version. |
| Assisted recovery | An operator opens a recovery copy with a recovery key outside the cluster, because no holder can supply the material. The result is a copy for the current recipient reference or a transfer to an entitled holder. One root signer authenticates the read of the copies and a transfer. The root authorises the write of a copy. See [assisted recovery](../spec/index.html#assisted-recovery). |

See [secret custody](../user-docs/src/routes/design/values-and-assets/+page.svelte)
for who can read a value in each suite and [recovery copies](../spec/index.html#recovery-copies)
for who seals each copy.

## Entities and state

**Entity** means one independently identified object in the cluster.
Its **identity** is its root type and key within the cluster. A field inside
a deployment belongs to the deployment even when the field has its own type.

A **singleton** is a root type with no key and at most one instance,
such as [SystemConfig](../datamodel/entities/core/system_config.dm).

An **entity version** is the result of one mutation of that entity.
A deletion creates a version with write metadata and no value. A **pin**
refers to a particular version, so later updates leave the reference
unchanged. Changing a deployment's memory limit creates a new deployment
version even when the image tag or source commit stays the same.

| Term | Meaning |
| --- | --- |
| Core state | The state of the [core entities](../datamodel/entities/core/), including configuration, the control sequence, access rules, instance assignments and node facts used in decisions. |
| Reported state | The state of the [reported entities](../datamodel/entities/reported/), including user and agent read sessions, instance status, observations of nodes and chunk records. |
| Retention | The configured minimum ages and protocol rules that determine which versions may be pruned. |
| Retained state | The versions selected by retention together with the independent facts that survive removal of versions. |
| Pruning | A logged System.Prune removes all versions eligible under the [retention rules](../datamodel/materialised/retention.dm) at that block. The lifetime of the log is separate. |

The [Rust retention baseline](future-work/areas-of-work.md#pruning-and-retention)
keeps every version until the retention sprint.

The partition follows the entity type. For example, a node can supply both
a machine fact on [Node](../datamodel/entities/core/node.dm) in core and
a reconciliation outcome in [NodeReportedStatus](../datamodel/entities/reported/node_reported_status.dm).

### Entity representations

The logical and log representations describe the same entity version.
The [field annotations](../datamodel/README.md#field-partitions) generate
the native Rust records and their per-type conversions. A split entity
contains the redacted and unredacted records directly. See the
[entity inventory](future-work/entity-redaction-report.html) for their scope.

| Term | Meaning |
| --- | --- |
| Logical entity type | The domain structure defined in the data model. Designers and developers use it to describe, configure and work with the entity, including through higher-level APIs. |
| Log entity type | The canonical, fully reversible representation of the logical entity for logging, hashing and signing. Each logical field belongs to exactly one of two partitions. |
| Unredacted partition | The branches of the entity that remain visible in its redacted form. |
| Redacted partition | The branches that can be withheld together and replaced by their commitment. This partition can be empty. |
| Deployment dependencies | The authoritative typed lists of versioned input pins, peer addresses and volume targets for one deployment version. Its private environment and mounts refer to these lists by index. |
| Body commitment | The single digest that binds a mutation's complete value or deletion. Full and redacted readers derive the same digest. The block binds the accepted result. The author's signature covers what the author specified. |
| Redacted log entity | For a split entity, `unredacted` carries the unredacted partition. The ordered `commitments` list starts with the digest of the redacted partition and includes any additional custody digests. A holder can check a separately supplied full version against the derived body commitment. |
| Log encoding | The physical representation of a log entity. The current encoding stores the full result. A future delta could encode it relative to a specified version. |

For each entity type and protocol version there is one partitioning.
It assigns whole branches at any depth and preserves their structure.
Splitting a logical value and joining both partitions recovers the exact
original value. Splitting that result reproduces the same partitions.
Reversibility requires the full log entity. A commitment alone cannot
restore redacted fields.

### Minimum materialised state

Minimum materialised state is the information a replica needs at a
block to reproduce retained state and continue applying the protocol
with the same results as replay from genesis. It imposes no particular
storage layout.

After discarding cached digests, indexes and projection paths, a replica
must still be able to rebuild its [commitments](#state-commitments-and-recovery).
It must also agree with a replica built from genesis on the next ID
to allocate, even for an empty type, and which requests to reject as
duplicates. [Recovery checkpoints](../spec/index.html#recovery-checkpoints)
describe this requirement.

The [materialised state contract](../datamodel/materialised/min_materialised_state.dm)
specifies the required information. [Appendix F.9](../spec/index.html#state-root-calculation)
defines the format 5 calculation. [MatDB records](../datamodel/storage/state_content.dm)
give one physical representation.

## Writes and the log

| Term | Meaning |
| --- | --- |
| Mutation | A change to one entity that produces one version. |
| Write | One atomic operation by one author. It can affect either partition or both. Only `System.Prune` has no mutations. |
| Proposed write | The [proposal](../datamodel/protocols/common.dm) the author submits, with its mutations in request order. |
| Proposed mutation | A change as the author specifies it, before the leader assigns IDs or resolves references. |
| Acceptance | The leader admits the write at a particular point in history and resolves its proposed mutations under the operation's rules. |
| Stored mutation | The accepted change, with the final entity ID in its header and, for a non-delete, the same key in its payload. |
| Acceptance metadata | The block sequence number, global write sequence number and leader time recorded in [write metadata](../datamodel/materialised/write_metadata.dm). |
| Write event | The [record](../datamodel/block/block.dm) of an accepted write. It contains the write header, all stored mutations in order and any signature. |
| Entity partition | Each entity type belongs to Core or Reported. A [mixed write](../spec/index.html#core-and-reported-state) changes both at one global position. Both histories include the complete event. |
| Block | The unit of publication in a cluster's log. It carries one ordered list of writes and a seal. |
| Write log | The sequence of [blocks](../datamodel/block/block.dm) for one cluster. |
| Committed state | State through a complete committed block. Pending changes can affect admission of later writes before readers see them. |

With an [ordinary write proof](../spec/index.html#write-proofs), the author signs
the ordered proposal. A create whose ID the leader assigns uses zero.
Only operations that permit references to earlier creates or clones
accept [positional references](../datamodel/protocols/common.dm).
The log commits to the accepted result. A verifier checks the assignments
and reverses the permitted transformations to check the signature.

When the leader writes a consequence, such as incrementing an invite's
use count, it authors an ordinary event of its own. The protocol can
require both events to commit together. Each has its own author and
global position.

Three counters answer different questions. If one write updates two
deployments, each deployment advances its own **version**. The event
occupies one global **write sequence number**. The **block sequence
number** is shared by every event in that block, including reported-only writes.

Two further counters belong to [control](#control). The **control sequence
number** counts accepted control decisions. The **leadership epoch**
advances only with a decision that changes the leader or the leader's
signing key. Neither advances with an ordinary write.

## State commitments and recovery

A **commitment** is a digest against which a holder can check a set of
facts or a history. **Committing a write** means making its changes
durable as part of a block.

| Term | Meaning |
| --- | --- |
| History hash | A commitment to the global positions and complete hashes of all writes affecting one partition through a block. |
| Partition state root | A commitment to the retained state of one partition after a block. Core also commits to the cluster and space authorisation sets. |
| Cluster state root | A digest of the ordered Core and Reported state roots. |
| Authorisation head | One scope's identity, count of effective changes, ordered history hash and current state digest. |
| Authorisation predecessors | The immediately preceding history hashes of exactly the authorisation sets a proposal changes. |
| Signing context | The [signature input](../spec/index.html#signing-context) derived from the required authorisation predecessors and any admission digest. The event stores neither. |
| Branch head | The history hash and state root of a partition at a block (`StreamHead`). |
| Seal | The part of a [block](../datamodel/block/block.dm) that binds the final global write number and both branch heads. |
| Replay | Applying logged writes in order from genesis or a known state to reconstruct state at a later block. |
| Recovery checkpoint | A starting point for replay that identifies a block and provides the information to reconstruct its state and check the roots against a trusted seal. |

Recomputing a root checks the supplied state against a commitment.
Establishing trust in the commitment is a separate
[verification question](future-work/write-log-state-hash-and-protocol-version.md#who-vouches).

## Projections and distribution

A **projection** selects and organises information from committed state
for a particular use. A **projection tree** arranges that information by
path. A **leaf** is the unit replaced at a path. A **forest** is a collection
of those trees.

| Term | Meaning |
| --- | --- |
| View state | The information selected for interactive use, such as current deployments and versions pinned by active instances. |
| Viewer scope | The part a particular viewer may see under the applicable access rules. |
| Viewer projection | The scoped view delivered to a browser or agent. [Viewer frames](../datamodel/wire/block_frame.dm) describe what travels together. |
| Reconciliation state | Information needed to bring machines to their targets. Its membership is independent of what a viewer needs. |
| Node projection | The subset of the [node projection tree](../datamodel/projections/node_projection_tree.dm) selected for one node, including its instance assignments and relevant network information. |
| Snapshot | A complete replacement for a specified scope at a point in time. Qualify the scope, for example *viewer snapshot* or *node snapshot*. |
| Delta | The changes applied to an existing projection to bring it to a later point. Losing access can remove a leaf without deleting the entity. |
| Subscription | An open exchange that delivers subsequent changes. [Client subscriptions](engineering/api.md#subscriptions) follow commits or a scoped view. A member follows the mode assigned by the leader. |
| History cursor | The last block of the cluster durably consumed in one history. A member keeps separate positions for redacted and full history. |
| Handoff | The point where replay reaches the published head and live delivery begins. Core and Full subscribers receive `CaughtUp`. An Entities worker takes a snapshot of its full records there. |
| Descriptor | A summary in place of omitted data, such as a count of versions available through a history request. |

A viewer snapshot can be complete for its scope and still lack the
history required for a recovery checkpoint.

Use *retained state* for those facts and
*projection tree* for distribution paths in shared descriptions.

### Redacted verification

A **redacted verifier** verifies the subset of protocol [laws](#laws)
relevant to its security guarantees. It needs authenticated evidence for
every dependency of those checks, including applicable denials and
revocations. Missing evidence prevents the affected decision.

**Redacted replay** sends [every write affecting Core](../datamodel/wire/core_stream.dm)
with its original position and all mutations, including changes to
Reported entities in mixed writes. Reported-only writes are omitted. Split records follow the [partition rules](#entity-representations).
For unsplit records, `unredacted` carries the complete value. Deletes
omit `unredacted`. Both cases have an empty `commitments` list.
In [Entities mode](../datamodel/protocols/cluster/connection.dm),
a worker also receives a separate, scoped set of complete versions.

Core and Entities subscribers check the transitions they can see. A standalone
custodian uses Core. In Entities mode the
[worker builds its projection](../rust/crates/projection/README.md#local-worker-projection)
and checks both field partitions of each supplied version against core history.

All operational streams use [authenticated replay](engineering/signed-core.md).
Starting from the pinned cluster ID, a subscriber
checks the control sequence, block seals, supported author signatures
and visible permissions. It cannot establish that the history
is current or that the leader emitted every required consequence.
Independent checks on [secret releases](future-work/secret-keys-shares-and-guard.md)
are **planned**.

## Workloads and reconciliation

| Term | Meaning |
| --- | --- |
| Deployment | A [versioned specification](../datamodel/entities/core/deployment.dm) of a workload and how it should run. |
| Ordinal | A logical position within a deployment that survives replacement of the instance serving it. |
| Placement | The choice of a node for a deployment ordinal. |
| Instance | A [scheduler record](../datamodel/entities/core/instance.dm) tying a deployment version and ordinal to a node, with a lifecycle target. An instance can be pending before anything runs. |
| Desired state | What the node core asks the machine reconciler to achieve. |
| Observed state | What a participant has observed, such as the runner status seen by a worker or connectivity seen by the leader. |
| Reconciliation | Repeatedly comparing desired and observed state, acting on the difference and reporting the outcome. |

During a rollover two instances can share an ordinal. The old instance
can still be running while its replacement serves traffic. The
[instance target](../datamodel/entities/core/instance.dm) and the
[reported status](../datamodel/entities/reported/instance_status.dm)
answer different questions.

## Communication

A **protocol** defines operations between peers. An **operation** names
an action. An **exchange** is one invocation of a protocol operation.
A **message** is one step in that exchange. A **connection** carries
exchanges between peers.

The [operation ID](../datamodel/wire/operation_ids.dm) identifies the
action. An exchange ID identifies one invocation on a connection.
A message tag has meaning within that operation. One exchange may make
several private calls, each with its own [request ID](engineering/primary-protocol.md#exchange-and-request-lifetimes).

A write header carries the ID of a client, cluster or system operation.
The ID of a [control operation](#control) appears only inside a control
decision.

## Laws

An **invariant** is a property that must hold in every valid state.
A **law** is a requirement in the specification. Laws can also constrain
a transition or access to an operation. The four state levels identify which values a law
can read. Access laws govern who may act.

| Law | Scope | Example from [Instance](../datamodel/entities/core/instance.dm) |
| --- | --- | --- |
| Value | One value in isolation | A pending instance names the resource it awaits. |
| Instance | One entity before and after a change | The assigned node stays fixed. |
| Entity | Entities of one root type | At most one instance serves a deployment ordinal. |
| Global | Entities across root types | A non-final instance's pinned deployment version stays resolvable. |
| Access | The author, request and relevant state at the decision | Viewing an instance requires permission to view its deployment. |

In *instance law*, the word *instance* applies to any entity type.
