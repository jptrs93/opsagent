# OpenDeploy system specification

The `.dm` files use the E2E specification DSL. They describe the intended
system precisely enough for people and AI assistants to design changes
and audit implementations against the same contract. Start at
[model.root](model.root) for namespaces and imports.

Read [Project Ubiquitous Language Definitions](../docs/ubiquitous-language.md)
alongside the declarations. The [architecture](../docs/architecture.md)
locates each contract in the system and the [design principles](../docs/design-principles.md)
explain the choices behind it. See the [documentation map](../docs/README.md)
for implementation guides.

Handwritten implementations are fully supported. Whether E2E will ever
provide partial or full code generation is undecided. Today OpenDeploy
uses some project-specific tools, including [law tables](laws_generate.sh),
[Rust entity records](../rust/crates/datamodel/generate_entities.py), [Rust operation unions and IDs](../rust/crates/datamodel/generate_operations.py)
and the [pages an agent reads](../rust/crates/agent-pages/README.md).

The [Rust implementation map](../docs/architecture.md) links contracts to code.
See [implementation gaps](../docs/future-work/rust-primary-remaining-work.md) for current limits.
[Areas of work](../docs/future-work/areas-of-work.md) records the baseline
for changes deferred to a dedicated sprint. The module
[proposed](proposed/) holds proposals that are not decided. No other module
imports it and no generator reads it.

## Reading choices

In [authz.dm](entities/core/authz.dm), `effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }` selects a payload. The longer `kind` union puts each alternative on its own line. A short enum such as `enum NetworkingMode { Virtual@1 | Host@2 }` selects a case by number.

In [deployment.dm](entities/core/deployment.dm), `env_vars` is a map with a separate `oneof` choice per key. In `type AddressEnv@C8 { … }@5`, `@C8` identifies the declaration in the module and `@5` selects it in this union. In E2E view mode, expanding a reference reveals its declaration tag and body. The alternative tag follows the complete payload.

Use an E2E build with `oneof` and `annotation_keywords` support. Run `e2e fmt --write <path>` to convert older declarations and `e2e check datamodel` to validate the workspace.

## Field partitions

[model.root](model.root) declares `annotation_keywords redact unredact`.
E2E preserves project-defined flags on fields. OpenDeploy gives these
two flags their meaning. At a core or reported entity root every field
starts unredacted. A field marked `[redact]` moves its branch to the
redacted record. Inside that branch `[unredact]` restores a field to
the unredacted record. The nearest annotation wins. For example, see
the container and its resource requests in [Deployment](entities/core/deployment.dm).

The [generator](../rust/crates/datamodel/generate_partitions.py) rejects
conflicting flags, an `unredact` without a redacted ancestor, and splits
within lists, arrays or maps. Both records keep the original field tags
and nesting. When an optional record or union spans both sides they
carry matching presence or variant. [StoredMutationBody](block/block.dm)
specifies the order on disk. In protocol 29, [CoreMutation](wire/core_stream.dm)
leaves tag 2 unused. Readers derive the body commitment from two fields.

| Mutation | `unredacted` (tag 3) | `commitments` (tag 4) |
| --- | --- | --- |
| Unsplit | Complete encoded record | Empty list |
| Split | Encoded unredacted partition, even if empty | SHA-256 of the redacted partition, even if empty, followed by any custody digests in order |
| Delete | Absent | Empty list |

Full and redacted readers derive the same body commitment. The block
encoding and signed digests are unchanged. This partition does not grant
viewer access. Review every new field for disclosure since it inherits
its parent.

The Rust engine works directly on the two fields of a split root, for
example `Deployment.unredacted.dependencies`. Unsplit roots keep their
ordinary encoding. The generated `LogicalDeployment` is a construction and
presentation type. Conversion into the native record splits each branch.
Decoding and conversion back to a logical value reject mismatched option
presence or union variants. A function using only visible data can take
`partitions::unredacted::Deployment` or a narrower type directly.

