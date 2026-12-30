# OpenDeploy documentation

Start with [system design](../user-docs/src/routes/design/introduction/+page.svelte).
The user docs own the design and operator instructions. Links below open
the article source. To read the rendered articles and diagrams, [run the
site](../user-docs/README.md#commands) and open `/design/` followed by the
topic slug, for example `/design/networking/`.

## By topic

| Design | Operator guide or reference | Engineering supplement |
| --- | --- | --- |
| [System design](../user-docs/src/routes/design/introduction/+page.svelte) | [Getting started](../user-docs/src/routes/guides/getting-started/+page.svelte), [enrolment](../user-docs/src/routes/guides/enrol-a-node/+page.svelte) | [Rust implementation map](architecture.md), [interactive runtime diagram](engineering/rust-primary.html) |
| [Cluster state](../user-docs/src/routes/design/cluster-state/+page.svelte) | [Back up and restore](../user-docs/src/routes/guides/back-up-and-restore/+page.svelte), [system settings](../user-docs/src/routes/reference/system-settings/+page.svelte) | [Requests and subscriptions](engineering/api.md#subscriptions), [block log](engineering/block-log-appender.md), [encoded entity views](engineering/encoded-entity-views.md), [backup internals](engineering/primary-log-backup.md) |
| [Deployments](../user-docs/src/routes/design/deployments/+page.svelte) | [Deployment fields](../user-docs/src/routes/reference/deployment/+page.svelte), [configuration code](../user-docs/src/routes/design/configuration-code/+page.svelte) | [Machine reconciler](engineering/engine.md), [route withdrawal and draining](engineering/route-flips-and-instance-draining.md) |
| [Networking](../user-docs/src/routes/design/networking/+page.svelte) | [Network policy](../user-docs/src/routes/reference/network-policy/+page.svelte) | [Network implementation](engineering/networking.md), [planned workload features](engineering/networking.md#planned-workload-networking), [policy coverage](engineering/network-policy-e2e-coverage.md) |
| [Access control](../user-docs/src/routes/design/access-control/+page.svelte) | [Users and rules](../user-docs/src/routes/reference/user-and-access-rule/+page.svelte) | [Authentication guarantees](engineering/auth.md), [signed core replay](engineering/signed-core.md) |
| [Values and assets](../user-docs/src/routes/design/values-and-assets/+page.svelte) | [Secret](../user-docs/src/routes/reference/secret/+page.svelte), [config value](../user-docs/src/routes/reference/config-value/+page.svelte), [asset](../user-docs/src/routes/reference/asset/+page.svelte) | [Key custody](engineering/secrets.md), [asset transfer and recovery](engineering/primary-asset-content.md) |
| [Logging](../user-docs/src/routes/design/logging/+page.svelte) | [Node](../user-docs/src/routes/reference/node/+page.svelte) | [Worker storage and queries](../rust/crates/worker-logs/README.md), [log storage](engineering/log-storage.md), [metrics](engineering/metrics.md), [chunk archive](engineering/chunk-archive.md) |

## Shared references

- [Project Ubiquitous Language Definitions](ubiquitous-language.md) gives
  the meanings of terms shared across topics.
- The [state protocol specification](../spec/spec.md) (draft) defines
  how participants change, verify and exchange cluster state.
- The [system specification](../datamodel/README.md) owns the formal
  contracts. The [design principles](design-principles.md) explain recurring choices.
- Follow [coding style](engineering/coding-style.md), [reconciler logging
  conventions](engineering/logging.md) and [documentation conventions](documentation.md).
- [Go divergences](go-divergences.md) records compatibility, migration
  risks and the mapping from legacy RPCs to the target contract.
  A Go cluster moves to Rust in three steps.
  [Preparing a Go cluster](engineering/go-migration-preparation.md)
  covers Go v0.0.657, the one Go release of the move, which collects the
  founding key material.
  [The migration of a Go primary](engineering/go-primary-migration.md)
  covers the offline tool of the Rust bundle that turns the store of a
  stopped Go primary into the data directory of a Rust primary.
  [The worker migration of a Go node](engineering/go-worker-migration.md)
  covers what the Rust worker takes over from a Go worker.
- [Severity guidance](engineering/security-severity.md), the [security
  report](security-reviews/opendeploy-security-report.html) and its
  [evidence](security-reviews/evidence/findings.py) describe the reviewed code.
  The [custody review](security-reviews/secret-custody-independent-review.html)
  assesses the earlier proposal and the TDH2a alternative.
  The [audit of the Rust implementation](security-reviews/rust-audit-2026-12-18/report.html)
  holds the findings of the review of v0.0.666.

## Rust implementation

- [Node roles](../rust/crates/node/README.md), [self-hosted build](../rust/crates/primary/README.md),
  [worker](../rust/crates/worker/README.md), [VM suite](../testing-vms-rust/README.md)
  and [end-to-end tests](../testing-vms-rust/e2e/README.md)
- [Browser](../frontend-rust/README.md), [client](../rust/crates/client/README.md),
  [secret custody and trust boundary](../rust/crates/custody/README.md),
  [protocol](../rust/crates/protocol/README.md), [edge](../rust/crates/edge/README.md),
  [agent pages](../rust/crates/agent-pages/README.md),
  [history rewrite](../rust/crates/history-rewrite/README.md),
  [connection ownership](engineering/primary-networking.md) and [exchange lifetimes](engineering/primary-protocol.md)
- [Runtime](../rust/crates/runtime/README.md), [application](../rust/crates/application/README.md),
  [tenant engine](../rust/crates/engine/README.md), [control replay](../rust/crates/control/README.md)
  and [projections](../rust/crates/projection/README.md)
- [Storage and hashing](engineering/refining-the-engine.md),
  [validation and indexes](engineering/state-engine-iteration.md) and
  [page buffer](engineering/state-file-page-buffer.md)

## Open work

The [documentation review](future-work/documentation-review.md) identifies
where the agreed design, specification and Rust implementation differ.
The [System Specification proposal](future-work/system-specification.md)
outlines how to publish the shared rules alongside the data model.

Check [Rust implementation gaps](future-work/rust-primary-remaining-work.md)
and [deferred decisions](future-work/areas-of-work.md) before relying on a
planned feature. [Product questions](future-work/product-questions.md) and [naming options](rename-options.md)
record ideas for review.

| Area | Proposals and investigations |
| --- | --- |
| Spaces and distribution | [Spaces, subscriptions and independent verification](future-work/spaces-and-scoped-subscriptions.md) |
| Control | [Control, authority and key custody](future-work/control-and-custody.md) |
| Verification | [Field inventory and disclosure rationale](future-work/entity-redaction-report.html), [Entity partitions and write acceptance](future-work/entity-partitions-and-write-acceptance.md), [signed writes and independent verification](future-work/signed-writes-and-verification.md), [verifier inputs by entity](future-work/redacted-verification-inputs.md) |
| Storage | [Event log](future-work/event-log-storage.md), [state verification and protocol versions](future-work/write-log-state-hash-and-protocol-version.md), [failover](future-work/primary-replication-and-acceptance-rule.md), [asset deletion and accounting](future-work/asset-content-deletion-and-bucket-usage.md) |
| Scale | [Resource limits and backpressure](future-work/runtime-resource-limits.md), [scoped views](future-work/entity-state-trees.md), [node projections](future-work/node-projection-tree.md), [small chunks](future-work/state-file-small-chunks.md), [simulator and benchmarks](future-work/cluster-simulator.md), [view measurements and patch storage](future-work/encoded-entity-views.md), [sprint brief: mutation cap and view-based ingress](future-work/view-based-ingress-and-mutation-cap.md) |
| Secret custody | [Key design](future-work/key-design.md), [Independent custody and signed releases](future-work/secret-keys-shares-and-guard.md), [TDH2a diagram](future-work/secret-key-structure.html), [leader identity and root recovery](future-work/leader-identity-and-root-recovery.md) |
| Identity | [User keys, sessions, invites and recovery](future-work/user-invite-links.md), [service accounts](future-work/service-accounts.md), [workload certificates](future-work/workload-certificates.md) |
| Workloads | [Node software and profiles](future-work/node-software-and-profiles.md), [resources and GPUs](future-work/container-resources-and-gpu-plan.md), [image metadata](future-work/container-image-config-metadata.md) |
| Networking | [Devices on the virtual network](future-work/networking.md) |
