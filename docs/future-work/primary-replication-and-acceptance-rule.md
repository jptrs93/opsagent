# Primary replication and failover

The [control model](../../datamodel/entities/core/control_record.dm) defines
one leader and a set of standbys per tenant.

## Rust implementation

The [engine](../../rust/crates/engine/src/control.rs) checks the signed
control chain and the exact handover boundary. The
[standby](../../rust/crates/engine/src/replica.rs) authenticates each
block and writes its own log before applying the block to MatDB.
The [runtime](../../rust/crates/runtime/src/replication.rs) consumes Full
over the member tunnel and provisions the standby. The
[handover tests](../../rust/crates/runtime/tests/runtime/handover.rs)
exercise an external approver, restart, both custody suites and a live
HTTP/2 handover.

The host supplies the control signer, endpoint routing, standby credentials,
reconnection and the decision to move. Self-hosted startup runs one leader.
There is no automatic election, conflict resolution or discarded-tail rebuild.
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

## Control history

A `ControlRecord` is an immutable core entity. The leader records it in
the first core event of each epoch. The [block](../../datamodel/block/block.dm)
continues to seal just core and reported. An index on statement sequence
can return the entire control history without replaying tenant data.
Retain all statements and their authorising signatures across compaction.

The founder signs statement 1 unless a TrustedPrimary cluster starts
from an independently pinned unsigned founding statement. A fresh nonce distinguishes two clusters
founded with the same keys. The statement digest is the permanent tenant
ID. Each successor signs over its sequence, previous statement digest,
exact resume point, leader, standbys and policy. The sequence is also the
block epoch. A different sufficient set of signatures on identical terms
leaves the statement digest unchanged.

Each member has a node ID and signing public key. Network addresses can
change independently. A consumer with pinned genesis can verify every
control change from these records alone. It still needs a trusted way to
learn about newer decisions. A valid chain alone cannot establish
freshness, absence of a rival successor, or possession of the log.

## Authority

Apply the **preceding** policy. The first managed configuration delegates
both powers to one external identity and leaves worker voting disabled.

| Signer | Permitted change |
| --- | --- |
| Control root | Appoint or remove authorities, replace policy, manage standbys and promote an existing standby |
| Authority with `manage_standbys` | Admit or remove standbys, including the associated control-only node changes |
| Authority with `promote` | Exchange the leader with a named standby |
| Future worker quorum | The same promotion, preserving every member, key and policy field |

One authority must have all powers needed by its decision. An overseer
can manage the next standby while workers alone handle routine promotion.
Voters sign the same statement and each signing key counts once. Voter
IDs, keys, weights and the required weight travel in the policy. Keep
authority changes under the control root. Rotating secret recovery
credentials alone conveys no control rights.

A control signer cannot author ordinary tenant changes, grant access or
appoint a custodian. The ability to add a replica does confer the ability
to choose a machine that will receive the log and primary material.
Treat that delegation as sensitive.

## Acceptance rule

The prospective leader chooses its latest durable, verified prefix and
supplies a [proposal](../../datamodel/protocols/cluster/primary.dm) with
the previous leader's seal signature in VerifiedWrites. Approvers can
verify this evidence without keeping the tenant log. In TrustedPrimary
they must independently accept the proposed prefix. The exact parent
remains mandatory. Only the previous control root can change [write trust](../engineering/signed-core.md#trust-by-epoch). A signed head proves what the previous
leader signed. It cannot prove that a later block does not exist.

Suppose A stops after block 1005. Standby B has 1004, the controller
has last observed 998 and two voters have seen 1001 and 1003.

1. B proposes 1004, binding the previous epoch and the hashes of both
   complete stream heads. The signers can check A's seal for 1004.
2. A voter that saw 1005 can present its signed reference. If B recovers
   that block and changes the proposed boundary, it needs new signatures.
   A minimum acceptable block is an approval condition local to a signer.
3. If 1004 is authorised, B starts the new epoch at exactly 1005. The
   first core event carries the control record. A's block 1005 belongs to
   the discarded tail. B cannot append a late block from A to this epoch.
4. A verifier checks the control signatures before authenticating B's
   block. A full replica checks the exact parent against its durable data.
   The former leader need never approve its replacement.

The parent must include the previous control record. A worker can be
behind without holding up promotion. A worker that has applied a discarded
tail must rebuild from accepted history. A later projection alone cannot
undo an external action or retract a secret already delivered.

When the leader stays in place, a membership or policy change extends
its current head. If another block commits before the change, obtain
fresh signatures over the new parent.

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

Projection-only workers receive the signed control chain with their
snapshot and changes with the relevant delta. Redacted and full readers
receive the original records in core. All consumers retain their last
accepted control statement. Check the history as well as the number
when reconnecting. If the cursor is on a discarded branch, verify the
control evidence in `Rebase`, find a common prefix and rebuild before
resuming. See [checkpoint transfer](event-log-storage.md#checkpoint-transfer)
when the required prefix has been compacted.

## Secrets

Every primary member hosts the keeper. A standby derives its requirements
from the full log and requests missing items from the leader through
[AcquirePrimaryMaterial](../../datamodel/protocols/cluster/primary.dm).
It obtains every required PrimaryMaster and Keeper version and, for
TDH2a, the existing primary share of each live pair. Standard needs no
primary shares. No custodian participates in provisioning a primary.

Only recipient-encrypted transfers travel on the authenticated channel.
The standby installs its own machine slots, persists shares locally by
their public points and reports [usable inventory](../../datamodel/README.md#key-material-report).
A leadership swap preserves the slots and pairs. A departed member loses
access to transfers and removes its material. A disconnected member
remains assigned. Retained private copies and backups limit erasure.

## Moving a tenant

1. An authorised controller adds the destination as a standby. A new
   control-only node has no worker or custody duties.
2. The destination catches up on the log and obtains its primary material.
3. For a planned move, stop new writes at the source, drain accepted
   writes, and check the destination's durable head and local material
   against that exact final block. A reported inventory alone is insufficient.
4. Sign the promotion and move traffic to the new leader. Remove the
   previous primary from the standby list when it is no longer needed.

Moving one tenant leaves the authority and history of other tenants on
the same host unchanged. A worker that also hosts a primary keeps its
worker membership when removed from control.

## Deferred implementation decisions

- Establish one accepted successor under competing proposals, partitions
  and voter changes. Define durable voting rounds, fencing of the former
  leader and recovery after loss of the control signing key. Sufficient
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
