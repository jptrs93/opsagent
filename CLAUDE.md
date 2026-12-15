# CLAUDE

A deployment management tool with a Go backend and VanJS frontend.

## Project structure

```
api-contract/        Protobuf API schema and code generation.
backend/             Go HTTP server, handlers, auth, engine, and storage.
frontend/            VanJS + Vite SPA.
docs/                Project documentation.
```

Backend import tiers, top to bottom (a package only imports packages below it):

```
app/primary                      wiring (run.go, runtime.go)
app/primary/{webuihandler,clusterhandler,nodepublisher}
                                 the callers of the Engine: the route policy, the admission of a settings write (what reads beside the state), what follows a write, wire errors
app/primary/domain/{deployments,instances,nodes,spacedomainpolicies,assets,secrets,values,grants,viewscope,users,agentsessions,serviceaccounts,systemconfig,pki,acmeissue,acmeattempts,chunks,nixstores}
                                 primary domain logic: functions over *state.Engine / *pq.Queries; grants = the access service of a handler
storage/primarydb/{state,pq}
                                 state = the Engine (Submit and the pathway of each operation group, with the entity and global laws and the permissions of the author; the queue of write operations, a block as entity rows + write log append), write mutex, the scheduler, pubsub; pq = SQL only
storage, storage/secondarydb/*, storage/sqlitedb, storage/logdb
lib/*                            shared by primary and secondary; never imports app/* or a concrete store
                                 lib/laws = the law indexes, the refusals and the instance laws (Change); lib/{authz,deployrules,netpolicy,clustersettings,nodeaccess} = rules as functions of what they are given
apigen, util, ainit              apigen = the entities, the identity of each law, the value laws (CheckValue), the references of an entity and the typed errors of a refused write
```

`app/secondary` imports only `lib/*`, `storage`, and `storage/secondarydb/*`.

## Documentation index

Each entry names the concern of a file. The detail is in the file.

Engineering (the built system):

- [docs/documentation.md](docs/documentation.md) — How the documentation is organised.
- [docs/engineering/coding-style.md](docs/engineering/coding-style.md) — Follow these conventions for application states, errors, validation, public fields, types and assertions when writing or reviewing code across the repository.
- [docs/engineering/api.md](docs/engineering/api.md) — The HTTP API and the store behind it: code generation and handler flow, the browser event stream and the state trees with scope by permission, the one write (`POST /v1/write`) with its operation groups, numbered rules, refusal classes and the four levels of a law, the write contract of `state.Engine` (`Submit`, `QueueOperation`, authors, blocks, the scheduler in a block), the write log and the entity tables, storage formats, node enrolment, node profiles and software, the resources of a container, space moves, and the cluster transport with the status reports of a node. Consult when making API changes or touching the store write path.
- [docs/engineering/auth.md](docs/engineering/auth.md) — Authentication and access control: passwords and passkeys, user status, invites, approval and recovery, the root key, sessions, grants and grant templates, link keys, agent sessions, service accounts and instance sessions, and the accepted positions (AP-1 to AP-4) that a security review cites.
- [docs/engineering/security-severity.md](docs/engineering/security-severity.md) — How a security audit rates a finding, and the terms of a report (cross-space, team, tenant). Methodology version 4: a default of an administrator's policy is a product decision, a tenant is an organisation with a cluster of its own, and the report holds the current state alone.
- [docs/security-reviews/opendeploy-security-report.html](docs/security-reviews/opendeploy-security-report.html) — The security report: the open findings of the current code (`SEC-nn`), the accepted positions and the assumptions of an assessment. One page, built from `docs/security-reviews/evidence/findings.py`. A fix of a finding removes it from that file in the same change.
- [docs/engineering/assets.md](docs/engineering/assets.md) — Versioned file assets: content storage by key, the upload and the write of an asset, placement, the sweep, backup and retention, and container mounts.
- [docs/engineering/frontend.md](docs/engineering/frontend.md) — Frontend architecture, rendering, state and styling: the follower of the state trees (`state/tree.js`), the one write as the pages use it (`state/write.js`), each page and its helpers in `lib/`, the deployment editor, and themes.
- [docs/engineering/logging.md](docs/engineering/logging.md) — Logging conventions. Follow when writing any backend log line.
- [docs/engineering/log-storage.md](docs/engineering/log-storage.md) — Node-local log storage: the WAL, the typed shredder, commits and roll-ups into parquet, the catalog, maintenance, the query engine, and the settled design decisions.
- [docs/engineering/engine.md](docs/engineering/engine.md) — What a node runs: the deployment operator, preparers, the container runner, the software of a node, node profiles, the status of a node, volumes, container resources (the cgroup tree, the OOM order, GPUs through CDI), the session socket of an instance, and the agent's host privileges.
- [docs/engineering/networking.md](docs/engineering/networking.md) — The built networking layer: addressing, netns and WireGuard routing, nftables, netproxy DNS, the node projection tree, rollover route flips, the proxy of a node, space domain policies, and ACME certificates.
- [docs/engineering/secrets.md](docs/engineering/secrets.md) — The encrypted versioned secrets store: the key hierarchy with the root key as an entity, the machine-key boundary, internal secrets in space 0, and the write groups of a secret.
- [docs/engineering/metrics.md](docs/engineering/metrics.md) — Container and node metrics (`lib/metrics`): the sampler over cgroup v2, node-local storage and compaction, and the query endpoints.
- [docs/engineering/backup.md](docs/engineering/backup.md) — The backup of the primary as its write log: block files in a bucket, the replicator, and the restore with `install primary --restore-blocks`.
- [docs/engineering/chunk-archive.md](docs/engineering/chunk-archive.md) — Chunk records and the archive of sealed log and metrics files to a bucket.
- [docs/engineering/network-policy-e2e-coverage.md](docs/engineering/network-policy-e2e-coverage.md) — What the e2e suite covers of the network policy boundary.

