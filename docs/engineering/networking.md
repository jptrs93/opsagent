# Network implementation notes

[Networking](../../user-docs/src/routes/design/networking/+page.svelte)
owns the addressing scheme, packet paths, policy, discovery, ingress and
rollover design. The [network policy reference](../../user-docs/src/routes/reference/network-policy/+page.svelte)
describes the rule surface. For primary listeners and client connections
see [primary networking](primary-networking.md).

## Runtime wiring

1. The [topology builder](../../rust/crates/projection/src/node/topology.rs)
   derives paths from committed facts. Compare the [node path schema](../../datamodel/projections/node_projection_tree.dm)
   and the worker's actual selection when investigating missing routes.
2. The [worker](../../rust/crates/worker/src/session.rs) receives snapshots
   and changes. Its [desired state builder](../../rust/crates/worker/src/desired.rs)
   resolves the inputs handed to the reconciler. A persisted block number
   alone gives no evidence that a route was installed.
3. The [machine network manager](../../rust/reconciler/lib/network/manager.go)
   programs the host. Inspect [address derivation](../../rust/reconciler/lib/network/addr.go),
   [filters](../../rust/reconciler/lib/network/filter.go) and
   [published ports](../../rust/reconciler/lib/network/hostports.go) here.
   Use the [network policy tests](network-policy-e2e-coverage.md) to
   distinguish name resolution and connectivity failures from a policy denial.
4. A packet that arrives on neither a managed veth nor the WireGuard
   device passes the `external` chain of the `opendeploy` tables. Its two
   counted drops show a source inside the container ranges and a
   destination no published port translated. The veth of a container is
   managed once its runner has set up or recovered the network. A started
   agent reads the `src_ok` sets the agent before it left in the kernel at
   its first rebuild and keeps every veth of them that still exists, with
   the addresses the sets pair it with, until the runner of the container
   recovers the network or the veth is gone. A running container stays
   under the same rules through a restart of the agent. The [packet test](../../rust/reconciler/lib/network/external_linux_test.go)
   checks this edge with real namespaces. Run it as root with
   `OPENDEPLOY_NETNS_TESTS=1` in a disposable privileged container.
5. The underlay address and the WireGuard key of a peer are what that
   node reports. The key is 32 bytes in the state and in the reconciler.
   It is base64 text only on the pipe between the worker and the
   reconciler. No value of either stops the network of another node:
   - A peer whose underlay address is of another family than the node's
     own is left out with its routes. The reconciler logs the list of
     such peers when it changes.
   - The kernel takes any 32 bytes as the key of a peer. The zero key and
     a point of low order become peers that complete no handshake. A peer
     with the key of the device itself is left out without an error.
   - Two peers of one key become one peer in the kernel, and each
     reconcile gives it to the other of the two nodes. The state holds no
     two member nodes of one key ([`member_wg_public_key`](../../datamodel/entities/core/node.dm)),
     so a correct primary never sends this.

   The [key test](../../rust/reconciler/lib/network/wgkeys_linux_test.go)
   checks the kernel behaviour under the same variable. It passed on
   Linux 6.12 on 2026-12-19.

## Ingress in the Rust core

Create the virtual-network deployment first, then create an
[Ingress](../../datamodel/entities/core/ingress.dm) for each hostname.
The lowercase hostname is unique across the cluster. HTTPS routes share
one certificate source. Their distinct paths can address different
container ports on one deployment. TLS passthrough has one target.
Raw TCP and UDP port forwards remain part of deployment networking.

An update may retarget the hostname within its space. The author needs
`deployment.view` and `deployment.manage_ingress` on the old and new
targets. The [write checks](../../rust/crates/engine/src/permissions/writes.rs)
also cover privileged ports and the proposed certificate pin. The
existing domain policies apply to the target space. Remove or redirect a
publication before deleting its target or moving it across spaces.

The worker reconciles only the latest live version at
`[2, node, 7, ingress_id]`. A retarget updates both affected scopes.
Stopped deployments keep their publications and certificate access with
no serving backends. An ingress edit alone never restarts a workload.
Older deployment versions keep their own runtime inputs but cannot keep
a route or its certificate entitlement alive. A disconnected node can
continue serving cached state until it reconciles.

Only the placement node may publish. An absent selector or an empty
address list selects all its addresses. Explicit prefixes match the
node's reported inventory. No match means no publication. Hostnames
sharing a port on one node need identical address selectors because
destination NAT hides the original local address from the proxy.
Settings listeners and TCP forwards reserve their sockets.

The [reconciler bridge](../../rust/reconciler/cmd/reconciler/ingress.go) passes
the current routes with the DNS catalogue. The legacy Go primary still
derives its routes from deployment assignments.

## Route withdrawal

The [drain tracker](../../rust/crates/runtime/src/drains.rs) uses
application progress for affected live sessions. For a stuck drain,
inspect the withdrawn target, the waiting connection and its last
successful network application. The [drain design](route-flips-and-instance-draining.md)
records the cases reachable with today's scheduler and the extension
to placement on another node.

## ACME certificates

