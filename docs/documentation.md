# Documentation conventions

The [map](README.md) is the project index. Update it and incoming links
when adding, moving or retiring a topic.

## Where to make a change

| Question | Authoritative home |
| --- | --- |
| How does the system work? | [User docs](../user-docs/README.md). Design articles explain the system, guides give procedures and references explain settings and fields. |
| What does a shared term mean? | [Project Ubiquitous Language Definitions](ubiquitous-language.md) |
| Which rules span entities or participants, and which procedures must every implementation follow? | [Protocol specification](../spec/spec.md) (draft) |
| Which fields, laws, encodings, transitions and effects are required? | [System specification](../datamodel/README.md), including the prose requirements |
| What guides a design choice across topics? | [Design principles](design-principles.md) |
| Where is it implemented, and how can I test it? | [Implementation map](architecture.md), engineering notes and component READMEs |
| What must the implementation guarantee outside the model? | One engineering supplement, such as [authentication guarantees](engineering/auth.md#what-authentication-guarantees-to-the-access-laws) |
| How does the older implementation differ? | [Go divergences](go-divergences.md), including RPC mapping and migration |
| How should code be written? | [Coding style](engineering/coding-style.md) and [reconciler logging conventions](engineering/logging.md) |
| What did a security review find? | [Review method](engineering/security-severity.md) and [report evidence](security-reviews/evidence/) |

## One home for each rule

Link to the owning article or declaration. Explain only the consequences
for the local topic. For example, change the explanation of address
selection in [networking](../user-docs/src/routes/design/networking/+page.svelte).
The [engineering note](engineering/networking.md) points to where the
worker applies routes and how to check a failure. A change to the path
contract belongs in the [node projection](../datamodel/projections/node_projection_tree.dm).

## Current behaviour and target design

- Describe the agreed design. Mark anything the Rust system cannot yet
  do as **planned** beside the affected claim. Give the current limit
  where it changes how someone uses the system. Keep commands runnable.
- The machine reconciler used by the Rust worker belongs in current
  engineering notes. Keep comparisons with the old product in the Go register.
- Keep options and investigations in [future work](future-work/).
  When a decision settles, update the article or contract it affects.
  Keep useful rationale and open questions. Delete superseded plans and
  remove completed items from the [Rust gaps](future-work/rust-primary-remaining-work.md).
- Date measurements and reviews. Keep their scope clear.
- Check links and section anchors after a move. For site changes, follow
  the [site checks](../user-docs/README.md#commands).
