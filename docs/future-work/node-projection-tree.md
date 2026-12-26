# Scaling node projections

## The projection tree as a local concern

The [node projection](../../datamodel/projections/node_projection_tree.dm)
defines the paths delivered to a worker. The [projection crate](../../rust/crates/projection/README.md)
derives the forest locally. Its root does not participate in the
[block seal](../../datamodel/block/block.dm). A worker can apply a partial
view without holding enough history to verify the entire cluster.

The [current member exchange](../../rust/crates/runtime/README.md#node-subscriptions)
delivers a fresh projection after any required history replay. Benchmark
it against the same workload before adding a distribution tier.

## Distributors

A proposed [verifier](signed-writes-and-verification.md#verifier-nodes)
would verify core history and derive a view for each worker it serves.
A worker would read from a trusted distributor and submit writes to the
leader. A [distributor assignment](../../datamodel/control/policy.dm)
in the control state names the principal of a distributor, and the root
or a holder of `ManageDistributors` makes it. No node acts on the
assignment. The set of workers that a distributor serves is not
modelled. Each worker could verify the assignment from the control
sequence and trust the projection without deriving it independently.
The assignment confers no authority over leadership, CA rotation or
other workers.
Routing and endpoint discovery would remain separate.

This leaves open how to detect withholding, recover after a
distributor fails and revoke access on an active subscription.

## Scale

Measure the cost of finding recipients when a policy, deployment or
peer changes. A change shared by many workers can dominate encoding
and queue memory. Compare encoding each common subtree once with
building every frame separately. Include simultaneous reconnects,
a slow subscriber and a change that removes visibility.

## Memory at 100,000 nodes

The proposed workload has 30 instances per node, 300,000 deployments
and three spaces per node. Measure the Rust forest, indexes and queued
frames separately. Compare narrow and cluster-wide peer policies.
Use the [simulator](cluster-simulator.md) to record the distribution of
scope sizes alongside heap and update costs.

## Bodies behind handles

Consider storing one immutable body for repeated peer entries or
assignments, with a handle in each leaf. Measure lookup cost and how
long slow readers hold old bodies. Any local deduplication must preserve
the wire contract and access checks.

## Verification

Would subtree digests reduce reconnect traffic enough to justify keeping
them? Distinguish accidental local damage from a proof that a recipient
received every path it was owed. The latter also needs an authenticated
scope and a way to distinguish a quiet cluster from withheld updates.