Product:

- [docs/product/deployments.md](docs/product/deployments.md) — Deployment config, lifecycle state and deploy workflow: sources, the container runtime and its resources, networking, instance target states, statuses and crash reasons, node access policies, and service accounts.
- [docs/product/todo.md](docs/product/todo.md) — Product and engineering backlog.

Future work. Read the relevant note before changing its area. The state engine notes distinguish implementation, agreed design and open work. Other notes may also record the origin of each proposal.

- [docs/future-work/one-write-endpoint.md](docs/future-work/one-write-endpoint.md) — The one write and its operation groups: the decisions behind each built group, the writers that stay queued operations, what is not built, and open points.
- [docs/future-work/refining-the-engine.md](docs/future-work/refining-the-engine.md) — The Rust tenant engine, the open block delta, one MatDB commit per accepted block, index contracts, compaction, state hashes, snapshots and delivery.
- [docs/future-work/primary-networking.md](docs/future-work/primary-networking.md) — Rust primary ownership, Tokio transport, application inboxes, transfer tickets, the worker listener over HTTP/2 with cluster mTLS, tenant hostnames (a subdomain per tenant under a wildcard certificate, the name table, passkey relying parties), host configuration with the settings a managed host fixes, and remaining integration work. See [the HTTP adapter](rust/crates/edge/README.md).
- [docs/future-work/route-flips-and-instance-draining.md](docs/future-work/route-flips-and-instance-draining.md) — When a draining instance of the Rust primary can stop: the serving entry a drain depends on, the drain tracker beside node publication with a wait set per drain, the report of a worker, the release at the head of the tenant's turn, and the forms not taken. Implemented in the Rust primary.
- [docs/future-work/areas-of-work.md](docs/future-work/areas-of-work.md) — The areas of work planned as sprints, with the base case that holds until each sprint and what is parked under it: pruning and retention (nothing is pruned until then), the settings with the host and the stores. Work that belongs to an area waits for its sprint.
- [docs/future-work/key-divergences-from-go.md](docs/future-work/key-divergences-from-go.md) — Where the Rust primary differs from Go by intent, as a short list: protocol, storage, model, nodes. The detail for each endpoint and the cutover checklist are in `primary-go-divergences.md`.
- [docs/future-work/rust-primary-remaining-work.md](docs/future-work/rust-primary-remaining-work.md) — What the Go implementation does and the Rust implementation does not do yet, as surveyed on 2026-12-15: what blocks a replacement, feature gaps, hardening, laws. A survey, not a design.
- [docs/future-work/cluster-simulator.md](docs/future-work/cluster-simulator.md) — Synthetic block logs for replay, configuration, workload calibration, historical benchmarks and planned live simulation.
- [docs/future-work/state-file-page-buffer.md](docs/future-work/state-file-page-buffer.md) — Format 5 page views, buffer ownership, write slots, allocation, commit, sync, recovery, reader lifetimes and plans for deferred data page writes.
- [docs/future-work/entity-state-trees.md](docs/future-work/entity-state-trees.md) — Core and reported state, write metadata, viewer scope, history descriptors and open projection questions.
- [docs/future-work/node-projection-tree.md](docs/future-work/node-projection-tree.md) — Unbuilt directions for the node projection tree and its scale. Consult before changing `lib/projection`, `nodepublisher` or the node projection messages.
- [docs/future-work/event-log-storage.md](docs/future-work/event-log-storage.md) — Block and stream design, the Go log, replication, derived state and planned integration with the Rust store.
- [docs/future-work/block-log-appender.md](docs/future-work/block-log-appender.md) — Planning the Rust block log appender: a group commit for many tenants, the crate and its interface to the engine, threads, and the order of the build. Ideas, not built.
- [docs/future-work/write-log-state-hash-and-protocol-version.md](docs/future-work/write-log-state-hash-and-protocol-version.md) — State commitments, snapshot verification, retention rules and proposed protocol version activation.
- [docs/future-work/primary-replication-and-acceptance-rule.md](docs/future-work/primary-replication-and-acceptance-rule.md) — The plan for a leader and a hot standby per shard with an elector. Not implemented.
- [docs/future-work/user-signed-mutations-and-two-key-secrets.md](docs/future-work/user-signed-mutations-and-two-key-secrets.md) — Reducing trust in the primary: signed writes, user and session keys, two-key secrets, verifier nodes, read and write sessions, key custody claims. Exploratory.
- [docs/future-work/node-core-and-reconciler-split.md](docs/future-work/node-core-and-reconciler-split.md) — A node as a core and a reconciler. The first step (two packages, the node contract) is built.
- [docs/future-work/node-writes-on-submit-plan.md](docs/future-work/node-writes-on-submit-plan.md) — What is left of the node writes (accept, reject, evict, the report of a node) moving to the one write.
- [docs/future-work/node-software-and-profiles.md](docs/future-work/node-software-and-profiles.md) — The software of a node, node profiles and the statuses of a node: decisions, the design and the plan as built, open points. Includes the rework of the profile on 2026-12-08 (groups of users and keys, a sudo section, a profile edited as code).
- [docs/future-work/service-accounts.md](docs/future-work/service-accounts.md) — What is left of service accounts: decisions, what is not built, open points.
- [docs/future-work/primary-node-identity-and-genesis.md](docs/future-work/primary-node-identity-and-genesis.md) — What is left of the primary's node identity and the genesis block.
- [docs/future-work/block-backup-to-bucket.md](docs/future-work/block-backup-to-bucket.md) — What is left of the write log backup: decisions, what is not built.
- [docs/future-work/state-page-and-admin-stream.md](docs/future-work/state-page-and-admin-stream.md) — The State page, streamed counts, scoped descriptors and open retention and scaling questions.
- [docs/future-work/container-resources-and-gpu-plan.md](docs/future-work/container-resources-and-gpu-plan.md) — CPU, memory and GPUs of a deployment. Steps 1 to 3 built on 2026-12-08, with what was checked and the choices not confirmed; step 4 (a training job on a GPU) not built.
- [docs/future-work/asset-content-deletion-and-bucket-usage.md](docs/future-work/asset-content-deletion-and-bucket-usage.md) — Deleting the bucket object of a deleted asset, and bucket usage. Not implemented.
- [docs/future-work/networking.md](docs/future-work/networking.md) — The networking design that is not built: scale, multi-node ingress, health and load balancing, acceleration.
- [docs/future-work/service-balancing-and-attachment-nat.md](docs/future-work/service-balancing-and-attachment-nat.md) — Agreed design for service virtual addresses, load balancing beyond DNS, and attachment NAT.
- [docs/future-work/kata-networking.md](docs/future-work/kata-networking.md) — Kata Containers and Cloud Hypervisor as a runtime, and its networking tradeoffs.
- [docs/future-work/container-image-config-metadata.md](docs/future-work/container-image-config-metadata.md) — Image-provided deployment metadata. Exploratory.
- [docs/future-work/udp-reply-source-address.md](docs/future-work/udp-reply-source-address.md) — Wildcard-bound UDP servers reply from the wrong source address: the workload-side fix and the undecided platform options.

