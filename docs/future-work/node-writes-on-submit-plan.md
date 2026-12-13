# Node writes on Submit

What is left of a planning note from 2026-12-07. Its three steps are built
on the same day: the accept and the reject of a request for enrolment and
the eviction of a node are updates of a `Node` through the one write, and
the report of a node is a write of a group of its own that the node states
over its session. The built writes are in
[api.md](../engineering/api.md): Accept and reject, Nodes,
The report of a node, and The scheduler in a block for the reaction of an
eviction. The background is
[one-write-endpoint.md](one-write-endpoint.md#writers-that-stay-operations-of-the-queue).

This note keeps the decisions with their standing, what is not built, and
the open points.

## Decisions

| Decision | Standing |
|---|---|
| An endpoint outside `POST /v1/write` is not a write outside `Submit`. A request that needs work of its own in the handler, such as checking the token of a link that carries no session, keeps its endpoint and submits a write | Stated by the user |
| The accept and the reject of a request for enrolment go through `POST /v1/write` | Stated by the user, if they fit. They fit |
| An eviction has no force option | Stated by the user |
| What follows from an eviction is a reaction of the primary. The reply of the write does not state it | Stated by the user |
| The report of a node is a write the node states. The projection of a node holds what it reported, the node writes when its report differs, and the report leaves the hello. It is a change of the cluster protocol | Stated by the user |
| The chunk sync of a node stays as it is | Stated by the user |
| The accept, the reject and the eviction are updates of a `Node` in the group of entity writes, which takes the rename and the drain already | Chosen by the assistant. The other form is a group for each |
| The author states the enrolled time of an accept, and the primary does not compare it with its clock | Chosen by the assistant, as for `approved_at` |
| The answer to a request needs `node:create`, as the two endpoints did, and an eviction `node:delete` | Chosen by the assistant |
| An eviction moves a node from any member status (normal, unhealthy, draining, missing), as the endpoint did. The plan named normal and draining | Chosen by the assistant while building |
| Rule 10 reads the deployments that are current in the state the write leaves (`View.live`), and leaves out the internal deployments | Chosen by the assistant while building |
| The reaction finds the node in the changes of the operation, which the block keeps for it (`Block.changes`) | Chosen by the assistant while building |
| The failure of the ACME attempts of a node that leaves is `state.NodeDisconnected`, which the reaction and the end of a session both call | Chosen by the assistant while building |
| The scheduler keeps its guard for a deployment of a user placed on an evicted node, for a cluster that a release up to v0.0.643 evicted with force | Chosen by the assistant while building |
| The projection of a node holds its `Node` entity whole with the version of its last write, in the leaf `[3, node, 8]` (`NodeEntityLeaf`) | Chosen by the assistant. The other form holds `reported` alone |
| The report of a node is a group of its own, 15, with rules 150 to 153 | Chosen by the assistant |
| The cluster protocol stays 21. The plan named 22, but 21 is not released, and one release carries both | Chosen by the assistant while building, from the user's word that this work goes into the next release with everything since the last one |
| `host_addresses_unknown` leaves the entity and the table (field 5 reserved, the column dropped at open). The reconciler still reports a failed inventory in `NodeFacts` of the node contract, and the core then states the addresses the leaf holds | Chosen by the assistant while building. The data model of another thread reserved the tag the same day |
| The form of what a node states of itself (a WireGuard key in its canonical encoding, an underlay address that is not mapped, host addresses in canonical form) is rule 152 of the group, shared with rule 101 of the request (`reportedForm`). The plan named value laws | Chosen by the assistant while building: a value law needs an identity in `datamodel/entities/core/node.dm` and the law table generated again, and another thread held uncommitted edits of both |
| A report of another node, or of a node that is not a member, is an access refusal. A change of the identifier is refused by rule 151 | Chosen by the assistant while building |
| The core states one report at a version. A stale refusal waits for the next frame, and any other refusal waits for the next change of the facts | Chosen by the assistant while building |
| The start of the primary no longer checks the address family of its own underlay address. Its node reports through the write, which checks it (rule 153) | Chosen by the assistant while building |
| The leaf is encoded without validation, as a leaf of a state tree | Chosen by the assistant while building |
| A node states the architecture and the capacity of its machine (`NodeReported.architecture` and `capacity`, [The capacity of a node](../engineering/api.md#the-capacity-of-a-node)). The installer reads them first and stops on a machine it cannot read; the request for enrolment, which carries the certificate request, states them, so the node holds them from its create; a read that fails later is logged, no report is stated for it, and the state keeps the values it holds | Stated by the user on 2026-12-07 |
| NVIDIA GPUs are the one kind of device. The enum stays so that other kinds can be added | Stated by the user on 2026-12-07 |
| The capacity is read on one cadence, between 5 and 30 minutes | Stated by the user on 2026-12-07 as a preference. The assistant chose 10 minutes |
| The reconciler reads the capacity, and the core states it | Recommended by the assistant, agreed by the user on 2026-12-07 |
| The architecture and the capacity are optional in the value of a node and required by rules 101 and 152 (`reportedForm`). A node of a release up to v0.0.643 holds neither until its first report, and a rename, a drain or an eviction of such a node stays possible while it is away | Chosen by the assistant while building |
| The CPU count is the CPUs online, the memory is `MemTotal`, the disk is the size of the filesystem of the data directory, and the memory of a GPU comes from `nvidia-smi` and is left out when it does not answer | Chosen by the assistant while building |
| The genesis states the capacity the installer read for the node of the primary (`pq.PrimaryNode`) | Chosen by the assistant while building |

## Not built

- A value law for the form of what a node states of itself, in place of
  rule 152.
- A check that no two nodes state one WireGuard key or one underlay
  address (SEC-12 of the
  [security report](../security-reviews/opendeploy-security-report.html)).
  The report moved to the write and kept this gap.
- A bound on how often a node writes its report (SEC-10 of the same report).
  A report that changes nothing is not stated, and the engine refuses one
  that it receives.

## Open points

- Whether a write may evict a node and delete its user deployments
  together. Rule 10 reads the state the write leaves, so it may.
- A node that is evicted while its keyslots and chunk records are many
  makes a large event of the primary. Not measured.
- The laws on what the reaction writes. A reaction applies its mutations
  itself, as every rule of the primary does.