[Deployment](entities/core/deployment.dm) declares exact pins for secrets,
plain values and assets, plus separate lists for peer addresses and volume
targets. A peer address carries its checked space ID so a worker can still
derive it from a historical configuration. The browser expands the indexes
for editing and rebuilds them in canonical first-use order on submission.
The [validation rules](../rust/crates/datamodel/src/dependencies.rs)
reject unused, duplicate, missing or misordered slots. Moves replace the
reference in place. The hidden environment digest stays unchanged.

From the repository root, regenerate the Rust records and the
[role and field inventory](../docs/future-work/entity-redaction-report.html)
with the same E2E build.

```sh
e2e check datamodel
e2e inspect datamodel | python3 -B rust/crates/datamodel/generate_entities.py
e2e inspect datamodel | python3 -B rust/crates/datamodel/generate_operations.py
e2e inspect datamodel | python3 -B rust/crates/datamodel/generate_redaction_report.py
e2e inspect datamodel | python3 -B rust/crates/agent-pages/generate.py
```

## What must survive

Use the [minimum materialised state test](../docs/ubiquitous-language.md#minimum-materialised-state)
when reviewing a change to storage or recovery. Check the
[required inputs](materialised/min_materialised_state.dm) separately
from the [hash scheme](../docs/engineering/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
and the [MatDB encoding](storage/state_content.dm). A change to
[projection paths](projections/) alone must leave the roots unchanged.

### Retention and pruning

[SystemConfig](entities/core/system_config.dm) records the effective
retention policy in both hosting modes. Age determines eligibility.
Only a [System.Prune block](block/block.dm) removes versions from
minimum materialised state. The leader signs one event per stream with
no entity mutations. Replay applies the [retention rules](materialised/retention.dm)
once across both streams. The block number identifies the prune.
Snapshots and log compaction have independent schedules.

## Control and failover

The [control chain](entities/core/control_record.dm) lives in core. Index
its immutable records by signed sequence. The founding statement hash is
the tenant ID. Each successor binds the previous statement hash, exact
[block reference](block/block.dm), leader, standbys and next policy.
The chain links statements independently of which sufficient set of
signatures accompanies each one.

The previous policy governs each change. Initially one external authority
can manage standbys and promote an existing standby. The model can also
express a weighted worker quorum limited to promotion. Only the preceding
control root can replace the policy. The [failover design](../docs/future-work/primary-replication-and-acceptance-rule.md)
separates these permissions from future election and fencing work.

The current statement selects all primary members. Each hosts the keeper.
The [node](entities/core/node.dm) states workload participation as
`capabilities.containers` alone. A control-only admission creates no custody assignment.
Names and addresses do not identify signers.

Rust reads primary roles from signed control records. Named standbys
receive full history. The [replication notes](../docs/future-work/primary-replication-and-acceptance-rule.md)
distinguish the current mechanism from election and fencing work.

## Sessions and signing authority

[UserSession](entities/reported/user_session.dm) and
[AgentSession](entities/reported/agent_session.dm) record read access in
reported. [InstanceSession](entities/core/instance_session.dm) lives in core.
The primary checks the caller's live session when admitting a session write.

Core records the permanent [UserKey](entities/core/user_key.dm), the
temporary [UserSigningKey](entities/core/user_signing_key.dm) it authorises
and any owner-approved [AgentSigningKey](entities/core/agent_signing_key.dm).
The signing records bind the numeric session IDs. A core verifier can
check the signature, delegation, expiry and revocation without reading
the reported session or its bearer hash.

The [opt-in Rust path](../docs/engineering/signed-core.md) uses a passkey
to authorise a temporary signing key in the browser. Legacy accounts
can still produce unsigned writes that authenticated replay rejects.

For signed links, the issuer pre-signs a [UserInviteKey](entities/core/user_invite_key.dm),
[NodeInviteKey](entities/core/node_invite_key.dm)
or [UserRecoveryKey](entities/core/user_recovery_key.dm) create at copy time.
Registration commits this create independently and returns its assigned ID.
Each redemption names its copy key in the ordinary [proof](wire/authority.dm).

## Secret custody

A stored [secret](entities/core/secret.dm) has one of two seals.
With `PrimarySealed` the primary encrypts a credential directly.
With `CustodialSealed` the writer encrypts the value with a fresh data
key and wraps that key using the [custodial public key](entities/core/custodial_key.dm).
The keeper seals the wrap. A custodian participates at release time.

The cluster selects its custody suite at genesis. [Exchanges](protocols/client/secrets.dm)
carry the public key with the cluster and suite. The record references
the key by ID. The [self-hosted Rust implementation](../rust/crates/custody/README.md)
supports Standard and TDH2a. The primary also holds the initial custodian
material and the keeper key. It can decrypt alone.

## Subscriptions

A client can [follow commit numbers](protocols/client/tunnel.dm) or
[subscribe to scoped state](protocols/client/state.dm). These share one
slot per connection. The latter uses [viewer frames](wire/block_frame.dm).
Reconnecting begins a fresh view. A one-shot snapshot uses no slot.

### Member history

A worker opens [Connect](protocols/cluster/connection.dm) with its durable
history cursors. The primary selects a mode from committed responsibilities
and the worker's request. It returns the mode and published head in
`NodeWelcome`. Redacted, Entities and Full share
`ReplayBatch`. Each batch covers an inclusive range from `first` to
`through`. The only current `BatchFormat` is `Plain`. The selected mode
determines which records the data contains.

Ordinary workers take [a projection snapshot and updates](wire/node_projection.dm)
with signed control evidence. A snapshot includes the chain through its
block. Subsequent deltas include new decisions.

An admitted worker can request Entities by setting `NodeHello.entities`
on the same `Connect` exchange. Standbys always receive Full.
In Entities mode the worker replays a redacted core frame for every
block, including reported-only blocks. At the handoff head it receives
an `EntitySnapshot` of its own Node, applicable NodeProfile and exact
assigned Deployment versions. Each subsequent `EntityUpdate` pairs the
core frame with the versions entering or leaving scope at that block.
The worker applies both parts atomically, even for an empty delta, and
[derives its projection locally](../rust/crates/projection/README.md#local-worker-projection).
The builder checks each supplied version against the body commitment
derived from the corresponding core mutation.
With [authenticated replay](../docs/engineering/signed-core.md) enabled,
the worker also checks supported signatures and visible permissions.
The checks do not establish freshness or cover every input to execution.

By default an assigned remote custodian first catches up on [redacted core](wire/core_stream.dm),
then takes a snapshot at the same block. Live updates carry both views.
The custodian derives its duties from membership, its assignment, the
cluster suite, retained key epochs and live pairs. The projection carries
no desired key list or peer inventory.

When a change requires a different mode, the primary ends the connection.
A returning holder resumes at its durable cursor and catches up before
serving. A projection-only welcome suspends custody service. It provides
no authority to destroy stored keys. Standbys take `Full` and derive
their own views. Full and redacted readers get control records in core.
The target `Rebase` reply carries signed control history when a resume
cursor refers to a superseded branch.

## Custody operations

### Key material reconciliation

Creating a space reserves its first [key epoch](entities/core/custodial_key.dm)
in a primary-authored operation in the same block. Cluster genesis reserves
the system and global epochs. Standard rotation reserves the next epoch.
A pending epoch has an ID and scope. New values wait for establishment.

After publication each assigned custodian initiates
[AcquireCustody](protocols/cluster/connection.dm) for missing material.

- `Mint` admits one holder for a pending epoch. The leader signs an offer
  naming the assignment, pending epoch, active root and recovery key hash.
  The custodian checks these against committed history, persists its material
  and sends `ConfirmMint` with an authored write and a recovery wrap.
  The write creates a [CustodianContribution](entities/core/custodian_contribution.dm)
  containing the signed offer, holder's point, possession proof and wrap hash.
  The leader's next event establishes the key and recovery. Both events
  commit together and have separate author signatures. Standard uses
  the custodian's public key directly. TDH2a adds the leader's point and
  records the first pair. The [redacted history](wire/core_stream.dm)
  exposes the recovery commitments without the encrypted key material.
- `Join` supplies material for an established epoch. Standard transfers the
  private key encrypted for the recipient. TDH2a creates a new pair.
  The primary can use `TransferCustody` to reach an existing remote holder.
- `RetryAfter` tells the custodian when to retry a busy mint or missing
  donor. An interrupted mint leaves the pending epoch available for
  another attempt. An established epoch can never be minted again.

The [Rust mint path](../rust/crates/engine/src/custody.rs) records the
contribution and establishment separately. The common frame exposes
the public proof and hashes of the recovery wraps. The wrapped key
material stays in the redacted partition.

### Primary material reconciliation

Each standby compares its local material with the full log and requests
one missing item at a time through [AcquirePrimaryMaterial](protocols/cluster/primary.dm).
For every retained PrimaryMaster and Keeper version the standby installs
its own [machine slot](entities/core/secret_keyslot.dm). For every live
TDH2a pair it persists a copy of the primary share under the existing pair
ID. Standard has no primary share. Promotion alone creates no key,
recovery record or pair.

The leader coordinates exchanges. Operational shares and private keys travel
over encrypted channels. Each participant stops using and removes retired
material locally as it applies committed changes. A disconnection alone
leaves assignments and pairs intact.

### Key material report

[`NodeReport`](protocols/cluster/writes.dm) carries the node's complete
[`reported.key_material`](entities/core/node.dm) inventory in core. The node
reports when its holdings change and can batch several changes in one write.
The lists identify locally usable material. No key bytes enter the report.

| Field | IDs |
| --- | --- |
| `machine_slots` | Machine slots the node can open for the primary master or keeper key |
| `private_keys` | Standard custodial keys |
| `primary_shares` | Pairs whose primary share the node holds |
| `custodian_shares` | Pairs whose custodian share the node holds |

An absent report makes no claim. A checked, empty inventory claims no
holdings. The node sees its own last report in its exclusive projection.
Redacted core carries a hash in place of the inventory. Client viewers
need `cluster.view` in addition to access to the node.

At any accepted block the primary can derive coverage for each space and
the system scope by comparing requirements with the latest reports. If
live pairs are 626, 627 and 628 and a standby reports primary shares for
626 and 628, only 627 is missing. A stale report can show unexpected
holdings but can never restore a retired pair. Check connectivity
separately and verify the local store before promotion.

### Root recovery

The customer keeps the recovery code offline. [RootKey](entities/core/root_key.dm)
holds the salt, derived public key and an immutable choice of recovery
strategy for both secrets master keys (SMKs), one for the primary and
one for the keeper.

| SMK recovery | Who creates a recovery copy of a new SMK? | Root public key |
| --- | --- | --- |
| Symmetric (initial) | The customer uses a separate root-derived wrapping key for each purpose. | Used for custodial recovery only. HPKE with X25519 is the initial candidate. |
| Asymmetric (future) | Each key holder can wrap to the root public key while the customer is offline. | Used for both kinds of recovery. Requires a post-quantum scheme. ML-KEM-768 is the candidate. |

Each [SecretKeyslot](entities/core/secret_keyslot.dm) holds one copy for
one recipient. Machine slots always use symmetric wrapping under a local
machine key. A single primary starts with four slots.

| Purpose | Machine slot | Recovery slot |
| --- | --- | --- |
| PrimaryMaster | Each primary member | Active root |
| Keeper | Each primary member | Active root |

Changing leaders within the same membership preserves all slots.
Keep every version needed to open retained secrets. A disaster restore
opens the recovery copies on a trusted customer device and provisions fresh
machine slots for the authorized hosts.

Each [CustodialKeyRecovery](entities/core/custodial_key_recovery.dm)
uses the root public key to protect one scope and epoch. Neither strategy
requires the customer online for this step. Standard recovers the private
key. TDH2a recovers one matching pair of shares. Re-establish
service with fresh [operational pairs](entities/core/custodian_pair.dm)
for the current [assignments](entities/core/custody_assignment.dm).
Adding a holder requires no new recovery entry.

[Root rotation](protocols/client/bootstrap.dm) can change the SMK recovery
strategy. Stage new recovery copies for the replacement root, verify
coverage and activate it together with revocation of the previous root.
Secret values, DEKs, machine slots and operational pairs stay unchanged.
Changing the control root requires a separate authorised policy change.
A lost code requires surviving holders for every required key. Revocation
cannot invalidate previously copied recovery material.

The recovery encryption profile and root proof still need review.
Rust uses separate machine and symmetric recovery slots and public-key
epoch recovery copies. The primary still handles the recovery code.
Client-side proof for rotation and staged rotation remain future work.
[Signed secret releases](proposed/secret_release.dm) remain a proposal.

## What to check

- **Types and bytes.** Check field and alternative tags, scalar types,
  presence, canonical encoding, strict decoding and version handling
  against the declaration and the E2E encoding specification. Identical
  field names or matching examples alone cannot establish compatibility.
- **Behaviour.** Trace numbered laws and prose requirements through every
  path that can change the relevant state. Include refusals and check
  which effects become visible together.
- **Communication.** The [protocols](protocols/) describe one invocation
  per graph. Audit the message order, payload types and documented effects
  on both peers. A write carries its operation ID into the event header.
  The [registry](wire/operation_ids.dm) assigns partitions and lists each
  durable system operation, its author and its effects. Rust assigns the
  IDs of private runtime calls.
- **Evidence.** Cite the model version, declaration or law, implementation
  path and tests. Distinguish divergence from an open design question and
  from a requirement that still lacks evidence. The model can describe a
  target that an older API does not yet implement.

## Reviewing protocols

The [client](protocols/client/) and [cluster](protocols/cluster/) files
are the draft external contracts. Files in one module can add operations
to the same protocol. [Common payloads](protocols/common.dm) and the
existing wire and entity types are shared across operations.
The [primary protocol review](../docs/engineering/primary-protocol.md)
describes the runtime boundaries and the lifetime of each exchange.

From the repository root, use a build of E2E with protocol support.

```sh
E2E=../e2edesign/target/debug/e2e
"$E2E" check datamodel
"$E2E" operations datamodel
"$E2E" fmt --check datamodel
```

The external catalog lists the unsigned 32-bit ID, qualified operation name and
source file. Compute the ID as `(partition << 16) | operation_tag`.
All transitions from `start` share one initiator. In later states, the
outgoing transitions can allow either or both peers to send. Check how
each peer handles messages that cross in flight.

Tags inside `messages` are local to one operation. One run of a graph is
an exchange. The runtime correlates its messages and any internal calls
using [transient IDs](../docs/engineering/primary-protocol.md#exchange-and-request-lifetimes)
outside the graph. An external handler can make private calls. It cannot
invoke another external operation as a step.
An event carries the external or system operation ID, including when a
private call completed the work. Timestamps are Unix
milliseconds unless a payload says otherwise. The graph constrains
message order. Each operation specifies its own durable effects. An
interruption can discard the conversation while leaving writes intact.

`e2e laws datamodel` reports law identities and read sets. These commands
check the model. Auditing implementation behaviour still requires evidence
from code and tests. In a sibling checkout of `e2edesign`, consult
`docs/domain_model.md`, `docs/language.md`, `docs/exchanges.md`,
`docs/laws.md` and `docs/encoding.md` for the specification rules.