The [certificate operator](../../rust/crates/engine/src/operators/certificates.rs)
coordinates issuance through [attempt records](../../datamodel/entities/core/acme_issuance_attempt.dm).
Inspect [member writes](../../datamodel/protocols/cluster/writes.dm)
for challenge, failure and certificate reports. Ingress issuance,
[host TLS](primary-networking.md#host-configuration-and-settings) and
[proposed workload certificates](../future-work/workload-certificates.md)
have separate lifecycles.

## Projection scope and DNS

Trace a missing name through `network_scope` and `render_deployment` in
the [topology builder](../../rust/crates/projection/src/node/topology.rs).
Both ends of a permitted path need routes and peers. Only the initiating
side needs the destination's DNS branch. Scope is computed across all
workloads on the machine. A deployment-specific policy can widen the
map to a whole space while still permitting a single destination.

Compare the [name calculation](../../rust/crates/datamodel/src/lib.rs)
with the [DNS catalogue](../../rust/reconciler/app/netproxy/netstate.go) and
[resolver tests](../../rust/reconciler/app/netproxy/dns_test.go). Check the
serving ordinals independently of the run status. A known name with
no endpoints and an absent name have different answers. For a traffic
failure after successful resolution, follow the [policy checks](network-policy-e2e-coverage.md).

## UDP reply source

The [Linux network manager](../../rust/reconciler/lib/network/manager_linux.go)
assigns the stable inbound address with a zero preferred lifetime.
The run address is preferred for new outbound traffic. A wildcard UDP
socket can therefore reply from the run address to a request sent to
the stable address. A connected UDP client rejects the unexpected peer.
The reply can also miss the reverse flow in connection tracking.

The [probe server](../../testexamples/netprobe/main.go) binds the
inbound address explicitly. A multi-address server can obtain the
received destination with `IPV6_RECVPKTINFO` and select that source for
its reply. See [address configuration](../../user-docs/src/routes/reference/deployment/+page.svelte)
for the workload setting.

To reproduce, allow UDP to the server and compare a connected client
with an unconnected one. Check the reply source as well as whether data
arrives. The workload-to-workload case was reproduced. The published
UDP port case still needs a test. Changing the preferred address on
promotion would also change unrelated outgoing connections. Translating
new outgoing flows cannot repair a reply already sent from the wrong
address.

## Planned workload networking

The [networking article](../../user-docs/src/routes/design/networking/+page.svelte)
defines the target behaviour. The following implementation work remains.

### Endpoint selection and service addresses

- The [scheduler](../../rust/crates/engine/src/operators/scheduler.rs)
  currently uses ordinal zero. Before supporting replicas, reserve 4095
  in the scheduler and [address helpers](../../rust/reconciler/lib/network/addr.go).
  Reject it for instance addresses and routes. A service address must
  never enter a peer's allowed prefixes or a workload's source set.
- Feed the sender's selection from the projected serving ordinals.
  Evaluate WireGuard activity and tunnel probes for local reachability.
  Choose a recovery window and test asymmetric loss. Keep DNS answers
  independent of the sender's probe results.
- Extend readiness gating to first starts and restarts. For fast failure
  across nodes, select a stable node address within the cluster prefix
  for ICMPv6 errors. Include it in peer routing and verify that errors
  reach the initiating socket during warmup, exit and backoff.
- Exercise both the host-visible `connect()` hook and sender-side DNAT.
  Only the service destination should match. Check unconnected UDP,
  the address returned by `getpeername()`, backend removal and long-lived
  flows. Map updates alone do not move established connections.
- For optional HTTP balancing, evaluate per-request retries and traffic
  splitting in the proxy. Locality preferences belong in selection.
  Changing DNS ordering cannot reliably control client caches.

### Workload attachments and VM runtimes

The intended VM path is containerd with Kata Containers and Cloud
Hypervisor. A prototype should attach a guest TAP to the host path and
test promotion without modifying the guest. Host network mode requires
a separate runtime decision. Evaluate running DNS on the host while
keeping public ingress isolated. A host Unix socket does not directly
cross the guest boundary. Coordinate readiness and [instance session transport](../future-work/service-accounts.md#a-runtime-in-a-virtual-machine).

A guest’s socket calls bypass host cgroup hooks. Verify selection at the
attachment and test guests that initiate from the stable inbound address.
Conditional source translation needs the flow direction. A stateless
rewrite would also change replies to inbound connections. During rollover,
two runs using the same stable address can choose identical source ports.
Test isolation of their connection tracking entries, including return
traffic and attachment reuse, before relying on this path. One option is a connection tracking zone
per attachment, with a reverse lookup by outbound address. Test zone
reuse after teardown.

### Placement and ingress

- [Drain tracking](route-flips-and-instance-draining.md) already handles
  withdrawn targets. Cross-node rollover also needs movable placement.
  Exercise a slow subscriber, loss of visibility and a concurrent rollout.
  A count of responding nodes cannot identify the ones still using a route.
- For multiple ordinals, check one-at-a-time replacement and a failed
  readiness signal. Track the effect of the drain deadline on rollout time.
- Exercise explicit and wildcard `IngressPublish` entries against live
  Linux bindings and the primary's public listener. For future remote
  publishers check backend routes, challenge
  delivery and certificate access independently. Verify what happens
  to new requests during the route switch and to existing connections
  when a host port changes.

### Scale and optional extensions

Measure peer count, route fan-out and reconnect cost for isolated spaces,
shared services and broad policies. Evaluate bounded peer topologies
using those measurements. For forwarding cost, measure flow counters
first, then evaluate nftables flowtables before a separate accelerated
path. Check policy changes, audit visibility and route invalidation.

Explicit denies, workload egress restrictions, wildcard ingress with
DNS-01 and raw transport proxying remain options. A deny would also
require reviewing [the effect of an omitted rule](../future-work/signed-writes-and-verification.md#deny-rules-and-omission).
[Device access](../future-work/networking.md) raises separate questions
about identity, discovery and transport.
