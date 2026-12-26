# Design principles

These principles guide design choices in OpenDeploy. They summarise
recurring decisions in the [system design](../user-docs/src/routes/design/introduction/+page.svelte) and
[system specification](../datamodel/README.md). The linked contracts
give the requirements for each case. [Coding style](engineering/coding-style.md)
covers how to express a design in code.

## Specify what must survive

State which information a participant needs and what it must be able to
reconstruct. This lets a storage engine change its layout without changing
the meaning of a block.

For a proposed storage change, ask whether two implementations that retain
the same facts will recover the same state roots. When [pruning](future-work/areas-of-work.md#pruning-and-retention)
is introduced, include the case where the last version of a type has
been pruned.
See [minimum materialised state](ubiquitous-language.md#minimum-materialised-state).

## Make derived state rebuildable

Identify the inputs to every index and projection. A fresh build and an
incremental update at the same committed block should agree. This gives
us a way to test changes to either path.

For example, removing a [grant](../user-docs/src/routes/design/access-control/+page.svelte) can change a viewer's projection without
changing the deployment it used to see. Compare the updated view with a
fresh snapshot for that viewer. A worker may still need a durable local
copy of its [inputs while disconnected](../rust/crates/worker/README.md#application-and-recovery).

## Keep changes that must agree in one write

Choose the boundary of a write by asking which intermediate states
would violate the model. Check the proposed result together and expose
the whole change on publication. A crash or a lost reply must leave a
recoverable outcome.

A [move between spaces](../datamodel/protocols/client/writes.dm) creates
the destination, updates references and removes the source together.
An exchange may also involve external effects. An [asset upload](engineering/primary-asset-content.md)
can leave stored bytes even if registration fails. Give those bytes an
explicit owner and recovery path.

## Make authority explicit

Establish the author at the authentication boundary. Express permission
decisions in the access model so that an administrator can understand
what a grant allows and a reviewer can trace each action to a law.

When adding a way to reach a resource, check the operation, its receipt
and subsequent updates. A client that loses permission must also lose
the affected paths in its [subscription](../datamodel/protocols/client/state.dm).

Keep permission to request an action separate from the material needed
to carry it out. A [secret grant](../datamodel/entities/core/secret.dm)
can change without redistributing keys. A [custody entitlement](../datamodel/control/policy.dm)
can change without giving the holder permission to request a reveal.

Keep the authority of the cluster apart from the state it governs. The
[control sequence](ubiquitous-language.md#control) records who leads,
who may hold a key and who may change either, so a participant can check
a request against it without reading any other write. An assignment to
a role, a permission to change control and an entitlement to hold a key
are separate records. Giving one gives none of the others.

Derive what follows from a decision. The leader writes the operational
effects of a control decision in the same write, and a full verifier
derives them again and compares. The [key reconciler](ubiquitous-language.md#secret-custody)
computes the keys each holder should have from committed state at each
run and stores no result. No second statement of authority exists to
keep in step.

## Coordinate through cluster state and reconcile locally

Record decisions that other nodes depend on in cluster state. Give each
worker the desired state it needs to act locally. Report observations
separately so that an assignment and its outcome can differ while work
is in progress.

For example, publishing a [route withdrawal](../user-docs/src/routes/design/networking/+page.svelte) tells a worker what to do.
The [drain decision](engineering/route-flips-and-instance-draining.md)
needs evidence that the relevant workers applied it. Delivery alone
cannot establish that.

## Keep running workloads independent of the primary

Keep the primary out of the workload traffic path. Design for a worker
that temporarily loses contact while serving its current assignment.
Identify which actions remain safe with the last known inputs and
which must wait for fresh authority or data.

The [worker recovery rules](../rust/crates/worker/README.md#application-and-recovery)
illustrate the distinction. A stored snapshot can support local recovery,
while volume sweeping and new ACME orders wait for a live snapshot.

## Make requirements checkable across implementations

Give a rule a single home where its inputs, effect and refusal can be
examined. Use a [law](ubiquitous-language.md#laws) for a constraint on
state or access and a protocol graph for message order. Document
assumptions outside the model at the boundary that establishes them.

For a new operation, trace one success and one refusal through each
implementation. Check the resulting state and what each peer can observe.
The [specification review guide](../datamodel/README.md#what-to-check)
describes the evidence to collect.
