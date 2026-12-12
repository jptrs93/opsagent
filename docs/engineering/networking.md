# Networking

## Overview

OpenDeploy implements virtual networking for container deployments in-process in the agent, with the Linux kernel as the dataplane. All nodes, including the primary, reconcile the WireGuard node transport and remote workload routes from the projection tree they hold, and enforce the logical network policy boundary (source anti-spoofing and destination-side default rules plus explicit override policies) through nftables filter chains. Each node's tree is scoped to what its workloads may reach, and carries the DNS catalog for that scope.

## Current Scope

Implemented today:

- A cluster-wide RFC 4193 ULA `/48` prefix is generated once on the primary and persisted in config.
- Workers receive the ULA prefix as the `cluster` leaf of their projection tree, which arrives over the primary-to-worker cluster stream. The reconciler takes it from its first snapshot: the primary's, or the one the core reads from the stored tree when the primary does not answer at agent start.
- Virtual-mode containers run in a dedicated Linux network namespace with a veth pair.
- Each virtual-mode container run receives a stable inbound IPv6 address `I`, a run-scoped preferred outbound IPv6 address `O`, and a machine-local IPv4 address for egress.
- The host routes `O` to the run for its full lifetime and routes `I` only to the current run.
- OpenDeploy-owned host routes use a dedicated route-protocol tag, and an `unreachable` cluster ULA `/48` route prevents unknown logical destinations from reaching the host default route.
- Each node records one underlay address. The primary uses `--underlay-address` or derives it from its cluster listener; a worker uses the flag or derives the source address selected for its primary cluster connection and states it in its request for enrolment.
- The primary holds one projection tree for the cluster. Each node receives the tree pruned to the paths it takes and its core reads its network from it (`projection.ReadNet`, a `NodeNet` of [the node contract](api.md#the-node-contract)): the remote routes and WireGuard peers of the node's reachability scope, the policy rules, the node's ingress publish set and the DNS catalog. The reconciler turns it into the kernel intent (`network.RemoteOf`). There is no network map between the tree and the kernel. What a node reports as applied is the block of the frame it read. The tree is derived state, rebuilt from the tables on every boot, and nothing of it is persisted on the primary: its hashes cover content alone, so a rebuilt tree has the same root. The pruned tree travels inside the node projection (`app/primary/nodepublisher`): a snapshot at the head of every session, then one update per block that changed a path the node takes. A node takes its instance rows, its live deployments and its network from the tree. A worker that enrols stores its node id with its certificate and takes its first snapshot from its first session.
- Cluster routes are prefixes, not addresses, and are derived from instance assignments alone. No runner status is read, so container restarts and crashes never move a route or send a frame.
- A worker's core stores every frame that verifies in one local transaction. It then reads the network from the tree it holds and hands it to the reconciler, which programs the kernel. A tree whose network cannot be read (an invalid WireGuard key, a remote host with no underlay address or in no peer group, mixed underlay families, a prefix routed twice) is not handed over, and one under another cluster prefix is refused by the reconciler: either way the kernel keeps what it had and the node reports the error in `NetMapStatus`. Until its first snapshot the reconciler programs nothing, and leaves the kernel as the last agent left it. When the primary does not answer within 15 seconds of agent start, the core hands it the snapshot of the stored tree, so routing survives primary outages and agent restarts.
- Cross-node traffic rides a single managed WireGuard device per node (`odwg0`, alias `opendeploy:wg`, MTU 1420, fixed listen port 51833). Each node mints a static Curve25519 keypair at first boot (`<DataDir>/wireguard.key`, 0600); the private key never leaves the machine, and the public key is registered on the node row — stated by the request for enrolment and by the report of a node when it changes ([The report of a node](api.md#the-report-of-a-node)). A key that fails to load or parse blocks boot: WireGuard is the only cross-node transport, and every member node must be keyed. The request and the report refuse a node without a key in its canonical encoding (rules 101 and 152), and the genesis writes the primary's node with its key, so the fold never sees a keyless member and does not check for one. The same holds for the underlay address family: the cluster has one, and a report of a node of the other family is refused (rule 153). `projection.ReadNet` returns an error for a peer without a valid key or of the other family.
- Workers reconcile the WireGuard device, one peer per remote node, and remote routed prefixes from the network they read from the tree, then report the block of the frame as applied (`NetMapStatus.applied_block_seq`). Each peer's allowed-ips are exactly the routed prefixes the tree assigns to that node, so cryptokey routing enforces node-level source attribution: the kernel drops decrypted packets whose source lies outside the sending node's routed prefixes.
- A reconcile changes the WireGuard device by its difference from the network it read (`wgPeerChanges` in `lib/network/wgpeers.go`) and never restates the peer set. A peer that stays is updated in place: a routed prefix is added to the ones it holds, and its list is restated only to take a prefix away. Its session keys and the endpoint the kernel learned from its packets survive, across a reconcile and across a restart of the agent. This matters for a node behind a router that admits no inbound packet (a machine on a home connection): the other nodes reach it only at the endpoint it last sent from, and a peer that was removed and added again has neither that endpoint nor a session, so every flow toward it stopped until it sent a packet itself. The endpoint of a live peer is set again only when the underlay address the node reports changed and the peer still sat at the previous one; a peer that roamed keeps where it roamed to. No persistent keepalive is set, so a tunnel that was idle for longer than the router keeps its state is still opened only from the side behind the router.
- The node of the primary applies its network as a worker does: it is the worker runtime, connected to the cluster handler inside the process ([The node of the primary](api.md#the-node-of-the-primary)). It follows the frames of its session, stores the tree it received, and reports the applied block as `NetMapStatus`, which moves the same barrier.
- The primary consumes those reports as a barrier: a superseded placement keeps running, and keeps its routes, until every node whose routes the change reached has applied the block that changed them.
- External egress is masqueraded for both families. IPv6 flows leaving the cluster `/48` are masqueraded to the host's outgoing-interface address, so a workload dials the internet from `O` and the world sees the node; flows staying inside the `/48` (same node or WireGuard) are never translated. A node with no global IPv6 address has no IPv6 egress path. IPv4 egress is masqueraded from a fixed machine-local private range.
- `portForwarding` publishes virtual-mode container TCP/UDP ports through nftables DNAT on the machine's host interfaces, optionally restricted to an allow list of source IPs/CIDRs.
- ROLLOVER in virtual mode starts a candidate with both addresses and promotes it by flipping the stable inbound-address host route. Promotion does not change source-address preference: `O` remains preferred for the promoted run's full lifetime.
- A placement claims the stable inbound address only when its target state is `RUN_SERVING`, so a replacement warming up on another node cannot hold the same address as the placement it is replacing.
- Endpoints are derived, not reported, and health-free. A placement's inbound address is a pure function of its space, deployment, and ordinal, and it is published exactly when the placement is target-`RUN_SERVING` — the same condition that emits the instance's `/100` route — so DNS and ingress never read runner status. A crashed workload keeps its records. Health is never distributed: node reachability is decided by the connecting node's own probes and an unready instance rejects connections, both planned (see `docs/future-work/networking.md`, Endpoint selection and health).
- The space in that function is the space of the deployment version the placement pins. An instance row holds no space of its own. A deployment keeps one space for life, so every version it has carries the same space. A move to another space creates a new deployment under a new id and deletes the old one, which must be stopped (see [Space moves](api.md#space-moves)).
- The proxy of each machine (`opendeploy-net`, part of the software of the node and no deployment; see [engine.md](engine.md#the-software-of-a-node)) runs the built-in DNS process and answers `.internal` AAAA records from the DNS catalog of the node's projection, which is scoped to what the node's workloads may reach.
- Virtual-mode deployments can declare `TLS_PASSTHROUGH` and `HTTPS` ingress routes. The local agent renders them and their catalog-derived IPv6 backends into `netstate.pb`, derives netproxy TCP forwarding from their host-port set, and netproxy forwards TLS streams by SNI without termination or terminates HTTPS itself (see Ingress Shape).
- The logical network policy boundary: per-attachment source anti-spoofing, destination-side default connectivity rules (same-space, global-space, DNS, `_system` egress paths), explicit cross-space override policies stored as global entities and distributed as the `rules` leaves of the projection tree, and the machine-local IPv4 close (see Network Policy).

Not implemented yet:

- Service virtual addresses (the reserved top ordinal 4095 of the deployment `/88`, see `docs/future-work/service-balancing-and-attachment-nat.md`) and socket-level load balancing. The address code does not yet reserve the ordinal; the workload address ABI allocates only `I` and `O`.
- Cross-machine `ingress` route definitions: ingress backends come from the cluster catalog and may live on any node, but the routes themselves (and their host ports) are still rendered only on nodes holding a placement of the declaring deployment.

## Configuration

Deployment networking is configured on `DeploymentSpec.networking`.

- `NETWORKING_MODE_HOST` runs the container in the host network namespace.
- `NETWORKING_MODE_VIRTUAL` runs the container in a managed network namespace.
- `NETWORKING_MODE_UNSPECIFIED` is rejected on create and update, so every stored spec carries an explicit mode. Virtual mode is the default of the HCL form and the editor; host mode is the explicit opt-out.

`networking.portForwarding` maps one host-interface TCP or UDP port to one container port and requires virtual mode. TCP and UDP claims are independent, so the same numeric host port can be published once for TCP and once for UDP.

A forward has no listen selector: it claims its protocol and port on every address of the node. The claim is checked at save time by the same evaluator as ingress (`lib/ingressplan`), under the write lock:

- **One forward per node, protocol and port.** A save is refused when another deployment on the node already forwards the same protocol and port, whichever of the two is older. Two forwards stored before this check keep their kernel behaviour, where the lower deployment id's rule matches first; the ingress diagnostics list the newer one as receiving no traffic, and neither deployment can be saved again until one changes its port.
- **Platform listeners are reserved.** The reservation list (`deployments.ReservationsFromSettings`) holds the Web UI's HTTPS and HTTP listeners and the cluster listener on the primary, and the WireGuard UDP port on every node. There is no enrollment listener: a machine asks for enrolment on the Web UI listener ([api.md](api.md#node-enrolment)), and port 9444 is reserved no more. A forward on a reserved port is refused whatever address the listener is bound to, and a TLS passthrough route is refused where its listen selector intersects the listener. A settings change that moves a listener onto a port a deployment already holds is refused the same way.
- **Ports below 1024 need `use_privileged_ports`.** The reservation list cannot know about sshd or any other service the host runs, so claiming a low port is a host permission held by cluster admins (see [auth](auth.md)).
- **TCP forwards and ingress routes cannot share a port on a node**, as before.

A forward's DNAT rules match `fib daddr type local` and exclude loopback destinations (`ip daddr != 127.0.0.0/8`, `ip6 daddr != ::1`; `HostPortRule.SkipLoopback`). Without the exclusion the output-chain rule rewrites a host-local connection to `127.0.0.1:<port>` or `[::1]:<port>` and the connection times out (`TestForwardLeavesHostLoopbackAlone`): a forward on port 5432 would cut the host off from a Postgres bound to `127.0.0.1:5432`. A forwarded port is therefore reachable from the host on the node's own addresses, not on `localhost`. The netproxy ingress rules are unchanged.

Each port forward can carry an `ipFilter` restricting which sources are
forwarded. `ipFilter.allow` is a list of source IPs or CIDR prefixes, IPv4 or
IPv6; entries are validated at config save (no zones, no IPv4-mapped forms, no
host bits set) and normalized to canonical form. An unset filter or empty
allow list forwards from anywhere. A non-empty allow list applies per address
family: only matching sources get the prerouting DNAT rule — one nftables rule
per allowed prefix — and a family with no allow entries publishes nothing on
that family, so an IPv4-only allow list closes the port's IPv6 side.
Non-allowed traffic is simply never DNATed and sees the port as if the forward
did not exist. The filter applies to external inbound traffic only: the
output-chain rule for host-local clients stays unconditional. Because DNAT is
flow-scoped, tightening a filter does not terminate already-established
connections, the same as removing a forward entirely. `ipFilter.deny` exists
in the schema (deny is defined to win over allow) but is not implemented and
is rejected on config writes, so a restriction can never be saved silently
unenforced. The HCL form is a `port_forward` block inside `ingress`
with `protocol`, `container_port`, optional `host_port` (default
`container_port`), and `allow` (see Ingress Shape).

`networking.ingress` also requires virtual mode. A route's `config` is
`tls_passthrough` or `https` (see Ingress Shape below). A `tls_passthrough`
route carries a hostname and a `container_port` plus an optional `host_port`
(absent is `443`). The route and
raw TCP forwarding cannot claim the same host port on a node; multiple distinct
hostnames can share one ingress host port. Netproxy reads the TLS ClientHello to
match SNI, then forwards the original TCP stream to an established backend. Every
route carries `listen` selectors choosing the (node, host address) pairs it is
published on; the primary's Web UI listener is a reserved claim in the same
evaluation rather than a blanket `:443` reservation (see Listen selectors).

Virtual networking supports ROLLOVER without host-port bind contention because candidate containers bind inside their own network namespace. Host networking also supports ROLLOVER, but it is cooperative: the candidate must not bind conflicting host ports before signaling readiness, then waits for the old runner to stop and release the port.

## Addressing

Addresses are pure functions of the ULA prefix, space, deployment, ordinal, version slot, and run slot. There is no workload IPAM allocator.

The clean, breaking IPv6 address ABI is:

```text
<ULA:48><space:16><deployment:24><ordinal:12><placementSlot:20><runSlot:8>
```

This layout replaces the prior address ABI outright. Old-layout addresses are
invalid; there is no compatibility decoder, migration route, or dual-layout
operation.

The placement slot identifies one **instance** — the placement
incarnation that owns a node assignment — not a deployment version. A
version-keyed slot would give two placements that pin one version the same
address and the same route. The instance id is exactly the identity a
route must be keyed on, so it is what the slot is derived from.

For a cluster prefix `prefix` and instance `(space, deployment, ordinal)`:

```text
I = Address(prefix, space, deployment, ordinal, 0, 0)
O = Address(prefix, space, deployment, ordinal, placementSlot, runSlot)
```

`I` is the stable inbound address. DNS, endpoint state, ingress backends, typed
Address environment references, and direct clients use `I`. `O` is the
run-scoped preferred outbound source address for the full life of every virtual
container run, including a rollover candidate after promotion. Every run has
both addresses before its process starts: `I` is assigned with
`preferred_lft=0`, while `O` is preferred. Setup installs the host route for
`O`; initial activation or rollover promotion installs or flips the host route
for `I` to the current run.

Full deployment versions and run numbers remain full-width in desired
state, status, logs, and container IDs. Only their address slots are normalized
to nonzero values:

```text
slot(n, max)  = ((n - 1) % max) + 1
placementSlot = slot(instanceID, 2^20 - 1)
runSlot       = slot(runNumber, 2^8 - 1)
```

The pair `(0, 0)` is valid only for `I`; `O` requires both slots to be nonzero.
The implementation rejects a live outbound-address collision rather than
allowing two concurrent runs of one deployment to share `O` after slot wrap.

The resulting logical prefix hierarchy is:

- Cluster: `/48`.
- Space: `/64`.
- Deployment: `/88`.
- Instance `(deployment, ordinal)`: `/100`.
- Placement `(instance, instance)`: `/120`.
- Individual address: `/128`.

The hard address-layout capacities are 65,536 spaces, 16,777,216 deployment
field values with deployment `0` invalid, 4,096 ordinal values (ordinal 4095
is reserved for the future service address, leaving 4,095 instance ordinals;
the reservation is not yet enforced), 1,048,575 nonzero
placement slots, and 255 nonzero run slots. Ordinals do not wrap. Placement and
run slots wrap only through the normalization above; the raw values do not wrap.
A placement-slot collision requires 1,048,575 intervening instances
between two placements of one ordinal that are live at the same time;
`SetupContainerNet` rejects a live outbound collision rather than allowing two
runs to share `O`.

Space is part of logical network identity. Moving a deployment to another space changes its inbound and outbound addresses and is therefore a connection-breaking security-domain migration. Moving an instance between nodes does not change `I`.

## Runtime Wiring

For virtual-mode containers, the runner asks `backend/lib/network` to create network state before starting the containerd task. The network manager creates the named netns, veth pair, container-side addresses, default routes, host-side gateway addresses, and host route. The containerd wrapper joins the pre-created network namespace through the OCI spec. Host veth names are deterministic deployment slots: `od<deploymentID>s0` for the first live network and `od<deploymentID>s1` for a concurrent rollover candidate.

When an agent restarts, containerd tasks and their network namespaces can remain running. Reattachment opens the surviving named namespace and identifies its deterministic host veth by the mutual peer indexes of namespace `eth0` and the host link. Veth aliases are not used for ownership. Recovery restores the run's `O` route and, for the current run, its `I` route, then records the host ifindex before the runner sweeps the deployment's unretained namespaces and slots, so a current task is never deleted as stale and delayed teardown cannot delete a link whose name has since been reused. The sweep retains the networks the new process has recovered and those of every container the runner names as still existing for another placement of the deployment (`CleanupContainerNets(deploymentID, inUse)`), resolving each one's host veth through its namespace: two placements reattach at once during a rollover, and the first to recover must not remove the other's network before that runner has recovered it. A task on the current config republishes its host-port state, and so does the proxy of the node. Older application tasks retain recovered metadata for safe teardown but wait for their prepared replacement before using a newer networking config. If required reconstruction fails, the adopted task is replaced rather than left running without its forwarding rules.

Kernel state is written event-wise and assumed to persist, so `backend/lib/netaudit` audits it every 60 seconds: it compares the manager's desired DNAT/masquerade rules, filter rules, set/map elements, and `/128` workload routes against the live nftables ruleset and protocol-200 route table, rechecking once after 2 seconds before reporting. It also compares the WireGuard device: the local key, the listen port, the set of peers by public key, and each peer's allowed IPs. A peer's endpoint is not compared. WireGuard moves a peer's endpoint to the source address of that peer's last authenticated packet, so on a node with several addresses the live endpoint can differ from the registered underlay address while the tunnel is healthy. It is strictly log-only (`netaudit: kernel network state in sync` / `diverged`) — divergence is evidence of a bug or external interference and must stay visible, not be silently repaired.

The tree is a pure derivation and is not persisted on the primary. The store
(`storage/primarydb/state`) holds one projection tree for the cluster
(`lib/projection`): the items a node uses, keyed by what each is about and
never by the node that receives it. Its branches are the cluster prefix, a
branch for each node with its assigned instances, its live deployments, its
scope, its own peer entry with its ingress publish set and its own entity
with the version the state holds it at (the leaf `[3, node, 8]`,
`NodeEntityLeaf`, which the report of a node states the next version of
and whose `software` the node runs;
see [api.md](api.md#the-report-of-a-node)), the peers by
group, the routes by space and deployment, the DNS catalog by space, the
policy rules by source and by destination, and the ACME attempts by hostname
(see [ACME certificates](#acme-certificates)). The tree is built from the tables
at start. From then on `b.Apply` folds the mutations of every write into it
inside the transaction, with no table reads. The fold keeps a cache of member
nodes, live instances, the deployment versions that are current or
pinned by a live instance, network policies, and the version of the latest
status of each live instance, and
rewrites the leaves a mutation affects. The ingress plan is recomputed only
when a plan input changed.

A peer leaf holds a node's underlay address and WireGuard key. A node appears
in one group for each space it hosts a placement in, and in one group for
each deployment it hosts or publishes whose ingress another node publishes. A
node that takes the routes of a space takes the group of that space, so it
holds the entry of every node its routes name.

The hash of a leaf or a branch covers its content alone. The tree holds no
block number. The fold keeps the scope of each node, the list of every
path it takes, and the inverse. The scope is a leaf of the node's own branch.
While a block edits the tree the fold records the paths it touches, and
when the block is published it resolves them into a dirty set: each path that changed,
marked as changed or as removed. A path written back to the same bytes is not
in it. The node publisher (`app/primary/nodepublisher`) takes the dirty set
split by the node that takes each path. A node whose part is empty is sent
nothing. A node whose scope leaf changed is sent a snapshot. Any other node
is sent an update with its part of the dirty set. A frame states the number
of the block that caused it, whatever the block wrote, node registry changes
included. A status write advances the status version of its instance and the
applied block and produces no update.

A frame (`NodeProjection.tree`) carries every level between the root and the
paths of the node's scope, with hashes that stand for the rest. A snapshot
also carries everything under those paths. An update carries the content of
each changed path instead. A node applies the changes to the tree it holds,
hashes it, and checks that the result is the root the frame states and that
every path of its scope is held in full. A frame that fails the check ends
the session, and the node connects again for a snapshot. The node then reads
what the frame changed (`projection.Follower`): instance rows, with an
instance that is no longer assigned as a `FINALIZED` row; its live
deployments; its ACME attempts; its own entity; and, when the frame changed
anything else, that its network changed. The node then reads its network from the tree it
holds (`Follower.Net`) and reports the block of the frame as applied. The
node of the primary is a worker's runtime and does the same. The root is
not signed.

The tree is the only form of a node's projection on the wire. A worker also
stores the pruned tree it holds, in the transaction that applies each frame:
one row of `projection_tree` in `secondary.db` for each leaf and each branch
with no child under its scope, and the levels above the scope as one
`local_kv` value. The core reads the stored tree when the primary does not
answer at agent start, for the snapshot it hands the reconciler
(`Core.applyStored`). The kernel topology,
the policy rules and the DNS catalog of `WorkerLocalNetState` are read from the tree a
node holds, on a worker and on the primary's own node. The directions for
the tree that are not built are in
[../future-work/node-projection-tree.md](../future-work/node-projection-tree.md).

Limits of the tree as built:

- Every update carries the whole spine. A node with many scope paths
  receives every level above them in each update.
- A node in several peer groups has one copy of its entry in each. A node
  that takes two of those groups receives the entry twice.
- A scope change sends a snapshot. A rule added between two large spaces
  sends one to every host of both.
- The spine of a worker's stored tree is written whole with every frame.

A node's scope is the placement-level "may initiate" relation closed in both
directions, because replies and anti-spoofing need the reverse routes and
peer entries. A placement may initiate toward another placement in the same
space, toward a space a policy allows from its own, and toward the global
space; a node's `opendeploy-net` may initiate toward the backends of every
ingress route the node publishes through a listen selector. Space 0
holds no deployment and contributes nothing beyond that: the agent is
host-mode, the netproxies never reach each other, and the build container is
egress-only. The node's pruned
tree carries the routes of every placement in its forward or reverse set, its own
placements, the backends it publishes, and the netproxies of the nodes that
publish a route to one of its placements; its peers are the nodes hosting
those placements; its DNS catalog is the forward set plus the published
backends; its policy rules are the ones touching a space in either set. A
node hosting a global-space placement carries every placement's routes, since
every cluster source may reach it. `TestScopeClosureProperty` checks the
per-node render that the tests keep as an oracle against a brute-force form
of the relation on random topologies, and
`TestPublisherFoldMatchesTablesAndFullRender` checks the network each node
reads from the frames it receives against that render.

The fold does not check its inputs. Every member has a WireGuard key and
the cluster's underlay family, every live placement sits on a member, and one
placement at most serves an ordinal, because the writers guarantee each of
those: the request for enrolment and the report of a node are refused for a
keyless or mixed-family node, the genesis writes the primary's node with its key, eviction finalizes a node's placements in the block that removes
its membership, and the scheduler flips an ordinal atomically. The fold
copies the rows as they are and carries no assertions of its own; it is
checked by the oracles in its tests, not at runtime. The
same holds for the spec fields the tree, the node's ACME hostnames, and the
node-local netstate are rendered from: deployment validation stores the canonical
hostname (trimmed, lowercased, no trailing dot) and the normalised path
prefix, rejects a TLS passthrough port on the netproxy DNS port and a cert
secret reference that does not resolve, and the readers use the fields as
stored. Node host addresses are canonicalised, deduplicated, and sorted by the
node write path, and a listen setting with a 4in6 host is rejected, so the
evaluator takes addresses as stored too.

Routes are derived from instance assignments and nothing else. Every
live placement contributes the `/120` covering its runs, pointed at its own
node, for the placement's whole life. The placement whose target state is
`RUN_SERVING` additionally gives its node the `/100` covering the instance,
which is what carries the stable inbound address `I`. Longest-prefix match then
sends each placement's reply traffic to the node running it while `I` follows
the serving placement. Because run numbers live below the `/120` boundary, a
container restart is invisible cluster-wide.

Two routed prefix lengths are legal — `/100` and `/120`. Workers reject anything
else: a `/128` would pin one run, and a deployment-wide prefix would send every
ordinal to a single node. Local workload routes remain `/128` and always win
over a routed prefix, so a projection that lags a placement arriving on this node
cannot divert its traffic.

Session delivery sends the mTLS-authenticated node's own projection at the
head of every session as one complete `NodeProjection` (its pruned tree with
the version of the latest status the primary holds for each instance, at one block),
then one `NodeProjection` per later block that changed a
path the node takes, carrying only what changed, from a bounded per-session queue; a session that cannot drain
the queue is dropped and reconnects to a fresh snapshot. The tree carries the
cluster ULA prefix, which is the only place the secondary learns it. A frame
the follower refuses writes nothing, not even the live deployments, and ends
the session. A frame that verifies is stored first: its rows and the pruned
tree are written in one transaction. The network is then read from the tree,
and a network that cannot be read leaves the rows written and programs
nothing. The live deployments are held in memory and recorded from every frame
that verifies (see [Volume removal](engine.md#volume-removal)). Worker acceptance is session-based: the
snapshot served at connect replaces the stored tree unconditionally — a
primary restored from backup republishes with a rolled-back block number, and its
snapshot is authoritative even so — while a later in-session update whose
block does not follow the block of the tree held is refused and ends the
session. That unconditional acceptance is scoped by the cluster mTLS
material alone: the worker only reaches a primary holding a certificate signed
by the CA it enrolled under, and the per-install CA is the cluster's identity.
`NetMapStatus` reports the block stored and the block successfully applied to
the worker kernel; the primary tracks those reports per connected node and uses
them as the barrier described under Rollover: a drain decision is in force once
every reporting node
whose routes changed at or after that block has applied a frame of a block at
or after that change. The engine (`state.Engine`) keeps, for each node, the
number of the last block that changed a route the node takes or its scope;
after a restart that is the number of the last block. A report and the end of a session reach the engine
as queued operations (`Engine.RecordApplied`, `Engine.ForgetNode`). A node whose routes last changed before the decision
was not changed by it and is not consulted. Only a clean apply counts, and a disconnected node stops holding
the barrier because it is served a complete snapshot when it returns.

Each node runs its proxy from the release `Node.software.net` states, as deployment 1 and instance 1, which are no entity ([engine.md](engine.md#the-software-of-a-node)). The genesis states the installer's release for the node of the primary, and the accept of a worker states the release its agent reports, so the first snapshot of a member holds its software. Primary restarts do not change the release of a proxy. A user changes it with a write of the node, from the upgrade overlay of the Nodes page, and the proxy and the agent may run different releases.

The proxy is not an instance of the state, so no instance route names it. The fold writes the route of the proxy of each member at the path `[5, 0, <node id>, 4, 1]`: the routes branch, space 0, deployment `<node id>`, the placements and instance 1 (`projection.ProxyRoutePath`), with the member as its hosting node, and removes it when the node leaves the members. Every node takes the route of its own proxy and of the proxy of every node that publishes a route to one of its placements. The address of the proxy of a node is `Prefix.InboundAddr(0, <node id>, 0)` (`network.NetproxyAddr`): deployment `<node id>` in space 0, which holds no deployment, so the slot is free. A node knows the address of its own proxy from its node id, which the network manager holds from the first snapshot (`Manager.SetNodeID`).

A container receives a generated `resolv.conf` pointing at the machine-local proxy DNS address once the node id is known, and an adopted container gets it written again in place. The proxy itself uses the host resolver to avoid a DNS dependency cycle.

## Network Policy

The logical policy boundary is enforced with a fixed nftables rule program
whose per-workload variability lives entirely in named sets and a verdict map,
applied in the same atomic netlink transaction as the NAT rules — there is
never a window with DNAT or routes but no policy. The forward-chain policy is
`accept`; enforcement is explicit rules scoped to opendeploy veths and the
cluster `/48`, so host traffic, host firewalls, and non-cluster flows are
untouched.

The static skeleton (both `opendeploy` tables, their base chains, the empty
sets, the ip4 masquerade rule, and the fixed forward-chain program) is recreated on
the first reconcile after agent start and persists for the process lifetime, so
the counters on its drop rules survive steady-state reconciles. The ip6
masquerade rule (`ip6 saddr <cluster /48> ip6 daddr != <cluster /48>
masquerade` in the ip6 `postrouting` chain) is keyed on the cluster prefix, so
it is rendered with the DNAT rules and rebuilt when the NAT signature changes.
A node sets the prefix of its network manager at start (`SetPrefix`), a
worker from what it stored and the node of the primary from the settings.
A manager whose skeleton exists rebuilds the ruleset. The ip6 forward
chain is: conntrack `established,related` accept; `oifname @blocked_out`
counted drop; `iifname @managed iifname . ip6 saddr != @src_ok` counted drop;
`iifname @build jump build_egress`; `ip6 daddr vmap @dst_dispatch`. The anti-spoofing root of trust for every
address-based rule is the `src_ok` concatenated set holding each attachment's
`(veth, I)` and `(veth, O)` pairs — a packet entering from a managed veth with
any other source drops. `dst_dispatch` maps each locally attached workload
address (`I` and `O` `/128`s, mirroring the local workload routes) to a jump
into that deployment's `wl_dst_<deploymentID>` chain.

The default rules are implicit system intent, written directly into the render
(`RenderFilterState` in `backend/lib/network/filter.go`) and never distributed.
Per locally attached destination deployment `D` in space `S`, the
`wl_dst_<deploymentID>` chain evaluates: DNS `udp/53` + `tcp/53` accept on the
chain of the proxy only (`wl_dst_1`: the network manager keys the proxy as
deployment 1), same-space `/64` accept, `_system`
(space 0) `/64` accept, explicit override rules, then a counted drop of
any remaining cluster-`/48` source. A global-space (space 1) destination
accepts every cluster source instead. Non-cluster sources fall through and are
accepted: externally DNAT'd `portForwarding` and terminated ingress traffic are
governed by their own publication mechanisms. Egress stays open. An attachment
whose address identity cannot be decoded fails closed: it joins `managed` with
no `src_ok` pairs (all its ingress drops) and joins `blocked_out` (all egress
toward it drops). The machine-local IPv4 path is closed the same way with the
ip-table `managed`/`src_ok` sets: a drop of any traffic from a workload veth
into the machine-local v4 range plus per-attachment v4 anti-spoofing, so v4
remains an egress-only path.

Destination policy binds to delivery into local attachments (the `daddr`
dispatch map only ever holds locally routed workload addresses), never to
blanket prefix pairs, so a cross-node packet transits the sender's forward
chain toward the WireGuard device unfiltered and is evaluated once, at the
destination node, after decryption — same-node and cross-node paths see
identical policy. Enforcement is stateful: an allow means "may initiate connections
toward"; replies and ICMPv6 errors ride conntrack.

Override policies are global first-class entities (`network_policies` table,
one row for each live policy with the metadata of its last write). An update
is guarded by `expected_block_seq`, every write is in the write log under
its author, and a delete removes the row; they are not part of any deployment
spec, HCL form, or config history. Peers are single-id anchors — a whole space,
or a deployment whose space resolves at render time. A space move rewrites
a peer that names the moved deployment to its clone in the same block. Every
policy write is a write operation of the engine, and its block changes the
projection tree where the write changed a rule a node takes. Writes require update
access on the destination's space (destination consent); naming a cross-space
source requires view access on that space; rules whose source and destination
resolve to the same space are rejected as redundant with the same-space
default. The action enum defines `ALLOW` only, and a write with any other
action is rejected (`netpolicy.ValidateShape`). A deny action is not
implemented. Adding one is acceptable; what it means for a node that verifies
its inputs is recorded in
[the trust note](../future-work/user-signed-mutations-and-two-key-secrets.md#deny-rules-and-omission).
The FE presents policies globally on the Network policies page (the edit surface, which
also flags dangling rules referencing deleted entities) and as a derived
read-only view on the deployment inspector.

Rules are distributed as resolved-identity tuples (the `rules` leaves of the
projection tree): the fold renders
each stored peer to `(space, deployment)` wire form, with `deployment = 0`
meaning the whole space. Workers convert the rules when they read the network from the tree and
apply them via `Manager.SetPolicyRules` after topology reconciliation, the
node of the primary among them. The manager merges the rules
matching each locally attached destination into that deployment's `wl_dst`
chain as source-prefix (`/64` space or `/88` deployment) accepts with optional
protocol/port matches. A rule anchored to a deleted entity compiles to
permanently vacant prefixes — fail-closed until cleaned up.

Filter state is re-derived, not persisted: on agent restart the first nftables
reconcile recreates the skeleton and renders only recovered attachments, so
between that reconcile and each container's recovery its set elements are
briefly absent (the same window in which its DNAT rules are republished). Every
attachment create, recover, and teardown triggers a reconcile. Steady-state
reconciles flush and refill the set/map elements, rewrite the DNAT rules only
when their rendered content changed, and rebuild only the `wl_dst` chains whose
rendered rules changed, so the netlink batch stays small under attachment
churn. Any reconcile error marks the skeleton unready — the next attempt (an
immediate caller retry or the scheduled background retry) rebuilds everything
from scratch — and a failed reconcile leaves the previous complete ruleset in
place and fails container setup rather than running an attachment unfiltered.

## Netproxy Services

Node-local network state is deliberately separate from the projection tree,
but the tree is its DNS input. The node's pruned tree carries cross-node routing plus
the DNS catalog for the node's reachability scope: one entry per virtual-mode
deployment with an instance (name, space, deployment id) that a
workload on the node may initiate toward, listing its established ordinals. A
name outside the scope misses upstream, which is accepted. An ordinal is established when it has a target-`RUN_SERVING`
placement, or when a standby+draining pair exists. The promotion is written
in one block, so no store snapshot shows that pair without a serving placement;
the pair rule is defense-in-depth that keeps the render correct against any
writer not routed through the atomic flip. The catalog is deliberately
locality-free —
DNS answers carry no node information and no per-node ordering; locality, like
health, is a load-balancing concern, not a naming one. `netstate.pb`
renders its DNS services and ingress backends from that catalog — the whole
render is a pure function of target state, with runner status not an input.
The catalog is the only source of DNS records: the netstate writer does not
write until the node has read a network from its projection, and an empty catalog renders no services.
Ingress route definitions and the cert bundle still come from the local
placements. Outside the promotion window an ordinal's endpoint is published
exactly when its `/100` route exists, so a name can never resolve to an
address that does not route; a crashed container keeps its records. The
rendered snapshot is
deterministic and duplicate-free: the DNS services and ingress routes an old
and a replacement placement both render are merged with their backends
deduplicated. Ingress backends merge across the placements of one deployment
and never across deployments: a route claimed by two deployments keeps the
backends of the lower deployment id alone, and a passthrough route on a
hostname another deployment serves over HTTPS is dropped the same way.
Validation refuses both, so the render only meets them in claims stored before
2026-11-24.

The agent writes full node-local `WorkerLocalNetState` protobuf snapshots to `/var/lib/opendeploy/netproxy/netstate.pb`. It atomically takes its initial deployment snapshot and subscribes before writing, so a concurrent route or endpoint update cannot be lost during startup. The snapshot contains DNS records and rendered ingress routes. Writes are content-diffed: `netstate.pb` and `certbundle.pb` each carry an independent sequence and are rewritten only when their own rendered content changed, so status heartbeats that change nothing rendered trigger no writes and no nftables reconciliation. Sequences seed at `max(persisted seq, unix-millis)` because netproxy's monotonic gates live in a separate process that survives an agent state-dir wipe. Netproxy watches its directory for the atomic write-rename updates and answers authoritatively for every catalogued name: AAAA records for established virtual endpoints anywhere in the cluster, and an empty `NOERROR` answer (any record type) for a service that exists but has no established ordinal, so `.internal` names of unestablished services are neither leaked upstream nor denied with `NXDOMAIN`. Names not in the catalog are forwarded to the host's upstream resolvers. Resolver discovery ignores loopback stubs that are unreachable from the netproxy namespace and falls back to the systemd-resolved or NetworkManager upstream resolver files. Forwarding is capped at 256 concurrent queries; overload and upstream failure return `SERVFAIL` rather than a cacheable negative answer.

For TLS passthrough, netproxy listens on each rendered ingress TCP host port. It
reads a bounded TLS ClientHello to select an exact SNI route, dials an
established backend's stable inbound address `I`, and relays the bytes unchanged. Connections
without usable SNI, unknown names, malformed ClientHellos, or routes without an
established backend are closed. Backends see netproxy as the peer; PROXY protocol is
not used in v1. The proxy has a 65,536 file-descriptor
limit because every routed connection holds one client and one backend socket.

DNS names are derived from deployment and space identity:

- `{name}.space-{spaceId}.internal` returns the established inbound addresses `I`.
- `{ordinal}.{name}.space-{spaceId}.internal` returns one established inbound address `I`.

Names are normalized to lowercase DNS labels, with underscores converted to dashes.

## Rollover

### Target state

`InstanceTarget` has three runnable states. The node's operator treats
all three identically — they all mean "run this placement" — and every
target-state check in the engine goes through `InstanceTarget.WantsRunning`
rather than comparing against one constant. They differ only in what network
state derives from them:

- `RUN_SERVING` owns the instance's `/100` and its stable inbound address. Exactly one placement per `(deployment, ordinal)` holds it.
- `RUN_STANDBY` is a warming replacement. It owns its own `/120` so its outbound traffic is routable before it ever serves. A lone standby is absent from DNS and ingress backends, because the inbound address does not route to it yet; a standby beside a draining placement of the same ordinal still counts as established, so a render fed by a non-atomic input stream never drops to zero backends across promotion.
- `RUN_DRAINING` is a superseded placement that is still running. It keeps its `/120`, so replies to work already in flight still reach it after `I` has moved.

A replacement is created as `RUN_STANDBY` from its very first write whenever a
serving placement already exists. Creating it as serving, even briefly, would
point the instance's inbound route at a node whose container does not exist yet.

### Same-node rollover

Virtual-mode ROLLOVER on one node uses the route-flip model:

1. The old container keeps the `I` route.
2. The candidate starts in a new netns with `O` preferred and routed, plus `I` configured with `preferred_lft=0` but not routed to it.
3. The candidate signals readiness through the existing Unix readiness socket.
4. The agent replaces the host route for `I` so new inbound traffic reaches the candidate and switches host-port forwarding to the candidate.
5. The old container is stopped and its network state is removed.

This avoids binding conflicts on published ports. Existing TCP connections to the old container can still break on promotion; ingress-level graceful handoff is part of future work.

The routes do not change across a same-node promotion: both placements
already point their `/120` at this node, and the `/100` never moves. No route
leaf of the projection tree changes. The node itself receives the two instance
rows and reads no network, no other node receives anything,
and the drain decision is in force at once, because the block of the flip
changed no route (see [The scheduler in a block](api.md#the-scheduler-in-a-block)). The tree keys the serving route by ordinal and node for this: a
serving flag on each placement would change two leaves on every promotion.

### Cross-node rollover

A replacement on another node is an ordinary placement running a full runner
there, not a rollover candidate. The handoff is driven centrally:

1. The standby starts on the new node. It owns its `/120` immediately, so its outbound traffic is routable, but it does **not** claim `I`.
2. It reports `RUNNING`. The scheduler moves the old placement to `RUN_DRAINING` and the standby to `RUN_SERVING` in one block (`schedulerPass.promote`: both instance updates are in one event of the primary's node), which points the `/100` route at the new node. No snapshot fetched from the store can observe the flip half-applied, so no node's network ever transiently drops the ordinal's `/100` or its DNS record.
3. The scheduler waits for the block of its own decision to be in force — the resulting routes applied by every reporting node whose routes the decision changed — then tells the drained placement to terminate. A timeout backstops a node that is connected but wedged. The barrier gates only the termination, never the flip: every node sends to the new placement as soon as it applies the frame of that block, and a node that fires the backstop early costs stale clients a fast ICMP unreachable on new connections until they catch up (same-node senders only today: the host has no address inside the cluster prefix, so a cross-node error is dropped by the sender's cryptokey routing and the client times out instead; the node address in `docs/future-work/networking.md`, Endpoint selection and health, closes this). A planned refinement for large clusters (membership by apply progress rather than a fixed clock) is recorded in `docs/future-work/networking.md`.

Snapshot atomicity ends at the store: each node receives the instance rows it
hosts, and its runners are notified of each instance on its own, so the
actuators still apply the flip as two steps. The invariant that keeps this
sound is that aggregate views derive from atomic documents — a store snapshot
fetched in one critical section on the primary, the pruned tree of one block
everywhere else — while the per-instance rows only feed actuators, which are intermediate-tolerant by design (a
draining runner keeps its routes; a runner claims `I` only on `RUN_SERVING`).

Claiming `I` locally is gated on target state, not on local readiness: a runner
installs the host route for `I` only once its placement is `RUN_SERVING`
(`Runner.Serve`, which is idempotent). Without that gate the standby would
install a host route for `I` on its own node while the old node still had one,
and traffic originating on each node would reach a different container until the
routes propagated.

If the serving placement dies for good while a standby is warming, the standby
is promoted immediately rather than waiting for a readiness signal that a dead
container will never send.

`O` is not advertised through DNS, endpoints, ingress, or Address references.
It prevents any run's outbound traffic from claiming the stable inbound identity,
not just candidate warmup traffic. Promotion changes only inbound routing and
host-port ownership; the promoted run continues to prefer and route `O` until
that run ends.

## Ingress Shape

The proxy-backed ingress config is separate from raw `port_forwarding`. An
`Ingress` carries the claim fields `hostname` and `listen` beside `config`, a
union of `tls_passthrough` and `https`, each owning its own message:

```js
ingress: [
  {
    hostname: "db.example.com",
    listen: [],                 // empty = every host address of the scheduled node
    config: {tls_passthrough: {container_port: 5432}},   // host_port absent = 443
  },
  {
    hostname: "app.example.com",
    listen: [
      {node: {specific: {node_id: 2}}, addresses: ["203.0.113.10/32"]},
      {addresses: ["0.0.0.0/0"]},   // no node = the scheduled node; every IPv4 address
    ],
    config: {
      https: {
        container_port: 8080,
        path_prefix: "/api",       // "" ≡ "/"; segment-boundary prefix match
        strip_prefix: true,        // sets X-Forwarded-Prefix; no response rewriting
        backend_protocol: "H2C",   // or HTTP1; never unspecified
                                   // max_request_body_bytes absent = unlimited
                                   // flush_interval_ms absent = auto
        cert_source: {acme: {challenge: "HTTP_01"}},   // or {secret: {secret: {secret_id, version}}}; absent = acme
      },
    },
  },
]
```

`listen[].addresses` are `IpPrefix` values (shown here as CIDR strings); an
`IpFilter` and a node's reported addresses use the same `IpPrefix` and
`IpAddress` shapes.

The HCL `network` section is block-form and optional. Virtual mode is the
default, so the renderer emits the block only when it carries the host-mode
opt-out (`mode = "host"`) or ingress routes; `mode = "virtual"` is accepted
but never rendered. `ingress` holds repeated `https`,
`tls_passthrough`, and `port_forward` blocks; ports are always named
`container_port` and `host_port` (`https` has no `host_port`: it is 443).
`listen` is a repeated block inside a route whose attributes default to the
scheduled node and any address:

```hcl
network {
  ingress {
    https {
      hostname          = "api.example.com"
      container_port    = 5001
      cert              = acme()

      listen {
        node    = node("primary")
        address = "203.0.113.10"
      }
    }

    tls_passthrough {
      hostname       = "db.example.com"
      container_port = 5432
      host_port      = 5433
      listen { address = ipv6() }
    }

    port_forward {
      protocol       = "tcp"
      container_port = 5432
      allow          = ["198.51.100.0/24"]
    }
  }
}
```

`node` is `scheduled_node()` (the default: the node the deployment is
scheduled on), `node("name")`, or `any_node()` (every node that can reach the
backend); `address` is an IP or CIDR string, a list of them, `ipv4()`,
`ipv6()`, or `any_address()`. The renderer omits
attributes at their default and emits `listen` blocks only when set. The call
form (`https("host", 8080, {...})`) is not accepted; pasting it produces one
diagnostic naming the block form.

### Listen selectors

Netproxy binds wildcard ports inside its own namespace and never sees the
selectors. The restriction is applied by the agent's nftables DNAT rules,
which match `daddr` against the published addresses instead of `fib daddr type
local`, so a rule for one port can coexist with another listener on the same
port at a different address. Because DNAT is per (address, port), two
hostnames sharing a port on one node share its publish set: restricting one
route's `listen` narrows nothing while another route on the same node and
port stays wide.

Each node states its host address inventory in `NodeReported.host_addresses` in its request for enrolment
(global unicast addresses on interfaces it does not manage: no loopback,
link-local, WireGuard underlay, workload veth, cluster ULA, or IPv4 egress
range) and in a report of the node when a 30-second poll sees a change; the
node of the primary runs the same code. Linux excludes temporary IPv6, deprecated, and tentative addresses before
reporting. The inventory lives in the node row's reported facet (`nodes.host_addresses`) and
shows in the inspector of a node. An empty inventory (an agent that does not report
it yet) is treated as unknown: wildcard selectors publish on every local
address and literal selectors publish their literal.

The default node selector is the scheduled node, so a route follows its
workload: an omitted `node` (or `scheduled_node()`) publishes only on the
node the deployment is scheduled on, and stays there when cross-node dialling
lands. Widening is opt-in through `any_node()`. Ingress is served by the
deployment's own node today: netproxy does not yet dial backends on other
machines, so `node("name")` naming any other node is rejected at create and
update (and flagged in the editor), and `any_node()` is accepted but expands
to the hosting node until cross-node dialling exists, at which point routes
carrying it widen without a config change.

`lib/ingressplan` evaluates every virtual deployment's routes. Both the
save-time validation (`webuihandler`) and the fold of the projection tree call it,
so the answer given at save cannot differ from the publish set distributed to
nodes. Each route expands into selector claims: the node selector intersected
with the nodes that can reach the backend (today the hosting node only), each
address entry of the selector as a set, crossed with the route's ports (443
and 80 for HTTPS; the host port for passthrough). The default selector
bypasses the reachable set and uses the scheduled node directly. An address
entry denotes a set: no entry is every address of the node, `ipv4()` and
`ipv6()` are one family, a CIDR is its range, and a single address is that
address. Two sets intersect when one contains the other; the whole space
intersects everything and the two families never intersect each other.

A claim collides with a platform listener on these sets, on one node and
port, and never on the inventory a node reports today, so a listener on
`10.0.0.1` collides with an omitted selector even on a node without a `10.x`
address. Two deployments collide on the hostname alone, whatever their sets
(see below). The inventory is used only afterwards, to expand the accepted
claims into the publish set. Rules, since 2026-10-07:

- The Web UI listeners (`https_web.listen`, `http_web.listen`, when enabled)
  are reservations on the primary: every address of the node on that port for
  a wildcard listen host, one address otherwise. A candidate claim whose set
  intersects a reservation on the same node and port is an error naming the
  Web UI, whatever its selector. With the default `:443` this means HTTPS
  ingress cannot be placed on the primary while the Web UI binds every
  address; narrowing `https_web.listen` to one address frees the others. A
  settings change whose listeners would intersect a stored claim is rejected.
- Two deployments whose claims share (node, port, hostname) and, for HTTPS,
  the path prefix, collide. Cross-kind hostname claims and `certSource`
  mismatches on one hostname are collisions too. None of the three reads the
  listen sets (since 2026-11-24): netproxy routes on the hostname alone, so a
  second claim on an address the first does not name would still meet it in
  netproxy's tables, pooling its backends with the first deployment's or,
  as passthrough, taking the hostname's connections ahead of the HTTPS route.
  A different path prefix on another deployment's hostname still composes.
  Raw TCP port forwards on an ingress port of the same node collide as well
  (a port forward has no selector and claims every address). At save time
  the candidate is rejected; only the candidate ever receives an error.
- A wildcard, family, or CIDR selector expanding onto a node that hosts
  host-mode deployments produces a warning naming them; their bound ports are
  not visible to the evaluator.

Write-time validation guarantees that stored claims never collide with the
Web UI listeners, or with each other under the rules in force when they were
saved: a deployment save is rejected when its candidate collides with a stored
claim or a reservation, and a listen settings save is rejected when its
listeners would intersect a stored claim. `Result.Excluded` exists for the
settings path alone and is empty on every publish. Two deployments saved
before 2026-11-24 can share a hostname on disjoint listen sets; the evaluator
keeps the lower deployment id's claim, leaves the other unpublished with a
warning on it, and refuses a save of either until one gives the hostname up.

The publisher distributes each node's concrete set as
`ingress_publish` of the node's `self` leaf (`[(address, port)]`, empty address =
every local address). A node normalises it when it reads the tree and applies it
with `network.Manager.SetNetproxyPublish`, which renders one `HostPortRule`
per port with `Dest` set to that port's addresses; the primary applies its
own entry through the same path. `netaudit` parses the `daddr` match
into its DNAT keys so restricted rules audit clean. Warnings and exclusions
are published on the event stream as a sidecar (`EventStreamMsg.ingress_diagnostics`) and shown
in the deployment editor's networking pane.

### Domain policies

Which space may publish which ingress hostname is decided by the cluster's
space domain policies (`SpaceDomainPolicy`, core entity 22, added
2026-11-24). Without them a hostname belonged to whichever deployment
claimed it first, in any space, and a second deployment could take a longer
path prefix under another space's hostname.

A policy is a name, a `disabled` flag, and a rule in the shape of an access
rule: an effect, `allow` or `deny`, and a selector of two positions, `spaces`
(the access `AuthzSpaceSelector`) and `domains` (`DomainSelector`). Each
position sets exactly one list: `exact_…` covers the listed values and
`all_…_excluding` covers everything else, the empty list being the wildcard.
A domain value is a hostname, or `*.` and a hostname for every name below it
at any depth; `*.example.com` does not cover `example.com`.

`lib/domainpolicy.Decide` evaluates one space and hostname: an enabled deny
that matches refuses, otherwise an enabled allow that matches permits, and a
hostname no allow covers is refused. Rules are flat. A narrower allow does
not override a broader deny, so a deny lists the exact names it protects.
Paths are not a selector position: a hostname is one origin whatever paths
are split across it, and two spaces that share a hostname by path are both
listed in one allow.

The policies hold as an invariant over stored state rather than a filter at
publish time, kept by two checks under the write lock:

- A deployment create or update is refused with `403
  ingress_domain_not_allowed` when its space is not allowed one of the
  hostnames in `networking.ingress` (`validateIngressDomains`). The check runs
  on every update kind, and on the clone of a space move against the
  destination space.
  Host-mode specs publish nothing and are not checked.
- A policy create, update, or delete is refused with `409
  space_domain_policy_routes_in_use` when the resulting set would refuse a
  hostname that a deployment holds (`spacedomainpolicies.requireRoutesAllowed`).
  A deployment holds the hostnames of its current version, running or stopped,
  and of every version that an instance which is not final still runs. The
  message lists up to five of them and names the version when it is not the
  current one. Disabling a policy is an update and is checked the same way.

Because both run inside one write operation of the engine, neither can slip past the other, and the
node publisher does not evaluate policies: every route of a current version
and of a version an instance runs is allowed.

Until 2026-12-01 the policy write read current versions only, so a policy
that took a hostname away was accepted while an instance ran an older version
that routed it. That was the last open part of RR-11 in the security
re-review of 2026-11-29.

The policies also decide which node holds the certificate of a hostname. A
node is given the certificate only while it publishes a route of the hostname
(see [ACME certificates](#acme-certificates)), and the certificate is an
internal secret that no user reveals and no deployment binds. Two spaces that
the policies both allow a hostname can publish it on different nodes or under
different path prefixes, and each of those nodes then holds its certificate.
This is accepted position AP-3 in [auth.md](auth.md#accepted-positions). An
administrator who wants the certificate of a hostname kept to one space gives
the hostname to that space.

A cluster starts with `default_ingress_domains`, an enabled allow for every
space and every hostname, so nothing needs configuring before the first
route. The default is in the genesis block of the cluster
([api.md](api.md#the-write-log)) and nothing writes it again, so a deleted
default stays deleted. A cluster that v0.0.640 or an earlier release
installed was given the default by a start of such a release. With the default
in place any space can publish any unclaimed hostname; an operator narrows
that with a deny per protected domain, or replaces the default with exact
allows.

Managing policies is the `domain_policy` access entity kind, checked at the
cluster level (space 0): see [auth.md](auth.md#authz-layer-backendappprimarydomainauthz).
A policy that lists a space by id blocks deleting that space. Issued TLS
names (`issued_tls`) are internal names under the deployment's own space and
are not subject to domain policies.

### HTTPS termination

HTTPS routes are terminated by netproxy and claim TCP 443 plus 80 (HTTP→HTTPS
redirect and ACME HTTP-01 answers). The 443 listener is shared with TLS
passthrough: the ClientHello is peeked once, the SNI hostname selects the kind,
and terminated connections replay the peeked bytes into the local TLS server.
A hello that offers `acme-tls/1` for a hostname with a TLS-ALPN-01 answer is
answered before a route is chosen (see [ACME certificates](#acme-certificates)).
Requests are routed per request on `Host`/`:authority` with
longest-prefix-match — deterministic, no priorities, no regex. Overlapping
prefixes are composition, not collision; exact `(hostname, pathPrefix)`
duplicates and cross-kind hostname claims are rejected at config save, and
`certSource` must match across all routes sharing a hostname on a node. A
known-SNI connection carrying an unknown `:authority` receives 421, which also
defuses HTTP/2 connection coalescing across terminated hostnames. Requests are
proxied with `X-Forwarded-For/Proto/Host` (and `X-Forwarded-Prefix` when
stripping); WebSocket upgrades pass through; SSE and unknown-length responses
flush immediately. Only non-happy responses (status >= 400, backend dial/proxy
errors) are logged.

`backend = "h2c"` routes support full-duplex streaming (e.g. cleanproto bidi
RPCs, gRPC) end to end when the client connects with HTTP/2. The h2c backend
transport pumps the inbound request body through a cancelable pipe: without
it, a backend that half-closes its response while the client keeps the
request stream open deadlocks the raw http2 transport (closing the response
body waits on the request-body write goroutine, which sits in an
uninterruptible read on the inbound body). Covered by
`TestH2CBidiServerHalfClose` and the `proto-stream` e2e cases.

Certificate private keys never enter `netstate.pb`. The agent renders a
separate `certbundle.pb` (0600, atomic write-rename) beside it. netproxy
watches the file and serves from the last bundle it loaded, so TLS survives
agent restarts.

### ACME certificates

A node obtains the certificate of a hostname from the ACME CA. The primary
opens no order and holds no ACME account for an ingress hostname. The Web UI's
own certificate, when its TLS is not self-managed, comes from `autocert` on the
primary, with its account cached in `<DataDir>/.certs`. No order has been made against a
real CA; the VM harness orders from a test CA (see the end of this section).

**The attempt.** Each try is an `AcmeIssuanceAttempt` entity (type 27,
`api-contract/model/acme.proto`, `datamodel/entities/core/acme_issuance_attempt.dm`).
It names the hostname, the attempt number, the method, the initiator node and
the answering nodes. Its states are `Requested`, `ChallengePosted`,
`ChallengeReady`, `Issued` and `Failed`. The primary is the only writer
(`app/primary/domain/acmeissue`, and `state.NodeDisconnected` for the
evaluation that a node's disconnect and eviction run). The primary keeps the last issued attempt and
the last attempt of a hostname, and deletes the older ones in the block that
makes them old.

**The manager.** `acmeissue.Manager` runs on the primary. It wakes on a block
that writes a deployment, an instance, an attempt, a node or a node status,
and at the next due time. For each hostname an ACME route claims
(`Fold.AcmeClaims`):

- It creates an attempt when the hostname has no certificate, or when a third
  of the lifetime of its certificate is left. The answering nodes are the
  nodes that publish the hostname. The initiator is one of those that are
  connected: the initiator of the last certificate for a renewal, and the next
  node in order of id after a failure.
- It fails an open attempt that has had no write for 5 minutes, and one whose
  method the routes no longer state. The failure is a write of the
  operation group of its own, which states the attempt as the manager read
  it ([api.md](api.md#the-one-write)). An attempt that a node wrote since
  then refuses the failure as stale, and the manager reads the attempt
  again at once.
- After a failure it waits 1 minute, 5 minutes, 30 minutes, 2 hours, 6 hours,
  then 24 hours, by attempt number.
- It creates no attempt while the secrets store is locked, and looks again
  each minute.
- It keeps the attempts and the certificate of a hostname that no route
  claims. A route that claims the hostname again is served the certificate
  it has, and a new one is ordered only once a third of its lifetime is
  left. An attempt that is open when the last route goes is failed with no
  delay, since no node answers it.

**The method.** A route states `http-01` (the default) or `tls-alpn-01` in its
`cert_source`. Deployment validation refuses a hostname whose routes state two
methods, in one deployment or across the cluster.

**The node.** `lib/acmenode.Node` runs on every node, the primary's own
included. It acts on the attempts of the node's projection and starts nothing
of its own.

- The initiator of a `Requested` attempt opens an order with its own account
  key, `acme_account.key` in the node's data directory (0600). The key is
  generated at first use and sent nowhere.
- It writes the attempt as `ChallengePosted` with the token and the key
  authorisation, and every answering node receives it in its projection.
- An answering node writes the attempt with a ready entry of its own once
  the net state file with the answer is written. When the entry completes
  the set, the primary writes `ChallengeReady` in an event of its own in
  the same block. The mutation that writes a node's disconnect, and the
  eviction of a node, evaluate the same rule
  (`state.NodeDisconnected`): an attempt whose initiator disconnected
  fails, and an attempt that waited for that node alone becomes ready.
- The initiator asks the CA to validate, generates the certificate key,
  finalises the order and writes the certificate: the chain and the key as
  the value of the secret of the hostname, and the attempt as `Issued`, in
  one write. It writes the attempt as `Failed`, with the reason and the
  retry time, when the order fails.
- A node acts only on attempts an open session delivered. The snapshot of a
  stored projection, which the core hands the reconciler when the primary
  does not answer at agent start, opens no order.

The challenge, the ready entry and the failure are reports: each is one
update of the whole attempt at the version after the one the node's
projection holds, stated over the session of the node in an operation group
of their own ([api.md](api.md#the-reports-of-an-acme-attempt)). The engine
takes a report from a node the attempt names and refuses one that changes
more than the report. The certificate is a write of a group of its own over
the same session
([api.md](api.md#the-certificate-of-an-acme-attempt)). A write that is
stale is made again on the attempt of the next frame.

**The answer.** netproxy serves an HTTP-01 answer at
`/.well-known/acme-challenge/<token>` on port 80. For TLS-ALPN-01 it builds a
self-signed certificate for the hostname with the SHA-256 of the key
authorisation in the critical `acmeIdentifier` extension, and serves it to a
hello on port 443 that offers `acme-tls/1`. An answering node needs no account
key for either.

**The certificate.** The initiator states the chain and the key as the value
of the internal secret `internal.acme.cert.<hostname>` in space 0: a create
for the first certificate of a hostname, and the next version of the secret
for a later one. The same write sets the attempt to `Issued` with a
reference to that version. The engine checks that the chain is for the
hostname and matches the key, seals the value and writes both in one block.
In the same block the primary deletes the attempts of the hostname that the
certificate makes old. A node finds the
certificate of a hostname through its last issued attempt, never by name.
See [secrets.md](secrets.md#space-0) for who may read it.

**The projection.** The attempts are in the `acme` branch of the projection
tree, at `{acme, hostname key, attempts, attempt id}`. A leaf is a
`NodeAcmeAttempt`: the attempt and the version the state holds it at, which
a report of the node states the next of. The hostname key is the
first 8 bytes of the SHA-256 of the hostname. A node takes the branch of each
hostname it publishes (`Fold.AcmeHostnames`): the ACME routes of the
deployment versions assigned to it and of the deployments whose ingress it
publishes. A write under `acme` changes no network state.

**A node without the primary.** A node serves its hostnames from what it holds
on disk.

1. Its core stores the projection (the pruned tree, in the transaction that
   applies it).
2. Its reconciler fetches the certificate secrets the desired state names
   and it lacks, one request for each, when the desired state changes. A
   failed fetch is tried again after 30 seconds. `RenderCertBundle` fetches
   nothing.
3. It replaces the bundle entry of a hostname once it holds the secret of the
   hostname's last issued attempt. Until then the entry stays as it is, and
   the agent reads the bundle at start. An entry no route serves is removed.
4. The retention sweep drops no secret while the node lacks a certificate
   secret the projection names.

A supplied certificate (`cert_source: secret`) takes steps 2 and 3 as well.

**Upgrade.** A hostname whose certificate the primary obtained before this
design (`acme.cert.<hostname>` in the default space) was carried over by the
manager of v0.0.637 and v0.0.638, once the secrets store was unlocked: the
internal secret with the same value and an `Issued` attempt. That step was
removed on 2026-12-02, with v0.0.638 as a required release (see
[api.md](api.md#required-release-v00638)). A secret named
`acme.cert.<hostname>` is an ordinary secret and is never read as a
certificate. A claimed hostname with no attempt gets one in the ordinary way,
and a node orders its certificate.

`OPENDEPLOY_ACME_DIRECTORY` overrides the directory endpoint on a node.
`lib/acmenode/acmetest` is an in-process CA for tests.

The VM harness runs `acmetestd`, the same CA as a command, on the repo mirror
VM. It validates a challenge over the network at the node a hostname is given
to and signs with the harness CA. `testing-vms/e2e/cases/acme.js` orders one
certificate by each method on one node and checks the served chain and the
status in the Web UI. A hostname published on two nodes is covered by the unit
tests of `lib/acmenode` and not by the harness.

**Limits.**

- An account key on a node can outlive the node's membership. An evicted node
  that follows the eviction deletes the key and its certificate bundle. One
  that does not keeps the account, and the CA keeps an authorisation of that
  account valid for a time.
- Two hostnames with the same 8-byte key share a branch of the tree. Each
  node that takes either receives the attempts of both. Nothing detects it.
- A registration from a node that is not the initiator is refused after the
  certificate is parsed, so such a node can tell whether a certificate it
  made up matches the hostname of an attempt.
- A user who gains a route for a hostname sees its attempt at the attempt's
  next write or at the next snapshot of the stream.
- A hostname claimed only by a version that an instance pins is not shown to
  a user, since the visibility rule reads current versions.
- The certificate of a hostname is kept when no route claims it, and no
  request deletes one. A hostname that no route claims again keeps its last
  certificate in space 0 after it has expired.
- The proxy runs the release `software.net` states, which may differ from
  the release of the agent. A proxy older than v0.0.637 does not answer
  TLS-ALPN-01.
- A deployment save that names a space 0 secret as the certificate of a route
  may be refused by the certificate check before the space check.
- There is no "retry now" for a failed attempt.
