# Networking

Design for the parts of the built-in networking layer that are not built:
service addresses and load balancing beyond DNS, fast failure and endpoint
selection, multi-node ingress, multi-instance upgrades, the rollover barrier
at scale, dataplane acceleration, flow observability, and the transport and
topology items. What is built is described in
[networking.md](../engineering/networking.md): per-workload addressing,
netns/veth attachments, the WireGuard mesh between nodes, the projection tree
each node receives pruned to its reachable set, cluster-wide DNS, node-local
ingress with TLS passthrough and HTTPS termination, certificates ordered by
nodes, and the network policy boundary.

## Goals and principles

- Batteries included: one built-in network implementation, no plugin ecosystem. All components ship in the opendeploy binary; per machine there is the agent plus one netproxy system deployment.
- The primary is control plane only. It computes and distributes networking state; it is never on the datapath. A primary outage degrades to "no topology changes", never "traffic stops".
- No NAT-based service translation as the universal east-west path (no kube-proxy equivalent). Workload logical addresses are stable and identity-bound.
- Addresses are derived, not allocated. There is no IPAM state, allocator, or reuse policy.
- One logical workload network. Every space is a durable tenant/security domain with its own logical prefix, not a separate host-level virtual network.
- Configuration lives on the deployment config (a `networking` section edited in a side panel).
- Boring, debuggable dataplane first (netlink, WireGuard, nftables, inspectable with `ip`, `wg` and `nft`). eBPF is a later optimization, never a prerequisite.

The scalability target is parity with Kubernetes: clusters of thousands of
nodes. Each node already receives only its reachable set. The full mesh of
WireGuard peers within that set does not reach the target, and a lower
ceiling is accepted in the medium term. Reaching the target requires a
flow-based tunnel or bounded-degree routing design, without changing logical
workload addresses.

Scalability depends on cluster layout, and this is deliberate.
With spaces partitioned onto dedicated nodes, a change in a space fans
out to that space's nodes and each node's projection is the size of that
space.
Cross-space policies, space-wide rather than deployment-scoped peers, a
hub space many spaces talk to, `any_node()` ingress, and anything placed
in the global space are escape hatches with a fan-out cost proportional
to the reach they grant. The global space is kept as the one implicit
broadcast set.

## Open items of the built layer

- The service virtual address layout is decided (the deployment `/88` with
  the reserved top ordinal 4095, zero discriminator; see
  [service-balancing-and-attachment-nat.md](service-balancing-and-attachment-nat.md)),
  but the address code does not yet reserve the ordinal and the balancing
  rungs that consume it are not built. The workload ABI allocates only `I`
  and `O`.
