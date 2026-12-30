# Primary replication and failover

The [control state](../../datamodel/control/policy.dm) names one leader
and a set of standbys per tenant.

## Rust implementation

The [engine](../../rust/crates/engine/src/control.rs) checks the control
sequence and the exact handover boundary. The
[standby](../../rust/crates/engine/src/replica.rs) authenticates each
block and writes its own log before applying the block to MatDB.
The [runtime](../../rust/crates/runtime/src/replication.rs) consumes Full
over the member tunnel and provisions the standby. The
[handover tests](../../rust/crates/runtime/tests/runtime/handover.rs)
exercise an external approver, restart, both custody suites and a live
HTTP/2 handover.

The [self-hosted supervisor](../../rust/crates/node/README.md#planned-handover)
runs the agent on every node. A standby follows the full log on its
member connection. A planned move uses an offline signed decision and
machine receipts for readiness and retirement. The operator arranges
the signing, downtime and routing.
A [worker](../../rust/crates/worker/README.md#superseded-history) can
rebuild a superseded projection. A divergent durable standby log still
requires an explicit verified rebuild. Election and resolution of
competing control histories remain outside automatic recovery.
An on-disk retirement marker stops that local writer from restarting in
the old epoch. It cannot fence another copy of the log.

Local durability is the default. A host can require a signed receipt from
one caught-up peer before publication. The host must supply that route
separately. The regular Full stream delivers already published blocks and
cannot provide a pre-publication acknowledgement. Connecting the receipt
path across machines and reconciling outstanding acknowledgements after
a restart remain host work. The rest of this document describes the target
including failure cases still to implement.

## Assumptions

The crash model assumes an honest leader that can fail or lose connectivity.
A signed block can belong to a discarded tail. A verifier also needs
[freshness evidence](signed-writes-and-verification.md#freshness) before
relying on an apparently current history for a sensitive decision.

## Control

The [control sequence](../../spec/index.html#control-sequence) records
the leader, the standbys and who may change them. A promotion is a
control decision that exchanges the leader with a standby. The root
authorises it, or one principal whose
[control grant](../../spec/index.html#delegated-control-permissions) has
`Promote`. `ManageStandbys` covers the appointment and removal of a
standby. See [leadership and handover](../../spec/index.html#leadership-and-handover)
for the rule and [control, authority and key custody](control-and-custody.md#identity-roles-and-permissions)
for the reasoning.

A consumer with a trust pin verifies every control decision from the
sequence alone. It still needs a trusted way to learn about newer
decisions. A valid sequence alone cannot establish freshness, absence of
a rival successor, or possession of the log.

Appointing a standby chooses a machine that receives the log and the
control material. Treat `ManageStandbys` as sensitive.

## Acceptance rule

The prospective leader chooses its latest durable, verified prefix and
supplies a [proposal](../../datamodel/protocols/cluster/primary.dm) with
the previous leader's seal signature in VerifiedWrites. Approvers can
verify this evidence without keeping the tenant log. In TrustedLeader
they must independently accept the proposed prefix. The exact parent
remains mandatory. Only the root can change [write trust](../engineering/signed-core.md#trust-modes). A signed head proves what the previous
leader signed. It cannot prove that a later block does not exist.

Suppose A stops after block 1005. Standby B has 1004, the holder of
`Promote` has last observed 998 and two signers of the root have seen
1001 and 1003.

1. B proposes an update of `LeaderAssignment` whose `resume_from` names
   1004, its final write and the hashes of both complete stream heads.
   The signers can check A's seal for 1004.
2. A signer that saw 1005 can present its signed reference. If B recovers
   that block and changes the proposed boundary, it needs new signatures.
   A minimum acceptable block is an approval condition local to a signer.
3. If 1004 is authorised, B starts the new leadership epoch at exactly
   1005. The control decision is the only write of that block. A's block 1005
   belongs to the discarded tail. B cannot append a late block from A to
   this epoch.
4. A verifier checks the control signatures before authenticating B's
   block. A full replica checks the exact parent against its durable data.
   The former leader need never approve its replacement.

The parent must include the preceding control decision. A worker can be
behind without holding up promotion. A worker that has applied a discarded
tail [rebuilds its view](../../spec/index.html#superseded-history) from
accepted history or a fresh projection as its role requires. It reconciles
current assignments and reports fresh observations from the new leader's
status versions. No corrective event is required. A later projection
cannot undo an external action or retract a secret already delivered.

When the leader stays in place, a decision binds the preceding control
head and no block. Blocks that commit before it leave its signatures
valid. Another control decision accepted first requires fresh signatures.

[Sparse stream heads](event-log-storage.md#sparse-stream-heads) leave the
choice of parent unchanged. Preserve both leaders' boundary seals even
when the handover falls between regular intervals.

## Replication and publication

A standby follows [Full](../../datamodel/protocols/cluster/connection.dm)
through replay and live delivery, deriving any local views itself.
The leader sends only locally durable blocks. Track durable progress on
the connection per tenant, independently of the frequency of node reports
and of the groups formed by the local appender.

The normal replicated path waits for the standby to persist the block
before publishing it or acknowledging clients. When that standby takes
over, workers cannot have observed a later block through this path.
Keep track of which replica actually acknowledged each boundary. Another
standby may lag. Continuing without that acknowledgement can lose
published writes, including revocations. The policy for doing so is deferred.

Projection-only workers receive the control sequence with their
snapshot and each later decision with the relevant delta. Redacted and
full readers receive the `ControlWrite` versions in core. All consumers
retain their last accepted control head. Check the history as well as the number
when reconnecting. If the cursor is on a discarded branch, verify the
control evidence in `Rebase`, find a common prefix and rebuild before
resuming. See [checkpoint transfer](event-log-storage.md#checkpoint-transfer)
when the required prefix has been compacted.

## Secrets

The leader and every standby hold the
[control material](../../spec/index.html#control-material): each
established guard version, the keys of the leader scope and, for TDH2a,
the leader share of each live pair. A standby derives what it lacks from
the full log and requests it from the leader through
[AcquirePrimaryMaterial](../../datamodel/protocols/cluster/primary.dm).
No custodian participates in provisioning a standby. See
[key material transfers](../../spec/index.html#key-material-transfers).

Each transfer is sealed to a one-time key of the standby and signed by
the leader. The standby stores the material under its machine key and
reports [usable inventory](../../datamodel/README.md#key-material-report).
A promotion that keeps the membership keeps the material and the pairs.
When a member leaves the group, the leader reserves a new guard version
and a new epoch of the leader scope. A disconnected standby keeps its
assignment. Retained private copies and backups limit erasure.

## Moving a tenant

1. The root or a holder of `ManageStandbys` appoints the destination as
   a standby. A node admitted with the appointment has no worker
   capability and no custody entitlement.
2. The destination catches up on the log and obtains its control material.
3. For a planned move, stop new writes at the source, drain accepted
   writes, and check the destination's durable head and local material
   against that exact final block. A reported inventory alone is insufficient.
4. Sign the promotion and move traffic to the new leader. Remove the
   standby assignment of the previous leader when it is no longer needed.

Moving one tenant leaves the authority and history of other tenants on
the same host unchanged. A node with a worker capability keeps its
membership when its principal leaves the leader and standby group.

## Deferred implementation decisions

- Establish one accepted successor under competing proposals and
  partitions. Define the fencing of the former leader. Sufficient
  signatures on a proposal establish permission alone.
- Define publication timeouts, rollback limits and escalation if evidence
  of a newer head exists but its data cannot be recovered. Handle reused
  IDs and orphaned sessions, certificates and workload actions.
- Define emergency promotion readiness when a key is unavailable. Check
  revocations and retired pairs before resuming secret releases.
- Test standby loss, catch-up and restart, conflicting successors, stale
  control histories and discarded tails. Verify safe rejoining and session
  freshness before enabling reads on replicas.

## Hosting research

Bare metal reduces the risk that is shared across zones. A running dedicated
server does not depend on a provider's cloud control plane. Power, cooling,
and the provider's network remain shared, and only a second provider covers a
network fault of the provider.

OVH is the preferred provider for cost. The following was found on
2026-11-26.

- The Paris region has three availability zones, about 30 km apart, with one
  data centre each. Dedicated servers of the Scale and High Grade ranges are
  offered there.
- The other OVH locations are single sites. The fire at Strasbourg in 2021
  affected every building of that site.
- In Canada, OVH has a site at Beauharnois and a newer site in the Toronto
  region. No OVH site in Vancouver was found.
- Directories of data centres describe Beauharnois as eight buildings. OVH
  does not state the number, and it is not confirmed that a customer can
  choose the building of a server.
- OVH US is a separate company, a subsidiary of OVH Group, under United
  States jurisdiction. It has two sites, Vint Hill in Virginia and Hillsboro
  in Oregon, each one availability zone. A directory lists a second building
  at Vint Hill as planned for 2027. The two sites are too far apart for
  synchronous writes. A separate account is expected.
- Sydney has three data centres, in facilities leased from other operators.
  Which site a server lands in, the distance between the sites, and whether
  Sydney counts as one zone were not confirmed. The nearest other OVH site is
  Singapore.

### Hosting sources

- [OVHcloud: Paris 3-AZ region announcement](https://corporate.ovhcloud.com/en/newsroom/news/3az-paris-2024/)
- [OVHcloud: regionalisation and availability zones](https://www.ovhcloud.com/en/about-us/global-infrastructure/expansion-regions-az/)
- [OVHcloud: bare metal 3-AZ resilience](https://www.ovhcloud.com/en/bare-metal/uc-3-az-resilience/)
- [OVHcloud: dedicated servers hosted in Canada](https://www.ovhcloud.com/en/bare-metal/dedicated-server-canada/)
- [OVHcloud: Toronto data centre](https://www.ovhcloud.com/en-ca/lp/new-toronto-datacenter/)
- [Baxtel: OVH Beauharnois campus](https://baxtel.com/data-center/ovh-beauharnois-quebec-bhs)
- [OVHcloud US: infrastructure locations](https://us.ovhcloud.com/about/global-infrastructure/locations/)
- [OVHcloud US: CLOUD Act FAQ](https://us.ovhcloud.com/resources/faqs/cloud-act)
- [Baxtel: OVH Vint Hill campus](https://baxtel.com/campus/ovh-us-east-vint-hill-campus)
- [OVHcloud: new Sydney data centre](https://corporate.ovhcloud.com/en/newsroom/new-datacentre-sydney/)
- [NEXTDC: OVHcloud doubles Australian capacity](https://www.nextdc.com/news/rapid-expansion-ovhcloud-doubles-australian-server-capacity-opening-new-data-center-nextdc)