## Workflow

- Make changes in this checkout, directly on top of the latest `main`. Do not use a git worktree or a feature branch for a change. An occasional exception is allowed.
- Commit on `main` locally. No pull request is needed.
- Do not push after a commit. Local commits are enough between releases. Push `main` when a release is made, or when asked.
- A release is a separate step: pushing a `v*` tag. A commit on `main` may be broken.

## Commands

- Backend primary server: `go run . primary` in `backend/` using an installer-initialized primary data directory.
- Frontend dev server: `pnpm install` then `pnpm run dev` in `frontend/`.
- Frontend build (embedded by Go): `go generate ./...` in `backend/`, or `pnpm run build` in `frontend/`.
- Proto codegen: `bash api-contract/proto_generate.sh` (requires `cleanproto`).

## Notes

- Installed/runtime data uses `/var/lib/opendeploy` plus sibling roots for assets, releases, volumes, containerd, and logs; tests use OS-appropriate app data directories.
- In VanJS components, return `''` for an empty node; do not return `null`.
- API services are defined one per file in `api-contract/*_service.proto` (`api_service.proto` = `ApiServer`, the public HTTP surface; `cluster_service.proto`; there is no enrollment service); models are split per entity into `api-contract/model/<entity>.proto` (data model shapes) and `api-contract/model_<entity>_operations.proto` (endpoint request/response shapes; an endpoint returning a clean data model shape directly uses the `model/<entity>.proto` definition). Go and JS models are generated by `cleanproto`.
- Binary protobuf encoding is used for all request/response bodies.
- Users sign in with their own username and password; passkeys are optional per user (registered from Users & access › You) and `auth.require_passkey` (installer `--require-passkey true`) turns password login off. A user joins by following an invite a cluster admin made (`/invite/<token>`, `i_` tokens) and is `UNAPPROVED_LOCKED` until a cluster admin approves it with its grants; a recovery link (`/recover/<token>`, `r_` tokens, 7 days) sets new credentials and leaves the user `RECOVERING_LOCKED` until an approval. Invite and recovery links set credentials, including any required passkey. Locked users cannot sign in or use a session. Approval enables a fresh sign-in. There is no master password and no root session: the root key, which the installer prints (`Root key: <key>`) and which opens the wrap of the cluster's unrevoked `RootKey` entity, creates or recovers a cluster admin from `/root-key` with the key in each request (`/v1/root/admins/*`), and the dashboard asks a cluster admin to rotate it until a user has rotated it, and to make one while the cluster has none. Self-managed Web UI TLS without a supplied bundle uses a locally generated CA (exported to `web-ca.crt` and served at `/v1/tls/ca.crt`).
- A worker joins by a node invite: a user creates one under Nodes › Enrollments, the installer takes its link (`opendeploy install secondary --cluster-addr host:9443 --invite '<link>'`, stored as `OPENDEPLOY_NODE_INVITE` in `/etc/opendeploy/env`), the machine asks on the Web UI listener and waits, and a user accepts or rejects it. There is no enrollment listener, no `--enrollment-listen` and no port 9444.
- Set `OPENDEPLOY_GITHUB_TOKEN` for private repo access.
- Primary cluster mTLS material is generated by the installer and stored as internal encrypted secrets; workers cache enrolled TLS files under `/var/lib/opendeploy/tls/`.