- A node address inside the cluster prefix and readiness-gated inbound
  addresses, so that connections to unready instances and to stale
  placements fail fast across nodes; see
  [Endpoint selection and health](#endpoint-selection-and-health). The exact
  derivation of the node address is undecided.
- Sender-side peer liveness probes feeding the balancing rungs' selection
  set. Cadence and recovery window are undecided.
- Policy adjacency is per space: a deployment-scoped policy widens a node's
  reachable set to the whole space. Deployment-scoped peers could narrow it;
  measure before adding.
- No end-to-end case observes a node's accepted projection, so the per-node
  scope is covered by unit tests alone.

## The rollover barrier at scale

Today a drained placement is terminated only once every connected node has applied the projection that replaced it, with a
fixed 30 s backstop for a node that is connected but wedged
(`drainTimeout`). The barrier gates only the kill of the old container, not
the route flip, and with incremental distribution it completes in one round
trip. The barrier already waits only on nodes whose routes the decision
changed. The scale problem is that at thousands of nodes some node is nearly
always slow, so drains routinely run to the backstop. Decided refinements,
in order:

1. Membership by progress, not by a fixed clock. Extend the existing rule
   that a disconnected node does not hold the barrier: a connected node that
   has not applied a projection within a short liveness window (a few heartbeats)
   drops out of the barrier and is flagged unhealthy. The fixed backstop
   stays as the last resort and is expected never to fire in practice.
2. Balanced traffic never depends on the barrier: a draining instance leaves
   the ready set, so clients dialing the service address are steered away
   as soon as their own node sees the readiness change. The barrier matters
   only to clients that dial an inbound address directly.

Rejected: a percentage-of-nodes quorum (the denominator is wrong — the node
still sending traffic can be in the excluded fraction — and the threshold
has no principled value), and a forwarding stub on the old node after the
container dies (WireGuard cryptokey routing drops a decrypted packet whose
source is not in the sending peer's allowed prefixes, and the source is a
client on a third node; making it pass would require source translation).

## Ingress

Remaining work beyond node-local ingress:

- **Multi-node ingress and cross-machine backends.** Every ingress machine can serve every route; public DNS holds one A record per ingress machine. DNS round-robin is the availability model: a dead node's record persists until TTL expiry, partially mitigated by client retry across A records. Floating IPs, VRRP, and managed-DNS health checks are out of scope (underlay concerns). The remaining pieces are dialling backends on other machines (a listen selector of `any_node()` expands to the hosting node today) and designating ingress machines in settings.
- **Hold-and-release during promotion.** During a single-instance promotion the proxy holds new requests for the sub-second route flip and releases them to the new instance (zero failed requests). Backends already follow the serving placements, so a draining instance gets no new requests.
- **Web UI through the proxy.** The primary serves HTTP alone and the Web UI is a route of the proxy, with a certificate ordered as any other. It removes `autocert`, its cache directory, the setting that names a Web UI bundle and the reserved claim of the Web UI listener in the ingress `listen` evaluation. To settle: a way in when the proxy is broken, the first start of an install with no proxy and no certificate, and the Web UI waiting for a container at start.
- **Wildcard hosts** (`*.example.com`): precedence rules, DNS-01 challenges.
- **Raw TCP/UDP passthrough exposure** using the same host-listener-to-logical-route pattern, with PROXY protocol for source addresses.

## Network policy

A deny action is not implemented. Adding one is acceptable (agreed on
2026-11-26). With allow rules only, a rule withheld from a node's projection
can only remove connectivity. A deny rule removes that property for a node
that verifies its projection; see
[Deny rules and omission](user-signed-mutations-and-two-key-secrets.md#deny-rules-and-omission).

A workload egress policy is not required for the default boundary. It
remains useful later for internet and private-network controls, host-service
access, control-plane protection, and exfiltration-sensitive deployments.

## Endpoint selection and health

Agreed direction (2026-10-06). The overall approach is fixed; the address
scheme, probe cadence, and rejection mechanics are still to be refined.

- **The cluster state distributes no instance status or health.** The
  projection carries target state only. Runner status flows node to primary for the
  scheduler and the UI and goes no further. There is no distributed ready
  set.
- **Node reachability is a concern of the connecting node, decided by its own
  probes.** The agent keeps a local set of unreachable peers from WireGuard
  handshake age for peers with traffic and periodic ICMPv6 echo over the
  tunnel for the rest, with a short recovery window. Nothing is reported
  upward. A global view would be wrong under an asymmetric partition and
  would lag both transitions.
- **Selecting an instance to connect to is three filters, in order:**
  instances whose target state is established, from the projection; of those, the
  instances whose hosting node the connecting node can reach, from the
  local probe set; of those, the instances that are themselves reachable,
  which is decided lazily by attempting the connection.
- **An unready instance rejects connections immediately.** The hosting node
  makes `I` reachable only after the readiness signal and withdraws it when
  the task exits, for every upgrade strategy and for the first start, so a
  connection during warmup, after a crash, or during crash backoff fails
  fast with an ICMPv6 error instead of a timeout. Deployments without a
  `readinessSignal` are ready at task start. The connecting side retries
  another instance on failure. A crash loop therefore costs only the
  requests in flight during each live window, and crash backoff makes those
  windows rare; a distributed readiness signal could not do better because
  it lags both transitions.
- **The workload is responsible for its own health.** An unhealthy workload
  exits. An overloaded workload sheds load and stays healthy from the
  cluster's view; clients back off and retry. There are no probes of
  workloads and no "unhealthy but alive" state. Load-aware selection, if
  ever wanted, belongs to the L7 rung and is not health.
- **Fast failure across nodes requires a node address.** The host has no
  address inside the cluster prefix: the WireGuard device carries none and
  the veths carry only `fe80::1`. An ICMPv6 error the hosting node generates
  for a forwarded packet therefore uses a public or link-local source, which
  the sender's cryptokey routing drops, so today the error reaches only
  same-node senders. Each node gets an address inside the cluster prefix,
  derived rather than allocated (one option is a reserved ordinal of the
  node's own space 0 netproxy deployment), assigned to the WireGuard device,
  added to the peer's allowed prefixes on every other node, and carried in
  the projection tree. Source selection then prefers it for every error toward a remote
  sender, and the error is matched as related to the original flow by the
  receiving node's conntrack. The underlay family is irrelevant: the error is
  an inner IPv6 packet.

## Load balancing

kube-proxy exists to translate stable virtual addresses to ephemeral endpoints. Stable inbound instance addresses remove that need for direct instance traffic. Balancing arrives in stages; users only ever set a replica count. The agreed rung-by-rung design — service virtual addresses, the connect hook, the sender-side DNAT fallback for Kata, and the attachment NAT boundary — is recorded in `service-balancing-and-attachment-nat.md`.

1. **DNS over established endpoint sets** (shipped). Resolution is health-free by design: a record follows target state and is published exactly when the ordinal is established, so a crashed instance keeps resolving. Health belongs to the rungs below, never to DNS answer content. Known limits (client caching, long-lived connection pinning, no health) are acceptable for internal traffic.
2. **eBPF socket-level balancing** (`cgroup/connect6` hook via `cilium/ebpf`). A future service virtual address is rewritten at `connect()` to an `I` chosen from the selection set (see Endpoint selection and health), per connection, before any packet exists — no translation state, the socket itself holds the decision. The service address is the deployment's reserved ordinal 4095 (see `service-balancing-and-attachment-nat.md`); the workload ABI allocates only `I` and `O`. Host-visible syscalls only: Kata guests fall through to the next rung.
3. **Sender-side service DNAT** at the source attachment boundary, for workloads the connect hook cannot see (Kata guests, unconnected UDP). The wire still carries real instance addresses; conntrack pins each flow's backend at flow birth. Confined to flows addressed to the service range — direct-address traffic keeps the stateless guarantee.
4. **L7 east-west through the embedded proxy** (opt-in, per deployment): retries, traffic splitting, per-route metrics for HTTP workloads. Ingress backends are rendered from the same established endpoint set as stage 1, with the same absence of health.

Interim DNAT-based virtual IPs remain rejected: no VIP ships before the balancing rungs, translation is never the universal east-west path, and a service address never transits a link. The scoped sender-side DNAT rung above is the deliberate exception, not a reversal — see `service-balancing-and-attachment-nat.md` for the reconciliation.

Traffic policy (future, with daemon sets): per-deployment `trafficPolicy: spread | prefer-local | local-only`, resolved in the balancing rungs (local-preference in the socket hook and below) — never by DNS answer content or ordering; DNS stays locality-free. Machine locality is derivable from the routes of the projection.

## Multi-instance upgrades (future)

Single-instance ROLLOVER (same-node route flip) and cross-node replacement are
implemented; see `docs/engineering/networking.md`. Multiple instances default
to rolling recreate, one ordinal at a time, behind the endpoint set:

1. Move ordinal `i` to target `RUN_DRAINING` (its DNS record and ready-set membership follow target state, so it drops out of both; the other n−1 instances carry load).
2. Drain window, SIGTERM old instance.
3. Start the new instance with both `I` and its run-scoped `O`, then activate `I`; the old container is already gone.
4. Wait for the readiness report, promote the ordinal to target `RUN_SERVING`, advance to the next ordinal.
5. A new version that never reaches ready halts the rollout with the remaining old instances serving. Halt-and-alert, no auto-rollback; rollback is a redeploy of the previous version.

Surge mode (no capacity dip) applies the single-instance candidate flow per ordinal — same primitive.

Daemon sets are the rolling recreate loop iterated over machines; each replacement is machine-local.

## Dataplane acceleration (later)

The candidate fastpath, if forwarding CPU or packets-per-second ever matter, is
an nftables **flowtable**: a kernel-resident per-flow cache hooked at device
ingress. A flow's first packets traverse the full slow path (conntrack birth,
policy chains, NAT decision, route lookup); a `flow add @ft` statement on the
established-accept rule then snapshots the complete forwarding decision —
output device, next hop, conntrack NAT fixups, MTU — and subsequent packets
are matched by hash at ingress and transmitted directly, skipping conntrack
hooks, the forward chain, and the FIB lookup. Expiry or anything non-trivial
(TCP FIN/RST, PMTU events) falls back to the classic path.

Why it fits: policy already evaluates at flow birth and rides conntrack
thereafter, so the flowtable accelerates exactly and only packets the
established-accept rule would pass — semantics are unchanged by construction.
Conntrack remains the sole owner of flow state; the flowtable is a revocable
cache, and disabling it changes performance, never behavior. Flows carrying
conntrack NAT bindings (port forwards, IPv4 egress, and the conditional-SNAT /
service-DNAT flows of `service-balancing-and-attachment-nat.md`) are
accelerated with their rewrites applied in the fastpath. Offload is per-flow
opt-in via the `flow add` rule, so it can be scoped (e.g. tunnel-crossing
flows only).

Costs: offloaded packets no longer traverse the forward chain, so its
counters go dark for them and packet-path debugging must include
`nft list flowtables` / flow dumps; netaudit must audit the flowtable as one
more desired-state object; software flowtables work over veths and the
WireGuard device (the `offload` hardware flag needs supporting physical NICs and does
not apply to those hops). Expected software-fastpath gain is roughly 2–3×
forwarding pps.

An XDP accelerator (per-device program using the conntrack kfuncs, redirecting
established flows before skb allocation) is the same architecture — netfilter
owns state, eBPF is the established-flow cache — with larger wins but a
hand-written second dataplane (route caching, NAT fixup, tunnel encap in BPF).
Ordering: flowtables first; XDP only if profiling demands it. Both preserve
the principle that kernel-native accelerators built against conntrack
accelerate this design without changing state ownership.

## Observability (later)

eBPF flow metrics (who talks to whom, bytes, connect failures) as the first eBPF adoption: read-only, no correctness burden, feeds the planned resource-monitoring feature and a topology UI. Precedes any eBPF on the datapath.

## Configuration surface additions

Future additions to the deployment `networking` section: `trafficPolicy` and
replica-related knobs. A cluster setting for ingress machine designation.

## Transport and topology

- Pairwise IPv4/IPv6 underlay family selection; a cluster uses one family today.
- NAT traversal and relay nodes; node underlay addresses must be directly reachable today.
- Flow-based single-tunnel dataplanes and a bounded-degree gateway topology in place of the full mesh.
- Full workload egress policy and exfiltration controls.
- Cross-node scheduling and movement automation.
