# Network policy E2E coverage

## Status

The [Rust VM suite](../../testing-vms-rust/README.md) contains the cases
below. These notes describe the assertions. A complete pass of the matrix
remains to be verified. See [network policy](../../user-docs/src/routes/design/networking/+page.svelte)
for the boundary under test.

Pieces:

| piece | what it is |
|---|---|
| `testexamples/netprobe` | one binary, both roles: staged HTTP/UDP/SSE probe, and a server on several TCP ports plus UDP with `/bulk` and `/sse`. Signals readiness so the server role can be rolled over. |
| `testing-vms-rust/e2e/helpers/netprobe.js` | the assertion vocabulary: `expectProbeAllowed`, `expectProbeDenied`, `expectProbeNotDenied`, stream-tick counting. |
| `cases/network-policy.js` | group A — same-node semantics. |
| `cases/network-policy-cross-node.js` | group B — cross-node and the primary. |
| `cases/network-policy-interactions.js` | group D — ingress, port forwarding, rollover, space move, established connections. |
| `cases/access-enforcement.js` | [outdated policy permissions scenario](#authorization). |
| `test-orchestrator/netpolicycheck.go` | group C — kernel-level checks, run on the second worker after the flows. |

## Why the oracle is staged

The suite's first three policy cases asserted `result=error` from a probe that
logged one line for every failure mode: NXDOMAIN, no route, refused, timeout,
TLS failure, 5xx. A regression that broke `.internal` resolution, or a server
that never started, would have kept the deny case green, and nothing proved the
same path worked when policy permitted it.

`netprobe` therefore resolves, dials and requests as separately reported
stages:

```text
netprobe probe=<label> stage=dns result=ok addr=fd… literal=false
netprobe probe=<label> stage=connect result=error err=timeout detail=…
netprobe probe=<label> result=ok status=200 bytes=…
```

A dropped packet is silent, so a policy denial can only ever look like a
connect timeout (a response timeout for UDP, which has no handshake).
`expectProbeDenied` requires fresh timeouts, no new successes in the same
window, **and** DNS still resolving — so it fails, rather than passes, when the
failure came from somewhere other than the boundary. Every denial is also
paired with a positive control on the same path: `netpol-peer` reaches the
server that `netpol-probe` cannot, and `netpol-remote-peer` reaches it across
the node tunnel that `netpol-remote` cannot.

Connections are never reused, so a policy change is observable on the next
probe interval without restarting a workload — which is the property the allow
and revoke cases assert.

## Addressing across nodes

See [projection scope and DNS](networking.md#projection-scope-and-dns).
A caller can resolve a name because another workload shares its node.
A remote caller may have no catalogue entry before the policy exists.
Cross-space probes therefore use a literal address to isolate policy
enforcement from DNS. An [address reference](../../user-docs/src/routes/reference/deployment/+page.svelte)
cannot target a different non-global space.

The workload reports its own addresses, classified by the address
ABI — the stable inbound address `I` is the one whose placement and run slots
(the last 28 bits) are zero:

```text
netprobe address name=netpol-server inbound=fd… outbound=fd…
```

The cases read that line out of the server's output
(`readDeploymentOutputMatch`) and compose target URLs around it. The line
repeats on the 30s heartbeat so it is always inside a recent log window.

## Group A — same-node semantics

Space `e2e-netpol` on worker-2 holds `netpol-server` (tcp/8080, tcp/8081,
udp/9000) and `netpol-peer`; `netpol-probe` and `netpol-probe-b` sit in global
on the same node.

| case | proves |
|---|---|
| `network-policy-cross-space-denied` | the cross-space default deny, as fresh connect timeouts with no successes |
| `network-policy-dns-allowed-cross-space` | DNS crosses the boundary while the payload does not — asserted from the same probe, so it cannot be satisfied by two different deployments |
| `network-policy-same-space-allowed` | the same-space default (positive control for the denial), and that a global-space destination accepts a source from another space |
| `network-policy-egress-open` | the boundary is destination-side: IPv4 egress out of an isolated space still works |
| `network-policy-allow-applied` | an override takes effect with neither workload restarted, and shows on the deployment inspector's derived view |
| `network-policy-port-scoped` | the allow is a port and protocol match, not a blanket accept: tcp/8081 and udp/9000 stay denied |
| `network-policy-port-range-widened` | a policy update reaches the node (the fold applies an update to the `rules` leaves of the projection tree, as it does a create and a delete) and `PortEnd` compiles |
| `network-policy-protocol-scoped` | a udp-only rule opens UDP and closes both TCP ports |
| `network-policy-source-deployment-scoped` | a deployment source compiles to that deployment's prefix: a second global-space probe stays denied |
| `network-policy-space-destination` | a space destination opens every deployment in it |
| `network-policy-revoked` | revoking restores the deny for fresh connections and clears the derived view, leaving the same-space default untouched |
| `network-policy-named-deployment-kept` | the delete of a deployment that a rule names is refused for the law that the reference exists, so no rule is left anchored to nothing; the deployment is deleted once the rule is |
| `network-policy-same-space-rejected` | a rule redundant with the same-space default is rejected on write |

## Group B — cross-node and the primary

Policy binds to delivery into a local attachment, so a packet crossing a tunnel
is evaluated once, on the destination node, after decapsulation.

| case | proves |
|---|---|
| `network-policy-cross-node-same-space-allowed` | the cross-node path works with no policy (control for the whole group) |
| `network-policy-cross-node-denied` | the cross-space deny is identical across nodes |
| `network-policy-cross-node-allowed` | rules ride the `rules` leaves of the receiving node's projection and are applied by that node |
| `network-policy-cross-node-pmtu` | a 2MB response completes through the tunnel: the ICMPv6 packet-too-big path survives as related traffic. Asserted on the exact byte count, because a lost one stalls rather than errors |
| `network-policy-primary-node-enforced` | the worker colocated with the primary enforces the same destination policy |
| `network-policy-cross-node-revoked` | revoking re-denies on both the remote worker and the primary |

## Group C — kernel checks (orchestrator)

`netpolicycheck.go` runs on worker-2 after the flows. The Playwright container
cannot read nftables counters, enter a workload netns, or restart an agent —
and the last two checks deliberately break kernel state, which no later flow
could tolerate. Workload ids reach it through `test-results/netpolicy.env`,
written by `network-policy-kernel-check-state`: the checks address workloads
the way the kernel does (netns named by the container id,
`opendeploy-<id>-<version>-<instance>-<run>`, veth `od<id>s<slot>`) and cannot authenticate to the API.

| check | proves |
|---|---|
| `spoofed-source-dropped` | anti-spoofing, the root of trust for every address rule. An unassigned address in the peer's **own** `/64` is spoofed, so destination policy would accept it and only the `(veth, source)` pair check can drop it; the drop counter must advance |
| `v4-container-to-container-dropped` | the machine-local IPv4 path stays egress-only — without this, container-to-container v4 would bypass the logical boundary entirely |
| `drop-counters-attributable` | the denied probe's traffic lands on the destination deployment's own counted drop, turning "it failed" into "the boundary dropped it" |
| `skeleton-and-elements-present` | the static forward program persists with its counters (a skeleton rebuilt per reconcile would have reset them) and every attachment is in `managed`, `src_ok` and `dst_dispatch` |
| `netaudit-reports-divergence` | flushing a `wl_dst` chain is reported as divergence naming the missing filter rules, and is **not** silently repaired |
| `agent-restart-rederives-filter` | filter state is re-derived from recovered attachments after a restart, traffic recovers, and netaudit returns to in-sync. This is also what repairs the chain the previous check flushed |

The netaudit check reports itself inconclusive rather than failing if an
unrelated reconcile rebuilds the chain before the audit tick lands.

## Group D — interactions

| case | proves |
|---|---|
| `network-policy-port-forward-external-open` | externally DNATed traffic reaches a workload in a non-global space: non-cluster sources fall through the cluster-prefix drop |
| `network-policy-ingress-into-isolated-space` | the netproxy dials a backend across a space boundary — the only end-to-end exercise of the system-space default, which every other ingress case masks by living in global |
| `network-policy-rollover-continuity` | an allowed peer sees no denial across a promotion, where old and candidate attachments share `I` and the destination chain is shared per deployment |
| `network-policy-follows-space-move` | a move of the source deployment to another space rewrites a deployment-anchored rule to the clone in the same write: the rule keeps its id, its row is not dangling, and it allows the clone once the clone is started |
| `network-policy-established-survives-revoke` | enforcement is stateful: after a revoke, an established SSE stream keeps ticking while fresh connections time out |

The space-move case stops the source first, because only a stopped deployment
moves, and starts the clone afterwards, because a clone starts stopped. The
clone is a new deployment with its own id, addresses, DNS name and output, so
the successes it asserts are the clone's. The claim under test is that the rule
names the clone, not that nothing drops.

## Authorization

The [VM case](../../testing-vms-rust/e2e/cases/access-enforcement.js)
`access-restricted-network-policy-consent` still expects visibility through
either peer and deletion by the destination space administrator. Those
expectations conflict with the [policy access law](../../datamodel/entities/core/network_policy.dm).
Exclude this case from claims about coverage until it exercises cluster
permissions.

The [Rust permission test](../../rust/crates/engine/src/integration/permissions.rs)
`network_policies_are_held_for_the_cluster_with_view_and_manage` checks
creation and editing with separate grants. A replacement VM case should
compare the [viewer](../../rust/crates/projection/src/viewer.rs) and
[write checks](../../rust/crates/engine/src/permissions/writes.rs) for
a space administrator and for users with view alone, manage alone and
both. Include deletion and a grant revoked while the page is open.

## Not covered

- **Deny rules** — the action enum defines `ALLOW` only; nothing to observe end-to-end.
- **Mixed-version policy behaviour** — the "older" release the harness installs
  is built from the same tree, so it reads the `rules` leaves of its projection
  like any other agent. A worker of another cluster protocol is refused at
  connect; a test of two releases on one protocol needs a pinned real release
  and belongs with the upgrade-compat work.
- **Stale-projection enforcement during a primary outage** — the stored pruned
  tree must keep enforcing while a new rule does not take effect until reconnect. It needs a
  primary-down window mid-flow, which the harness currently structures around
  backup/restore only.
- [Device grants](../future-work/networking.md) and workload egress restrictions remain open.
