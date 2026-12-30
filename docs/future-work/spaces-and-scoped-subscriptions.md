# Spaces, subscriptions and independent verification

**Discussion paper · Updated 29 December 2026 · OpenDeploy first edition**

A developer renames a laptop. Which machines should learn about it?
The same developer loses access to the production database. Which machines
**must** learn about that, and who can check that they did?

These two changes involve the same people and spaces. They have different
audiences. The design should explain both before we settle the state root
or extend the event format.

For a short review, read the position below, the
[production database example](#6-connecting-spaces-without-joining-their-histories)
and the [questions for reviewers](#questions-for-reviewers). For the
protocol decisions, start with [subscriptions](#3-what-makes-a-subscription-complete)
and [the state root](#4-verification-and-the-state-root).
[Section 9](#9-an-authorisation-state-every-participant-verifies) records
a later discussion that revisits the state root recommendation.
[Section 10](#10-where-lightweight-verification-stops) gives the current
recommendation, including [how workers reconcile WireGuard peers and
routes](#reconciling-wireguard-peers-and-routes) as workloads move.

## Position for review

**Give a space a formal role in deciding which state to distribute. Keep
one ordered history for the cluster.** A space is a useful default owner
of resources and a useful unit for grouping changes. A participant may
need less than one space, parts of several spaces and some facts that
belong to the cluster.

The central proposal is to make each dependency across that boundary
explicit. A developer should be able to reach one database without
production following the developer's entire space. Similarly, two spaces
should be able to use the same signed source without seeing each other's
deployments or acquiring its credentials.

| Question | Starting position |
| --- | --- |
| What does everyone receive? | Verified control history. Add a shared operational fact only if every participant needs it. |
| What is a space? | A stable home for resources, with explicit rules for administration, placement, custody and communication. |
| What does a worker receive? | The view required by its assignments, roles and permitted dependencies. Group common inputs by space where useful. |
| What does a developer receive? | A personal workspace on demand and a separate, narrow view for each enrolled device. |
| What should cross a space boundary? | A specific reference, authorisation or published fact with an identified provider and consumer. No automatic onward access. |
| What does a filtered reader verify? | In the first edition, control and the authority of its supplier. Define stronger claims separately before changing the seal. |

Device participation and formal sources are **first-edition goals**.
The designs below are proposals. Neither a new verification mode nor a
particular bridge implementation is assumed.

## 1. What exists today

### One history, several ways to read it

The [state protocol](../../spec/index.html#anatomy-of-a-log) orders writes
in blocks. Core and Reported have separate commitments. A mixed write has
one position and one atomic outcome. The [control sequence](../../spec/index.html#control-sequence)
is nested in Core and independently verifiable. All participants receive
control. It changes infrequently relative to workload observations.

The [subscription modes](../../spec/index.html#history-modes) already
separate the amount of history a participant checks from the records it
needs in full.

| Mode | What reaches the reader | Consequence for a change in an unrelated space |
| --- | --- | --- |
| Projection | A supplied snapshot and its changes. The worker trusts the authorised supplier for correctness and completeness. | Unrelated content can be omitted. The stream still advances by block. |
| Core | Redacted Core history for a standalone custodian. | The reader still receives the Core evidence. |
| Entities | Redacted Core history plus complete versions of records in scope. A worker derives its view. | Scope limits full bodies. It does not filter Core history by space. |
| Full | Every block, including Reported, for a standby. | The replica receives the change. |

A [distributor](../../spec/index.html#delegated-projections) verifies
history and serves workers. Its appointment is cluster-wide. It receives
the union of worker scopes. Moving distribution off the leader can reduce
leader bandwidth while leaving the distributor's visibility broad.

The [node projection](../../datamodel/projections/node_projection_tree.dm)
already groups some paths by node, some by space and some by deployment.
The [publisher](../../rust/crates/projection/src/node.rs) compares the
previous and current scopes. The tree is derived and has no root in the
block seal. The [state roots](../../spec/index.html#state-roots) cover
retained entity versions, metadata and counters in each partition.

### Existing dependencies between spaces

- A [deployment](../../datamodel/entities/core/deployment.dm) has one
  space for life. A [move](../../spec/index.html#spaces) creates a new
  identity, edits references and deletes the source in one write.
  A worker may still need an older pinned version.
- Space 1 is an ordinary numbered space with special shared uses.
  [Deployment validation](../../rust/crates/engine/src/validation/deployment.rs)
  permits certain references into it. The [network projection](../../rust/crates/projection/src/node/topology.rs)
  includes it in forward reachability. A host serving space 1 can need
  routes and peers from every hosted space.
- A [network policy](../../datamodel/entities/core/network_policy.dm)
  has two ends. A grant to one deployment can expand the worker's map
  to a whole additional space. The map is shared across workloads on
  that machine. Visibility of a name does not grant permission to connect.
- [Node access](../../datamodel/entities/core/node_access_policy.dm),
  hostname claims, grants, identities and shared capacity can constrain
  many spaces. A space alone cannot decide whether a node may host it
  or whether another deployment has already claimed a listener.
- A space has a [custody scope](../../datamodel/control/scope.dm).
  Creating a space reserves a key epoch. An existing all-spaces
  entitlement covers future spaces. An exact selector in control can
  disclose a space number even to a participant without its name.

A useful measure of isolation is **which other views change when a fact
changes**. Counting the entities that have a `space_id` misses most of
the difficult cases.

## 2. Should there be another level below control?

There is a good reason to distinguish control, shared configuration,
space resources and observations. They have different audiences and
rates of change. They do not form a single hierarchy. A frequent
observation can be private to one worker. A rare grant can also be
private. A shared setting can affect everyone without everyone needing
the record that contains it.

| Information | Typical audience | Suggested treatment |
| --- | --- | --- |
| Trust roots, appointments, verification policy | Every participant | Keep in control when needed to verify authority independently. |
| Cluster network parameters, common conventions | Participants using the relevant facility | A small shared projection derived from operational state. |
| Space identity, lifecycle and applicable configuration | Members, administrators and authorised consumers of that space | A directory filtered to the recipient. |
| Deployments, values, policies and services | Relevant workers, users and services | Space-owned records, narrowed by role and assignment. |
| A node's assignments or a laptop's peers | That participant | A private projection, including specific imports. |
| Status, connectivity and observations | Interested readers and operators | Preserve Core and Reported semantics independently of audience. |

**Three options for the directory**

1. **Publish every space to everyone.** Easy to bootstrap and useful if
   the product promises an open directory. It reveals names or IDs,
   creates a cluster-wide update on each addition and removal, and can
   disclose the user population once personal spaces exist.
2. **Publish a small shared header and relevant directory entries.**
   Recommended. The supplier resolves membership and sends the space
   descriptors needed by this recipient at the same head as its view.
   A grant can introduce an entry without the client already knowing
   its ID. Revocation can remove it without deleting the space.
3. **Create a second independently signed sequence.** Consider this only
   if a participant must check a decision independently of both the
   leader and its authorised distributor, with a distinct authority or
   continuity rule. A different update rate alone is insufficient.

Call the shared information **cluster configuration** to avoid confusing
it with space 1. Begin with no mandatory new record. Identify the fields
that a clean installation, a worker and a device each actually need.
In particular, avoid broadcasting the whole `SystemConfig`, user list
or space catalogue. Control appointments, selectors, block positions
and traffic patterns may still disclose activity. Hiding all evidence
that a space exists would be a stronger product commitment.

## 3. What makes a subscription complete?

A subscriber can ask two different questions. “What must I know now?”
calls for a view. “What happened in production?” calls for a history.
A grant created and revoked in the same block might leave the final view
unchanged. The history must still show both operations to an authorised
auditor. Make the choice explicit when describing a space subscription.

A filtered history can preserve the original order and positions. Giving
each space its own independently advancing chain would add decisions
about cross-space ordering, atomic moves, recovery and leader handover.
Keep those decisions at cluster level unless independent operation of
a space becomes a requirement.

For each kind of record, answer four independent questions.

| Question | Example for a production database |
| --- | --- |
| Who owns the record and may change it? | Production controls the service and who can reach it. |
| What evidence is needed to validate the change? | The grant, its issuer's effective authority and the existence of the target. |
| Who needs a resulting fact? | The device needs a name and route. The enforcement point needs an access decision. |
| What causes the fact to disappear? | Grant revocation, device removal, service withdrawal or loss of eligibility. |

For discussion, let `view(P, H)` be the authorised result for participant
`P` at accepted block `H`. It is assembled from shared facts, local
assignments, relevant space records and explicitly permitted imports.
Apply disclosure rules before delivering any of those inputs.

```text
apply(view(P, H), changes(P, H → K)) = view(P, K)
```

This is a test against a fresh derivation on the same accepted history.
It covers removals as well as additions. The runtime can compute it
incrementally. A space becoming visible requires its current records
and any required pins, even when none of them changed in the grant
write. A space becoming invisible requires removals even when every
underlying record still exists. A fact reachable for two independent
reasons stays visible until both reasons disappear.

### A write's scopes

There are three different sets one might put in a write header.

| Set | Example | Where to calculate it |
| --- | --- | --- |
| Owners of mutated records | A move changes resources in A and B. | Derive from the mutations and the preceding state, including the old owner of a deletion. |
| Inputs to validation | The move also needs grants, node policy and proof that no forbidden references remain. | Define per operation and law. Some checks remain cluster-wide. |
| Affected views | Workers in A and B, a multi-space worker, a consumer of an exported service and perhaps no developers. | Derive from the before and after views, including changed dependencies. |

**Start with a derived index on the supplier.** Index both ends of
cross-space relationships and the participants depending on them.
Recompute candidate views against the final state of the block. Deliver
one coherent change to a participant that sees both ends. Never send
the entire mixed write to a narrower reader just because one mutation
matches. A write can include unrelated private fields.

A signed list of owner scopes could later help select history. A signer
can list A accurately while a reader in B still misses a withdrawal.
Before making such a list normative, define how readers detect an
omitted scope, what a redacted reader can recompute and what listing
the other scopes discloses. Keep routing hints out of author signatures
until there is a precise claim to verify.

### What actually changes in a mixed block?

Suppose production moves a database to another worker, Alice renames
her phone and production revokes her database grant in the same block.
The direct access design would produce these results.

| Recipient | Change at the end of the block |
| --- | --- |
| Alice's device manager | The new phone name and removal of the database from her permitted destinations. |
| Alice's laptop | Withdraw the route and name. No need to disclose the new host. |
| Production workers | Update the assignment and permitted peer information where relevant. No phone name. |
| Another authorised database client | Replace the destination facts needed to keep connecting. No information about Alice's grant. |
| An unrelated staging worker | No operational content unless a shared dependency changed. |
| A full verifier | Every write in order, including the intermediate states needed to check them. |

A service move here means a change of host behind the same service.
This is a proposed example. Today deployment placement is fixed.

### Two different scaling goals

Filtering content reduces bytes. Avoiding work on unrelated subscribers
also requires an index, and avoiding empty frames requires a delivery
change. Today a projection advances even on unrelated blocks. Measure
all three separately.

If per-block traffic matters, try a supplier statement that a view is
unchanged through a later block. Limit this first to trusted projections.
It must preserve control delivery, report positions, changes of authority,
handover and rebase. A verifying reader cannot skip history on that
statement alone. At a change of supplier, take a fresh snapshot as today.

## 4. Verification and the state root

Consider the rule that a space with live referrers cannot be deleted.
A verifier following only A can check a reference from A to B if it
receives the relevant fact about B. If it is asked to approve deletion
of A, scanning A cannot establish that **no other space refers to A**.
The same problem occurs with globally unique names, shared ports and
revocations of cluster-wide grants.

There are three ways to handle a particular dependency.

- **Keep the check with a broader verifier.** A distributor validates
  the move and supplies the new view. State plainly what the recipient
  trusts. This is the first-edition default.
- **Make a bounded fact available.** For example, production publishes
  an immutable service ID and a revocable grant. A reader can check the
  issuer and target if it has the relevant authority evidence. It still
  needs to learn that a grant was withdrawn.
- **Redesign the rule or supply more evidence.** A future independent
  verifier could check an authenticated index of incoming references.
  It would also need assurance that every legal write maintains that
  index. Alternatively, allow a dangling reference to become unusable
  where the product can tolerate that. These have different semantics.

A reader does not necessarily need B's whole history. It does need a
stopping point for each check, such as a decision it can validate, an
explicitly trusted verifier or a rule whose inputs really are local.
Every new import should say where that check stops.

### Claims a future reader might make

| Claim | What would still need establishing |
| --- | --- |
| “This version was accepted.” | Bind the exact disclosed version and its position to authenticated history. |
| “This is the current version at H.” | Establish that no later update or deletion through H supersedes it. |
| “I received every record due to me at H.” | Establish the applicable subscription, complete membership of each query and all removals. |
| “This projection follows from those records.” | Check the transformation, including inputs from outside the space, or rely on a named party for that step. |
| “The transition was authorised.” | Check the relevant rules against the preceding state, including global constraints and all required effects. |
| “H is recent enough.” | Obtain independent evidence of progress or accept the possibility of withheld changes. |

These claims can be useful separately. A device may care most that
production authorised one destination. A worker may care most that the
exact artifact was approved for its assignment. Neither necessarily
needs to audit every legal transition in production.

### What to settle before freezing the format

The current [provisional calculation](../../spec/index.html#state-root-calculation)
groups historical versions by type within Core and Reported. It includes
allocation and pruning counters, even where no live entities remain.
A reader of redacted Core cannot recompute it from that stream alone.
The [node tree](node-projection-tree.md) changes with projection logic
and is deliberately outside those roots.

| Option | Benefit | Cost or missing guarantee |
| --- | --- | --- |
| Keep the two state roots and use authorised suppliers | Smallest change. Preserves one definition of replayed state. | No independent proof of a supplied projection's completeness. |
| Add a separately versioned commitment to selected current records or indexes | Can target a concrete question, such as all current assignments for one worker. | Additional maintenance, disclosure and verification rules. Requires a defined binding to the accepted block. |
| Group base state by space inside each partition | May make whole-space comparison and transfer cheaper. | Needs a home for shared records, global counters and relationships. Does not establish which records a particular device should see. |
| Commit to every rendered projection | Directly binds the output supplied for a participant. | Reintroduces the cost of updating many views and coupling projection changes to consensus on state. Still needs confidence in correct derivation. |

**Recommendation.** Keep the meaning of the two state roots independent
of distribution. Before finalising their encoding, sketch one independent
check for a worker assignment and one for a device grant. For each,
write down the exact facts, disclosures, trusted parties and update cost.
Compare the first two options against those examples. Preserve an edition
upgrade path for an additional commitment if it proves worthwhile.
A later addition can cover future blocks. It cannot supply evidence
that was never committed in earlier blocks without replay or a new
trusted starting point.
[Section 9](#9-an-authorisation-state-every-participant-verifies) records
a later discussion that revisits this recommendation for authorisation
records.

[D10](../../spec/next-steps.md#d10-retention-and-verification--settled-for-this-edition) is settled for this
edition. Keep all history and materialised versions. Operational verification
starts at genesis. A cached snapshot may accelerate recovery of an already
verified prefix. A control checkpoint alone establishes no operational
prefix. Neither finite retention nor a new snapshot trust model is needed
to explore scoped delivery.

## 5. Personal spaces and devices

### What does each identity mean?

A **user** exercises account permissions. A **device** is a separately
enrolled participant with its own keys, lifecycle and accountable owner.
A **space** organises resources and delegated administration. A **worker**
accepts workload assignments. One physical machine might fulfil both
device and worker roles, but enrolment for one must not imply the other.

A device participates in control continuity under the existing model.
Its operational view would consist of its own enrolment, permitted
destinations, names, routes, peer material and relevant changes. No
worker assignments, deployment bodies, custody role or cluster-wide
device directory follow from joining. Decide whether this is a new
projection under the existing trust model before adding a history mode.

| Personal workspace model | Attraction | Difficulty |
| --- | --- | --- |
| A device belongs directly to a user | Simple for access to one service. | Needs another grouping mechanism for device-to-device sharing and development workloads. |
| Every user immediately gets an ordinary space | Familiar ownership, grants and resource model. | Creation allocates a space and reserves custody material even for an inactive account. Existing wildcard policies and global reachability may apply. |
| A personal space is created on first use | Gives the user a natural home while retaining a durable resource identity. | Needs an explicit owner relationship, initial permissions and a departure policy. |

**Preferred starting point.** Offer every user a personal workspace.
Materialise it on first use as an ordinary space with an explicit owner
and a restrictive initial policy. Keep the space ID independent of the
user ID. Decide whether a device-only workspace justifies creating a
space and reserving a custodial key. If the only first use is connecting
a laptop to a database, prototype that flow with a user-owned device
before making space creation mandatory.

The owner can manage their devices and local sharing. Running workloads
requires placement permission and available capacity. Production access,
public ingress and access to shared credentials require separate grants.
Use policies to distinguish development and production initially. Add a
new space kind only for invariants that an owner must never be able to
remove.

**A restrictive default needs an inheritance review.** List every
`AllSpaces` grant, node policy, custody selector and default path to space
1. Decide which should include personal spaces. Existing cluster-wide
authority must be visible to the owner. A personal space must not
silently grant a laptop the privileges of a workload on the same network.
If a user leaves, revoke device eligibility and outstanding access, then
transfer, archive or delete the workspace under an explicit policy.

### Identity and address capacity

Keep `Deployment.id` as `u64`. An accepted ID range can be narrower than
the field holding it. Today's [space number](../../datamodel/entities/core/scalars.dm)
is limited to 16 bits. The [workload address layout](../../rust/reconciler/lib/network/addr.go)
gives deployment numbers 24 bits. Control selectors and reference
encodings also carry assumptions about spaces. Widening a single field
will not remove those constraints.

A future binding could let a new space use network number 6 while the
retired space keeps its historical ID. The binding needs a lifetime.
A disconnected peer may still send traffic for the previous meaning of
6. Reuse requires a way to exclude that traffic and expire stale peer,
route and name state. A generation recorded only in the log cannot
distinguish two otherwise identical packets.

Defer reuse. Compare allocating another prefix with changing the layout
when capacity warrants it. Account for the [IPv6 ULA format](https://www.rfc-editor.org/rfc/rfc4193.html#section-3.1)
and test coexistence of old and new configurations. Keep the logical
identity of a resource stable across any renumbering.

## 6. Connecting spaces without joining their histories

Use a concrete case. Alice wants to query the reporting database in
production over TCP 5432 from her enrolled laptop. Her phone, her
development workloads and Bob's laptop must not gain access. A second
database on the same production worker must stay private.

### A service and a grant

1. Production offers a stable service identity bound to the reporting
   deployment and permitted port. Production controls replacement of
   the backing instances.
2. A production authority grants access to Alice's specific device,
   subject to its current enrolment and Alice's eligibility. Alice may
   accept or decline the import. She cannot expand it, delegate it to
   Bob or substitute her phone.
3. Alice's device receives a local name and the connection information
   it needs. The enforcement point receives the corresponding decision
   and the identity evidence it needs. The production worker need not
   receive Alice's home directory or development history.
4. Removing the grant, revoking the device or withdrawing the service
   invalidates the path. Removing one of several independent grants
   requires recalculating access. Database authentication remains a
   separate responsibility.

A grant to an entire personal space would let Alice change who can reach
production by enrolling a device. That is a delegation decision for
production. Use it only when explicitly intended. Sharing between two
developers can follow the same pattern, with the owner of the destination
authorising inbound use. An imported service is never implicitly exported
again.

**Policy representation.** First try expressing this with a device
subject, a stable service target and a receiving-side grant. Reuse the
existing policy language where it expresses the same decision. The
[current network policy](../../datamodel/entities/core/network_policy.dm)
only names spaces and deployments, and management is cluster-wide.
Adding a peer variant alone would leave ownership, delegated approval
and revocation unresolved. A separate grant can compile into the same
enforcement rules.

### What would a bridge actually do?

| Path | Who needs to know about Alice? | Consequence |
| --- | --- | --- |
| Direct tunnel to the destination worker | That worker needs her device identity, relevant authorisation and peer information. | Direct attribution. Changes to device keys or endpoints can reach participating workers. |
| An encrypted packet relay | The same tunnel endpoints still need the peer relationship. | Helps reachability. It does little to reduce the destination's policy dependencies. |
| A gateway terminating two tunnels | The gateway authenticates Alice. The worker can accept a restricted gateway identity. | Bounds distribution to production workers. The gateway becomes trusted for enforcement and attribution and can see traffic inside the tunnels. |
| A service proxy | The proxy authenticates Alice and opens an authorised connection to a specific destination. | Narrow service exposure. Adds protocol, availability and operational constraints. |

[WireGuard's peer model](https://www.wireguard.com/#cryptokey-routing)
binds keys to tunnel addresses. A [DERP-style relay](https://tailscale.com/docs/reference/derp-servers)
forwards encrypted packets. A gateway terminating tunnels has a different
trust relationship. End-to-end application encryption can still protect
the database session across such a gateway.

A bridge can be useful even before choosing a packet path. Define the
relationship as an export and an authorised import. The supplier can
then derive the facts for each endpoint. If a gateway is needed, it
implements that relationship. It need not subscribe to both complete
spaces, and its routing role grants no power to issue or widen grants.

**Try the direct path and a service gateway against the same grant.**
For the first edition, favour direct access if the destination can receive
a bounded set of device facts cheaply. Favour a gateway where production
workers must be insulated from device churn or direct reachability is
poor. Choose the path independently of the grant format.

If production must independently identify the laptop, a gateway's source
address alone is insufficient. Carry verifiable client identity to the
destination or explicitly delegate that check. Decide who can appoint
a gateway, which services it may connect and what happens when it is
unavailable. Put an appointment in control only if participants need
independent cluster-level evidence of that authority. A forwarding role
alone does not justify control membership.

**Open failure case.** A stolen laptop and an isolated enforcement point
may both retain the last grant. Compare revocation on receipt, short-lived
authorisations and online checks for sensitive services. Define the effect
on new connections and established sessions separately. A requirement
to keep workloads running offline does not settle how long to admit new
developer connections.

## 7. Signed sources

Today a [deployment](../../datamodel/entities/core/deployment.dm) can
describe a Nix repository and commit or a remote image and version.
The [source proposal](opendeploy-to-address.md) asks how to authorise
what can run and who can retrieve it. Both belong in this review because
a single repository may supply many spaces.

**Start with a space-owned source and an explicit right to use it
elsewhere.** An organisation may also need a cluster-managed catalogue
of approved sources. A shared source should have one authority for its
definition. Distribute the relevant approved version to its consumers.
Reserve control for a trust rule that every participant must independently
enforce, if such a rule emerges.

| Decision | Owner | Evidence a consumer needs |
| --- | --- | --- |
| What origin, path and signing identities are acceptable? | Source administrator | A versioned definition and the authority behind it. |
| May production deploy from this source? | Source owner and production policy owner | A current use grant and any stricter local restrictions. |
| What exactly was approved? | Author or authorised builder | An immutable artifact identity and evidence linking it to the approved inputs. A signed source revision alone does not identify a build output. |
| Who may retrieve it? | Credential owner | A narrow fetch permission for the designated worker, checker or builder. Approval to deploy conveys no right to read the credential. |

For example, staging and production import the same private repository.
Revoking staging's grant changes staging's view and the relevant fetch
authorisations. Production's deployment and pins are unchanged. Rotating
the fetch credential should affect only the agents that fetch. Changing
a shared signing policy can legitimately affect both spaces.

Separate three questions when revoking trust. Can an old deployment
still be audited? Can an existing instance restart from a cached artifact?
Can a new instance fetch or run that artifact? Preserve the historical
approval for audit. Decide the latter two explicitly, including the
offline case. A worker receiving only a trusted projection can check an
artifact against a supplied digest. Independent approval additionally
requires a trusted basis for that digest and the applicable source policy.

## 8. Review plan

### A small experiment before committing to a format

Use one cluster with production, staging, two personal spaces, space 1,
a worker shared by production and staging, a dedicated production worker,
two developer devices and a distributor. Use full derivation at every
head as the reference. Compare these three delivery strategies.

1. The current projection and redacted history modes.
2. Space-filtered operational events plus a directory and explicit imports.
3. The same derived projections as today, with space and dependency
   indexes selecting recipients and shared results reused where possible.

For the second strategy keep original block and write positions. Deliver
the visible parts of each atomic change together, with an explicit
statement of which checks are delegated. A subscriber to all of A may
be entitled to its events. A worker inside A usually has narrower rights.
Do not give every worker the event stream merely because it hosts one
assignment.

| Change | What to look for |
| --- | --- |
| Alice renames her phone | No production payload or production view recomputation unless the name was explicitly exported. |
| Production rolls its database | Direct clients receive changed connection facts if needed. A gateway can keep its public endpoint stable. Neither path discloses production configuration to Alice. |
| Alice's laptop is revoked while offline | Identify the smallest set of parties that must change state to block it. Record any period of continued access. |
| A grant exposes an unchanged target, then disappears | The new view is complete at handoff. Losing the last reason for access removes the relevant facts. |
| A resource moves from A to B | A dual-space reader sees one atomic result. An A-only reader gets the withdrawal and any still-required pins. |
| A shared source changes or one consumer loses access | Only the relevant consumers and fetch agents learn the change. No credentials appear in the general stream. |
| A distributor omits a withdrawal or a leader supersedes a grant | State which readers detect the omission, which rely on the supplier, and how accepted state is rebuilt without mixing histories. |

Count changed bytes, empty frames, participants examined, views rebuilt,
history needed at join, private facts disclosed and time to enforce
revocation. Repeat with many mostly idle personal spaces and a busy
shared service. Compare who bears the cost, including distributors and
gateways. A useful negative test is to change a record in B that no
declared dependency of A reads and compare A's view before and after.

### Questions for reviewers

1. **Product boundary.** Is the first device use case private access to
   a few services, a personal network between devices, or a development
   environment that can run workloads? Which must work on day one?
2. **Privacy.** May every participant learn the names, IDs, count or
   activity of other spaces? Are personal spaces covered by existing
   wildcard rules and space 1 defaults?
3. **Trust.** Which exact false statement from a compromised supplier
   should a worker or device detect independently? What evidence would
   suffice, and what remains trusted?
4. **Dependencies.** Which existing cross-space references genuinely
   require remote records? Which can use a stable service or resource
   identity? Who checks the absence of conflicting references?
5. **Access.** Must the destination authenticate the device itself?
   Can a production-approved gateway vouch for it? How quickly must
   revocation take effect if one side is disconnected?
6. **Format.** Which of these cases would be impossible to support by
   adding a new subscription or commitment in a later edition? Identify
   the historical fact that would be missing.

**Suggested decision order.** Agree on disclosure and choose the first
two independent verification claims to test. Trace the device and source examples.
Then settle the meaning and encoding of the state roots and the limits
of the ID spaces. Only add fields to every write if the experiment shows
a requirement that cannot be met by a derived index or a separate
delivery format.

## 9. An authorisation state every participant verifies

**Recorded on 28 December 2026. Nothing here is decided.** This section
records a discussion held after the paper. It explores one answer to
the [trust question](#questions-for-reviewers). A participant checks for
itself who may sign and who holds each right. It then needs only a
filtered part of the operational history.

The discussion departs from the paper in two places. Every participant
receives a shared operational state, where the [position](#position-for-review)
adds one only if every participant needs it. A state root follows what
a participant holds, against the
[recommendation](#what-to-settle-before-freezing-the-format) in
section 4. It also reopens reasoning of 21 December, listed under
[what this revisits](#what-this-revisits).

Each point carries a mark.

| Mark | Meaning |
| --- | --- |
| **Direction** | Stated or agreed by the project owner in the discussion. Still open to change. |
| **Proposal** | Raised in the review. Not confirmed. |
| **Open** | No position yet. |

| Point | Mark |
| --- | --- |
| Every participant holds the whole authorisation state and checks it independently | Direction |
| A signer builds that state itself and names it in each write | Direction |
| The state has its own head and sequence number under the seal | Proposal |
| A write that changes the state names its exact predecessor | Proposal, with a stated concern about the rate of key writes |
| A delegated key is a certificate, and the certificate is the write that created it | Direction |
| The creation write fixes the expiry of the key | Proposal |
| Early revocation of one delegated key | Open |
| Grants come in a cluster kind and a space kind | Direction, tentative |
| A space has its own authorisation root, and an entity joining two spaces sits in both | Direction, exploratory |
| Settle the grant kinds now and the space root later | Proposal |

### The goal

**Direction.** A participant verifies the cluster's authorisation state
without relying on its supplier or the leader. It knows the approved
users, the valid keys and the rights each holds. Given that, it needs
only the events of its own spaces and the entities that join them to
other spaces.

A worker gets this assurance today only in
[Entities mode](#1-what-exists-today), by following the whole redacted
Core history. The [lighter worker subscription](signed-writes-and-verification.md#a-lighter-worker-subscription)
deferred on 21 December is the nearest earlier design. It claims
authorship alone. This discussion asks what it takes to claim permission
and order as well.

### The authorisation state

Call the state **C**.

- **Contents.** C holds every record that can end a signature chain or
  decide a permission: approved users, their permanent credentials,
  grants, grant templates, service accounts and node keys.
  **Direction:** a user awaiting approval stays outside C.
- **Delivery.** **Direction:** every participant receives every write
  to those records and holds C whole. A new subscriber receives a
  snapshot of C and then its writes.
- **Absence.** A reader that holds the whole set can check for itself
  that no deny applies and that a key is not revoked. Deny rules can
  stay. Absence was the main obstacle to a filtered reader in
  [section 4](#4-verification-and-the-state-root). It remains for sets
  outside C.
- **State root.** The [provisional calculation](../../spec/index.html#state-root-calculation)
  is a set hash for each type. Only a holder of the whole type can check
  it. Every reader of C is one, so C needs no proofs for a part.
- **Trust mode.** C proves itself only under `VerifiedWrites`.

**Proposals for the entity model.**

- **Membership by entity type.** A pending user holds credentials inside
  [`User`](../../datamodel/entities/core/user.dm) today. If a pending
  user becomes its own type and approval creates the `User` and its
  credentials, C is a plain third partition beside Core and Reported.
- **A node key of its own.** A reader of C needs a node's signing key
  and none of its other fields. This is the `NodeKey` item in the
  [open items](opendeploy-to-address.md).
- **A snapshot is as good as what names its root.** Checked against the
  seal, it trusts the leader at the moment of joining. Replaying the
  writes to C from genesis needs no such trust. Replay stays cheap only
  while C is small and changes rarely.

### What a signer commits to

**Direction.** A signer builds C from the writes it received and names
the result in each write it signs. It does not sign a value the leader
showed it. The statement has the form "C equals this at block N". N need
not be the block immediately before the write.

Every signer then verifies C. A cluster with no distributor or standby
still has verifiers.

- **No invented writes.** The signer checks the signature chain of each
  write to C.
- **No dropped history.** A returning signer checks that C extends the
  head it last accepted. Its own earlier revocation cannot vanish
  unnoticed.
- **Signers check each other.** A's next write to C names A's head.
  B refuses it if the leader showed B a different history.

Two limits apply. The first build needs an anchor, or it is still the
leader's word. A browser runs code the leader served, so the full value
is for agents, command-line clients and nodes.

**Proposal: a head and a sequence number.** C gets a third
[stream head](../../spec/index.html#branch-heads) beside Core and
Reported. It holds a sequence number, the history hash and the state
root. The number advances once for each write that touches C, and the
seal covers the head. The number alone gives nothing against the leader.
Its value comes from the hash chain and from signers naming it.

- **A stable name.** A statement about block N is out of date one block
  later. A statement about position 4812 stays exact until C next
  changes.
- **Join and resume.** A snapshot is "C at k" and the stream continues
  from k+1.
- **Comparison.** Two participants compare a number and a hash to
  detect a fork.

**Proposal: a rule for each kind of write.**

| Write | The named head must be | Conflicts |
| --- | --- | --- |
| Operational | Any ancestor | Never |
| Changes C | The exact predecessor | Only with a concurrent write to C |

An operational write is judged against C at its own position, and entity
versions fix its meaning. Between the named head and that position, the
verifier relies on the leader's seal for writes to C until a later
honest statement covers the range.

A write to C depends on C for its meaning, for example which users a
selector selects. The exact rule orders C by its signers. That is the
property of the [control sequence](../../spec/index.html#control-sequence),
without the nested model. A signer that names the exact predecessor can
also sign the resulting root.

A conflict costs a second passkey prompt, because nearly every user
write to C needs a [permanent key](../../spec/index.html#permanent-key-requirements).
The rule is affordable only if C changes rarely. That leads to keys.

### Keys

**Direction.** With a few thousand developers using agents, a key is
created every few seconds. The exact rule cannot hold on a state that
changes that often.

Delegated keys in C have three costs. Relaxing the rule removes only the
first.

- **Conflicts.** A grant signer takes seconds at a passkey prompt and
  conflicts with every key write in that time.
- **Growth.** [`UserSigningKey`](../../datamodel/entities/core/user_signing_key.dm)
  and [`AgentSigningKey`](../../datamodel/entities/core/agent_signing_key.dm)
  records are never deleted. Every participant would hold every key
  ever made.
- **Disclosure.** Every participant sees each sign-in and each agent
  start.

**Direction.** A delegated key is a certificate and stays out of C.
The certificate is the signed write that created the key. A node that
receives a deployment holds C, so it knows every permanent credential.
It sees the signature on the deployment write and is given the write
that created the signing key at the same time.

| Key | Its creation write is signed by | In C |
| --- | --- | --- |
| Permanent credential | A root or admission signature, or a live credential of the same user | Yes |
| Temporary user key | A permanent credential | No |
| Agent key | A temporary user key | No |
| Workload session | The node's key | No |

The creation write is still committed, outside C. A reader checks it by
its signature, not by its position in a history.

**Proposals.**

- **Expiry inside the creation write.** A [lifetime](../../spec/index.html#expiry-and-revocation)
  runs from the acceptance time of the first active version, which the
  leader assigns. A reader given only the creation write would take that
  time from its supplier, and a leader holding a stolen expired key
  could present a later one. The record should state a fixed expiry,
  bounded at admission. An agent key's lifetime runs from activation,
  a second write, so the approval should fix it.
- **Judged at the write's position.** A node may receive a deployment
  weeks after it was written. It compares the expiry with the block
  time of the deployment write, not with the present.
- **Logout discards the key.** Logout revokes the temporary key today.
  If a revocation is a write to C, C changes on every logout.

**Open: early revocation of one delegated key.** Revoking the parent
ends every child, and a user who is no longer active loses every key.
The open case is one key believed stolen.

| Option | Consequence |
| --- | --- |
| Not covered | Lifetimes of 12 and 6 hours bound a stolen key. The only faster response is revoking the permanent credential. |
| A counter on the user in C | **Proposal.** Each creation write states the counter. One write ends every delegated key of that user. No list is kept, and C changes only when someone uses it. |
| A list of revoked keys in C | Exact. C changes on every revocation, and entries must be removed at expiry. |

An agent key is the key most likely to leak, and six hours of deployment
rights is long. That is the argument for covering the case.

The certificate form has costs.

- **Agent key lifecycle.** Awaiting collection, activation within
  fifteen minutes and one approval for each key need a new form.
- **No list of live keys.** A user has no cluster-wide list of their
  live keys. A key shows only where it has signed.

### Cluster and space levels

**Direction, exploratory.** Authorisation has two levels.

- A cluster root covers approved users and cluster-wide grants.
- A space root covers the authorisation entities local to one space.
- An entity that joins two spaces, such as a
  [network policy](../../datamodel/entities/core/network_policy.dm),
  sits in the root of each. Other spaces do not need it.
- A client that writes such an entity must hold the state behind every
  root involved. A user with limited rights cannot make that write.
  The restriction is intended.

The [mixed write](../../spec/index.html#branch-heads) is the precedent.
It contributes the whole event to both branch heads. With a set hash,
the entity's hash is added to each space's root, so no proofs are
needed. **Proposal:** state the restriction as a rule. Whoever writes
to a root holds that root.

**Direction, tentative.** Grants come in a cluster kind and a space
kind, as Kubernetes separates a ClusterRoleBinding from a RoleBinding.
A [grant template](../../datamodel/entities/core/authz_grant_template.dm)
corresponds to a ClusterRole. A space grant may bind a cluster template.

**Proposal: what the split needs.**

- **One home for each grant.** An [`AuthzGrant`](../../datamodel/entities/core/authz_grant.dm)
  holds one rule list today. It can mix cluster permissions with rules
  for several spaces.
- **A closed check.** A permission check on a target in space A reads
  C and A's root, and nothing else.
- **Names unique within a root.** Grant names are unique across the
  cluster today. A space reader cannot check that.
- **Each write names every root it depends on.** A space grant names
  A's exact predecessor and any ancestor of C. An "all approved users"
  selector then accepts whoever C approves later.
- **A space-level right to manage grants.** `access.write` has no scope
  today, so only a cluster administrator can write a grant. A space
  grant allows a right limited to one space and, through
  `delegation_allowed`, to what the author holds. User approval stays
  at cluster level.
- **Space heads under the seal.** The seal would cover one root over
  the space heads.

**Why a space root.** For authorisation records the motive is
confidentiality, with fewer conflicts as a smaller gain. It is not
performance. With delegated keys out, C is small and changes rarely
whether or not space grants sit in it. For 3,000 developers the review
estimates roughly 10,000 records and tens to hundreds of changes a day.
This is an estimate, not a measurement.

A space root gives a complete, checkable set to the participants who
should hold it. For grants the alternative is that everyone holds them,
which is cheap. For a policy between two spaces there is no cheap
alternative. Performance becomes a motive only if a space root also
covers operational state.

**Proposal: two decisions.** The grant kinds are worth having for the
access model alone and can be settled in the entity model now. Whether
space grants are hashed under C or under a space root can wait for the
question of a space head over operational state.

**Proposal: a first sorting of the records.**

| Home | Records | Changes on |
| --- | --- | --- |
| C, held by every participant | Approved users, permanent credentials, cluster grants, grant templates, service accounts, node keys, node access policies, the list of spaces | Actions of a cluster administrator |
| Authorisation of one space | Space grants, network policies that name the space | Administration of that space |
| Certificates, under no root | Temporary user keys, agent keys, workload sessions | Each sign-in, agent start and instance start |
| Outside both | Pending users and nodes, invitations, link keys, recovery requests and all operational state | Everything else |

### Disclosure

**Direction.** No formulation was found that keeps this verification
without disclosing users and keys to every participant. A certificate
chain pruned to one write still discloses the keys in it. The concern
is an attacker who links a key to a real person and targets that person.

**Proposal: accept the disclosure.**

- The name, email and WebAuthn handle of a
  [`User`](../../datamodel/entities/core/user.dm) are redacted.
- Keys are specific to the cluster. A passkey belongs to one site, and
  a [signing phrase](../../spec/index.html#signing-phrases) derives its
  key with the cluster ID as salt.
- The audience is enrolled participants. An Entities worker already
  receives more.

What stays visible is the number of principals, which of them hold broad
rights, and rights by space number. As certificates, delegated keys no
longer show every participant when a user signs in. A device can stay on
a supplied view and receive none of this.

### What this leaves unsolved

- **A withheld tail.** A reader cannot tell that its supplier stopped
  sending. This is the freshness claim in
  [section 4](#claims-a-future-reader-might-make).
- **A reader that was not there.** A reader that joins or catches up
  later is handed a space's history or snapshot. A leader holding a
  stolen, since-revoked key could place an operational write before the
  revocation for that reader. A signer that names a recent block seal
  would close this. **Direction:** this belongs to the operational
  history and is set aside here.
- **Sets outside C.** Unique names, hostname claims, listener ports and
  "no other space refers to this one" stay unverifiable to a reader of
  one space.
- **The tail after the last honest write.** A leader holding a stolen
  key can rewrite it for a reader with no accepted head of its own.
  The list of distrusted keys in a control decision remains the backstop.
- **Placement across a policy.** A's nodes need to know which node hosts
  the destination in B. That is B's reported state, and the shared
  entity does not carry it.
- **Link keys.** A recovery redemption is signed by a link key and
  changes a user in C. The sorting above does not account for it.

### Alternatives explored

- **A sequence ordered by the leader alone.** It protects against a
  supplier that is not the leader. It gives nothing against the leader.
- **The nested model of control.** It fixes the order by signers. The
  exact rule gives C the same property without a second entity model.
- **A signer commits to the region its write changes.** It conflicts
  often, and versions of existing records cannot state that a record is
  absent.
- **No deny rules, a revocation list and grant chains.** A reader holds
  a revocation list and receives the chain of grants behind each write.
  This discloses less. It replaces holding C whole and moves each
  exception into the selector of an allow.

### What this revisits

| Earlier position | What changes |
| --- | --- |
| [Section 4](#what-to-settle-before-freezing-the-format): keep the state roots independent of distribution | Once a signer builds and names a root, the root has to match what a signer holds. |
| [No head in the seal](signed-writes-and-verification.md#a-lighter-worker-subscription), 21 December | That reasoning rejects a head assigned by the leader and a sequence signed by each author. Here every signer names the shared head, so a stolen key cannot rewrite positions that honest signers have built on. |
| [A lighter worker subscription](signed-writes-and-verification.md#a-lighter-worker-subscription), deferred on 21 December | This discussion is a fuller form of it. It adds permission and order to authorship. |
| [Two write modes](signed-writes-and-verification.md#write-modes-and-consumer-levels), 21 December | Unchanged. The discussion implies a delivery mode between Projection and Entities, not a write mode. |
| [Section 3](#3-what-makes-a-subscription-complete): keep ordering decisions at cluster level | Unchanged for C, which keeps the positions of the one log. A space root with its own sequence reopens it. |

### Questions for the next review

1. **Disclosure.** May every participant learn every principal and
   permanent credential in the first edition?
2. **Contents of C.** Which records belong in C? Correct the first
   sorting, including link keys and the policies written by a cluster
   administrator about one space.
3. **The exact rule.** Does it hold on C once delegated keys are
   certificates? What rate of writes to C does a large cluster produce?
4. **Revocation.** Is early revocation of one delegated key covered,
   and by which option?
5. **The first copy.** What anchors a new participant's first copy of C?
6. **Space roots.** Does the first edition need a space root, or only
   the two kinds of grant?
7. **Format.** Which parts must be in the first edition's format?
   A statement cannot be added to a write that is already signed.

## 10. Where lightweight verification stops

**Recommendation for review.** Keep one ordered log. Commit separately
to cluster and space authorisation. Leave space commitments for
operational state open. Assume a scheduler can move a workload between
nodes without a new signature from the deployment author.

### One owner per entity

Give each entity one authoritative home, either the cluster or one
space. Several participants may need evidence from the same entity.
That alone gives them no authority to change it.

- **C** covers cluster identities, permanent credentials, cluster
  grants and shared grant templates.
- **Sₐ** covers the grants local to space A. When Ben gives Alice access
  to his personal space, only that space's authorisation head changes.
  A worker elsewhere need never learn that relationship.
- **Operational state** includes deployments, assignments and network
  policies. The permission to edit a network policy belongs in the
  authorisation model. The policy itself describes traffic to permit.

For a permission on a resource in A, aim to answer the question from
C, Sₐ and the relevant facts about the target. Receiving Sᵦ later must
never uncover a deny that changes the answer for A. A write exercising
rights in both spaces needs both checks. A reference to B alone does
not give its reader a reason to receive all of Sᵦ.

### What a worker can claim

Under `VerifiedWrites`, a lightweight verifier should be able to explain
who authorised each supplied input it relies on and derive its own
configuration from those inputs. Keep trusted `Projection` delivery
available. Today's [`Entities` worker](../../rust/crates/projection/src/node/topology/local.rs)
already derives its view locally from the whole redacted Core history.
The proposal here is to do so with fewer records.

| Question | Proposed boundary |
| --- | --- |
| Who signed this write? | Check the signature and the binding of the disclosed fields to the signed write. |
| Did that author have permission? | Check the relevant grants, denies and credential status against verified authorisation state for the write. |
| Does the local configuration follow from the supplied facts? | Derive it locally. Refuse a permission or route that lacks required evidence. |
| Was the scheduling decision legal, the hostname unique or a deletion free of foreign references? | Leave these correctness checks to full verification. |
| Did the supplier include every relevant change through the stated head? | Trust the supplier for operational completeness. A withheld withdrawal can leave an old permission in force locally. |

Checking permissions at acceptance requires evidence of where the write
falls relative to grants and revocations. A signature naming an earlier
authorisation head alone cannot establish that ordering. Until the
format supplies that evidence, a filtered reader relies on the supplier
for the write's position. Even full replay cannot reveal a withheld tail.

### Declared dependencies and live permissions

**Recommendation for review.** Keep deployments directly addressable.
For connections between deployments, use two existing resources. The
source `Deployment` declares what each version needs. The destination
space's `NetworkPolicy` controls what it currently permits across the
boundary. This revises the separate service and import proposal in
[section 6](#6-connecting-spaces-without-joining-their-histories).

For example, an API in A needs its local cache and production Postgres
in B. The names below stand for stable IDs.

```text
Space A                                  Space B
Deployment API, version 3                NetworkPolicy
    connects_to                              source       A.API
        Deployment(A.Cache)                  destination  B.Postgres
        Deployment(B.Postgres)               ports        TCP 5432
```

| Source declaration | Connections the instance may initiate |
| --- | --- |
| Empty (default) | None to other deployments. |
| `Deployment(A.Cache)` | To Cache. Destinations implicitly accept declared connections within their space. |
| `Deployment(B.Postgres)` | To Postgres while a matching inbound policy permits it, on the permitted ports only. |
| `OwnSpace` | To every deployment in A, including future ones. It grants no access to B. |

The declaration supplies the source's consent. Neither side alone can
cause the other to install cross-space routes. Replies need a return
path. A new connection initiated in the opposite direction needs its
own permission. Internet access is a separate question.

An exact dependency follows replicas, replacements and changes of
placement automatically. Use `OwnSpace` when the set of deployments
itself is unknown in advance, for example a monitor that discovers new
workloads. It deliberately accepts the cost of a dense network map.

Make `network_policy.manage` a space-scoped permission included in full
space administration. Allow narrower roles to omit it. Keep space and
deployment selectors and optional port restrictions. Extend selectors
to devices, with a separate decision still needed on how a device
accepts an offer. Defer cluster networking overrides and relay choices.

### Rollout, withdrawal and deletion

Pin `connects_to` with the workload. Changing it alone triggers the
[usual rollout](../../rust/crates/engine/src/operators/scheduler.rs#L267).
That costs a rollout to correct a forgotten dependency, but keeps a
version's requirements reproducible. Rolling back restores the old
declaration subject to today's permissions.

Suppose API v4 drops Postgres while v3 drains. Keep the path for v3
while the policy allows it. A shared route on the host must never
give v4 the same access. Enforcement therefore needs to distinguish
source instances where declarations differ. Today's
[destination filter](../../rust/reconciler/lib/network/filter.go#L329)
matches whole deployments or spaces. Test this case with both versions
on the same worker.

If B withdraws the last matching policy, the withdrawal applies to
**every** version once reconciled. B's workers reject new connections.
A's workers drop any DNS entries, routes and peers no longer needed.
Only B records a write. Neither deployment needs a restart. A later
matching policy can restore access while the declaration remains.
Within a space, removing a declaration by rollout still leaves older
instances with their declared access until they retire.

**Open question.** Must withdrawal also terminate established flows?
The [current filter](../../rust/reconciler/lib/network/filter.go#L140)
accepts established traffic before checking deployment rules. A policy
change alone does not guarantee disconnection.

Allow deletion of a target while another deployment declares it.
Leave the dependency unresolved and warn in the UI. Recreating the
target under the same name gives it a new ID and restores no access.
Review the [existing deletion laws](../../datamodel/entities/core/deployment.dm#L315)
for address references and policies, and decide how the
[reference check](../../datamodel/entities/core/references.dm) treats
an unchanged broken reference on a later edit. Keep separate rules for
pinned inputs required to construct a workload.

### What the worker needs to build its network map

Derive the map locally from authenticated records or verifiable portions
of them. Take the union of the paths needed by local instances, retaining
which instance may use each path. Both ends need routing information.

| Remote record | Facts needed for a permitted path |
| --- | --- |
| Deployment | ID, space, networking mode, name where needed for DNS and the relevant declaration when checking the source. |
| Instance | ID, pinned deployment version, ordinal, assigned node and lifecycle state, including standby, serving and draining placements. |
| Node | Membership, identity, WireGuard public key and endpoint. |
| NetworkPolicy | Applicable cross-space selectors and ports, with evidence of authority for the decision being checked. |

Today the [worker](../../rust/reconciler/lib/projection/net.go#L182)
already derives its WireGuard peers from the hosts of remote routes.
The [projection](../../rust/crates/projection/src/node/topology.rs#L370)
selects those routes broadly. A policy naming one deployment can bring
in both spaces' routes. Narrow that selection to the permitted paths.
With exact dependencies, moving an unrelated deployment should leave
the map unchanged. `OwnSpace` may require the networking facts for every
participating host. Neither case requires full remote workload specs or
records for nodes merely eligible to host workloads.

### A deployment moves while a connection is permitted

Production permits API in A to reach Postgres in B on TCP 5432.
API moves from node 7 to node 12. The deployment and policy stay
unchanged. What should the Postgres worker receive?

1. The inbound policy and evidence that its author could open Postgres
   to API. Production owns that decision.
2. The identity of API, its space, the declaration on the pinned version
   and the relevant assignments. The
   [current deployment](../../datamodel/entities/core/deployment.dm)
   fixes one node. With dynamic scheduling the worker must authenticate
   the scheduler's decision separately. For clarity on section 9,
   [`Instance.node_id`](../../datamodel/entities/core/instance.dm) is
   Core state. A worker's report of what ran is a separate observation.
3. The member identity, WireGuard key and endpoint of each host needed
   for those assignments. Derive the permitted source addresses for
   each peer locally. During a handover both hosts may need routes.
   Remove the old binding when its last applicable assignment ends.

This checks that the recognised scheduler assigned API to the peer's
node. The worker still relies on the scheduler to respect placement
constraints and on the remote host to isolate its workloads. A peer key
authenticates a host. It cannot prove which process sent a packet.

If a compromised scheduler assigns API to a genuine but ineligible node,
this lightweight check can pass. Participants that need to detect that
case should verify the scheduling laws against the full relevant state.

Treat the resulting subscription as a dependency on selected facts.
If we later commit to imported connectivity, include just those facts.
Including the other space's entire root would propagate unrelated
changes and create cycles when two spaces connect in both directions.

### Reconciling WireGuard peers and routes

**Agreed direction for the first edition.** Derive one WireGuard peer
per remote node needed by the current set of permitted paths. Include
both directions of traffic and combine all local workloads' needs.
Reconcile the resulting set once per accepted view. A restart on the
same node or a new replica on an existing peer can change address
prefixes without changing the peer set.

For the API move above, the Postgres worker follows the assignments.

| Placement change | Postgres worker action |
| --- | --- |
| Node 12 is eligible or the instance is pending | No peer or route is needed for this assignment. |
| The replacement starts on node 12 in standby | Add or reuse the peer for node 12. Prepare the permitted placement routes while node 7 still serves. |
| Node 12 takes over and node 7 drains | Move the stable serving prefix to node 12. Keep the permitted placement prefixes needed for replies to node 7. |
| The old placement ends | Remove its routes and allowed addresses. Keep the peer for node 7 only if another path still needs it. |

Policy withdrawal takes precedence over draining. A shared peer never
justifies retaining a withdrawn workload's access. Promotion need not
wait for every subscriber to acknowledge a network update. Preparing
the standby reduces the window for disruption, but a worker that learns
of the move late can still experience a temporary loss of connectivity.

Keep the [incremental peer updates](../../rust/reconciler/lib/network/wgpeers.go#L30)
that preserve sessions and learned endpoints for retained peers.
Apply the same approach to kernel routes. The
[current reconciler](../../rust/reconciler/lib/network/transport_linux.go#L211)
issues `RouteReplace` for every desired remote route on each pass.
Compare against installed routes so unchanged ones need no write and
missing or incorrect ones are repaired.

The trade-off is a smaller steady peer set against bursts of changes
when a widely used deployment moves. Start without an idle peer cache
or cluster-wide readiness barrier. Before adding either, measure peer
additions and removals, route writes, time to first successful connection
and disruption to unrelated traffic during a busy rollout.
