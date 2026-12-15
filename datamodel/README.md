# OpenDeploy system specification

The `.dm` files use the E2E specification DSL. They describe the intended
system precisely enough for people and AI assistants to design changes
and audit implementations against the same contract. Start at
[model.root](model.root) for namespaces and imports.

Handwritten implementations are fully supported. Whether E2E will ever
provide partial or full code generation is undecided. Today OpenDeploy
uses some project-specific tools, including [law tables](laws_generate.sh)
and [Rust operation unions and IDs](../rust/crates/datamodel/generate_operations.py).
The [current Go API](../docs/engineering/api.md) also uses protobuf and
cleanproto. Those are implementation choices.

## Reading choices

In [authz.dm](entities/core/authz.dm), `effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }` selects a payload. The longer `kind` union puts each alternative on its own line. A short enum such as `enum NetworkingMode { Virtual@1 | Host@2 }` selects a case by number.

In [deployment.dm](entities/core/deployment.dm), `env_vars` is a map with a separate `oneof` choice per key. In `type AddressEnv@C17 { … }@5`, `@C17` identifies the declaration in the module and `@5` selects it in this union. In E2E view mode, expanding a reference reveals its declaration tag and body. The alternative tag follows the complete payload.

Use an E2E build with `oneof` support. Run `e2e fmt --write <path>` to convert older declarations and `e2e check datamodel` to validate the workspace.

## What must survive

[Minimum materialised state](materialised/min_materialised_state.dm) specifies
which information must exist at a block so that the holder can recompute
each stream's state root from scratch. Retention rules determine which
versions remain and which independent facts must survive their removal.
The [hash scheme](../docs/future-work/refining-the-engine.md#the-hash-of-the-minimum-materialised-state)
specifies how to combine the inputs. An implementation may arrange them
however it likes.

[MatDB records](storage/state_content.dm) describe one physical encoding.
[Projection definitions](projections/) describe paths and replaceable
leaves for viewers and nodes. The engine can discard its indexes and the
runtime can discard its forests and reconstruct them from retained facts.
A scoped snapshot cannot stand in for a recovery checkpoint.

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
  The [registry](wire/operation_ids.dm) assigns partitions. Rust assigns
  the individual internal and system IDs.
- **Evidence.** Cite the model version, declaration or law, implementation
  path and tests. Distinguish divergence from an open design question and
  from a requirement that still lacks evidence. The model can describe a
  target that an older API does not yet implement.

## Reviewing protocols

The [client](protocols/client/) and [cluster](protocols/cluster/) files
are the draft external contracts. Files in one module can add operations
to the same protocol. [Common payloads](protocols/common.dm) and the
existing wire and entity types are shared across operations.
The [primary protocol review](../docs/future-work/primary-protocol.md)
maps each Go RPC to its proposed replacement or HTTP resource.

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
using [transient IDs](../docs/future-work/primary-protocol.md#exchange-and-request-lifetimes)
outside the graph. An external handler can make private calls. It cannot
invoke another external operation as a step.
Each private write carries its own operation ID into the log. Timestamps are Unix
milliseconds unless a payload says otherwise. The graph constrains
message order. Each operation specifies its own durable effects. An
interruption can discard the conversation while leaving writes intact.

`e2e laws datamodel` reports law identities and read sets. These commands
check the model. Auditing implementation behaviour still requires evidence
from code and tests. In a sibling checkout of `e2edesign`, consult
`docs/domain_model.md`, `docs/language.md`, `docs/exchanges.md`,
`docs/laws.md` and `docs/encoding.md` for the specification rules.
