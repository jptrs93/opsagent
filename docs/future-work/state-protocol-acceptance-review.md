# State protocol acceptance review

29 December 2026 · Development build

Nine of the twelve [acceptance scenarios](state-protocol-refactor.md#acceptance-scenarios)
have executable evidence for the required behaviour. Three remain
partial. The largest gap is recovery after a handover that supersedes
operational writes. The tests use several fixtures. No run exercised
every participant against the same changing history.

## Findings in priority order

### 1. A divergent standby stops at the rebuild boundary

The [leader checks the standby cursor](../../rust/crates/runtime/src/engine_thread.rs)
and returns `Rebase` on a mismatch. The [replication client](../../rust/crates/runtime/src/replication.rs)
and [worker store](../../rust/crates/worker/src/store.rs) stop when the
standby has a conflicting durable log. The [handover procedure](../../rust/crates/node/README.md)
also tells the operator to stop on divergence. The
[specification](../../spec/index.html#resumption-and-live-updates)
describes what a completed rebuild must establish.

Keep the explicit rebuild decision. Document and exercise the supported
path from refusal to a usable standby. Preserve its accepted control
prefix, verify the replacement history, restore the required material
and show that the standby can follow and later take over. A successful
restart on an unchanged history does not exercise this case.

The [worker tests](../../rust/crates/worker/src/tests.rs) cover a reused
instance ID, two missed handovers and a return from watermark 11 to 9.
Even an unchanged observation is queued as version 10. The
[client](../../frontend-rust/src/state/deployments.js) reconnects and
receives a snapshot. The missing test loses a receipt on the abandoned
branch and demonstrates that the client checks the replacement target
before retrying. The existing [duplicate request test](../../rust/crates/engine/src/integration/permissions.rs)
stays on one branch.

### 2. Promotion and external routing have separate evidence

The [installed standby test](../../rust/crates/node/tests/self_hosted.rs)
does promote a principal without a worker record. The replacement
listens at the same local address. The [connector test](../../rust/crates/worker/src/connector.rs)
checks that a known standby needs evidence of promotion. The
[routing test](../../rust/crates/application/src/pki.rs) checks the
cluster name used for routing. None of those changes a live external
route between two listening addresses.

Exercise the same promotion twice. First let a worker try the direct
addresses. Then switch a stable TCP endpoint between the two principals
while keeping the worker configuration unchanged. Check the identity
and control head the worker accepts and the block where delivery resumes.

### 3. Placement and route changes need a live traffic test

The [projection test](../../rust/crates/projection/src/tests.rs)
terminates one destination and starts another. The [Go test](../../rust/reconciler/lib/network/placement_test.go)
keeps a draining placement through a route change using supplied peer
lists. Together these check the derived records and the requested
WireGuard changes. An established connection has yet to traverse the
whole transition in a test.

Run two source versions on one host with different declarations. Move
the destination while the old placement drains. Check return traffic
on the old path, new traffic to the serving placement and continued
traffic to an unrelated peer. Withdraw the destination policy without
writing the source deployment. Check new connections from each version
and route removal after drain. Existing tracked flows may finish.

## Scenario results

**Covered** means the required behaviour was observed in executable
checks at the relevant layers. **Partial** means a required transition
still lacks evidence. The numbers follow the original table.

| # | Exercise | Result | Evidence |
| --- | --- | --- | --- |
| 1 | Two approvals on one predecessor | Covered | [Signed grant tests](../../rust/crates/engine/src/integration/authority.rs) reject a second edit of a different grant in the same set. An A-only approval survives an intervening B change. |
| 2 | Stale B in a write changing C, A and B | Covered | [Leader admission](../../rust/crates/engine/src/integration/authority/decisions.rs) leaves no pending write and preserves all heads. Fresh approval receives cluster grant 3 at version 1 and both space grants at version 2. The redacted verifier agrees on all three heads. |
| 3 | Fields that advance authority | Covered | [Materialisation](../../rust/crates/engine/src/integration/permissions.rs) excludes a rename, worker architecture report and deployment edit. Permanent credential revocation advances C once. [Two writes in one block](../../rust/crates/runtime/tests/runtime/authorisation.rs) disable and delete one grant, advancing its history twice. |
| 4 | Equal positions on different histories | Covered | [Two signed histories](../../rust/crates/engine/src/integration/authority.rs) converge on identical facts and sequence numbers. An approval still applies only to its own predecessor. The [scoped reader](../../rust/crates/runtime/tests/runtime/authorisation.rs) refuses a missing removal and a substituted scope. |
| 5 | Recovery appointment and workload edit | Covered | [Permission tests](../../rust/crates/engine/src/integration/permissions.rs) reject a combined appointment and deployment stop. A separately accepted appointment permits that exact edit in a later write. |
| 6 | Promotion without worker enrolment | Partial | [Promotion](../../rust/crates/runtime/tests/runtime/handover.rs) leaves the node register empty. [Boundary tests](../../rust/crates/engine/src/integration/control.rs) check the parent and single-write block. Live external rerouting remains open. |
| 7 | Superseded deployment, receipt and reports | Partial | [Worker recovery](../../rust/crates/worker/src/tests.rs) covers control continuity, replay reset and watermarks. A divergent Full replica, client retry and running workload still need a common handover exercise. |
| 8 | Custody removal and skipped rotations | Covered | [Retired pairs and stale requests](../../rust/crates/engine/src/integration/custody.rs), [rewrap across two rotations](../../rust/crates/engine/src/integration/recovery.rs) and [assisted recovery](../../rust/crates/runtime/tests/runtime/root_custody.rs) cover Standard and TDH2a where applicable. |
| 9 | Release across withdrawal | Covered | The [holder checks](../../rust/crates/engine/src/verifier/authority/release.rs) refuse a request ahead of local history. An older request works while authorised and fails after withdrawal. The checks include a different control head, wrong pin and unrelated instance under both write trust modes. |
| 10 | Default space, domains and host features | Covered | A [prod administrator](../../rust/crates/engine/src/integration/permissions.rs) needs permission on a default-space secret. Tests reject [overlapping allocations](../../rust/crates/engine/src/integration.rs) and [mounts on ineligible workers](../../rust/crates/engine/src/integration/laws.rs). The [viewer](../../rust/crates/runtime/tests/runtime.rs) loses unchanged paths when access ends. |
| 11 | Reassignment and withdrawal during rollout | Partial | [Pinned declarations and live policy](../../rust/crates/projection/src/node/topology/network.rs) drive per-instance paths. [Filter](../../rust/reconciler/lib/network/filter_test.go) and peer tests cover the intended updates. Live packet behaviour remains unverified. |
| 12 | Checkpoint and suffix versus replay | Covered | The [recovery test](../../rust/crates/engine/src/integration/appender.rs) reopens at block 2 and applies block 3. It agrees with genesis replay on both heads, scoped histories, duplicate handling on either side of the checkpoint, the next ID and the entire next block. The host verification callback sees blocks 2–3 during recovery and 1–3 during replay. Separate tests reject divergent anchors and exercise the seven-day request window. |

## What readers establish

All four modes verify control. Their operational evidence differs.
The [mode selection](../../rust/crates/runtime/src/members.rs) and
[delivery rules](../../spec/index.html#history-modes) determine what each receives.

| Mode | Input and limit |
| --- | --- |
| Projection | A worker receives the supplied snapshot and deltas. It verifies the supplier's appointment and relies on the supplier for completeness. |
| Core | A standalone custodian follows redacted Core history. It checks release authority against that history and cannot establish that a newer tail has been withheld. |
| Entities | A worker or distributor also receives scoped full versions. It checks them against Core and derives its view. It still receives redacted history beyond its own spaces. |
| Full | A standby receives both partitions and can replay the log. Reconstructing state at a trusted checkpoint alone cannot establish the validity of earlier writes. |

The [filtered authorisation cursor](../../rust/crates/projection/src/authorisation.rs)
is an in-process test of complete fact sets at a trusted head. It
skips 100 writes in an unrelated space. That observation says nothing
about the bandwidth of a deployed `Entities` subscriber.

## Verification

The review added five Rust tests and extended five existing tests.
Production behaviour and the protocol remain unchanged.

| Check | Result |
| --- | --- |
| Rust workspace with all features | 1,047 passed, 24 ignored. The engine suite passed again after adding the checkpoint callback assertions. |
| Native self-hosted scenarios | All eight passed, including distributor failover, standalone custody and recovery in both suites. |
| Browser | 475 frontend tests passed. Signed Chromium passed the concurrent grant edit and fresh approval flow. The self-hosted Chromium flows passed with Standard and TDH2a. |
| Reconciler | Host Go tests passed on macOS arm64. The Linux arm64 network test binary cross-compiled. |
| Model and specification | Bunait validation passed. The specification checks matched 869 laws and 21 permission families. |

The Docker daemon was unavailable and the existing Lima guests were
stopped. The review did not run the privileged Linux or multi-VM suites.
