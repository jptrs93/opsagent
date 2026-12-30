<script lang="ts">
  import { base } from '$app/paths';
  import CodeBlock from '$lib/CodeBlock.svelte';
  import NetworkDiagram from '$lib/NetworkDiagram.svelte';
  import NodeDiagram from '$lib/NodeDiagram.svelte';
  import {
    serviceEnvironment,
    applicationDial,
    dnsNames,
    ingressListener,
  } from '$lib/networking-snippets';
</script>

<svelte:head>
  <title>Networking — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Networking</h1>
<p class="lead">This page discusses the design of OpenDeploy's networking.</p>

<!-- ============================================================ -->
<section id="goals" class="page">
<h2>Overview</h2>

<p>OpenDeploy connects workloads over a virtual private network. The primary distributes the network map. Workers apply it locally, so existing traffic can continue during a primary outage. Today the participants are cluster nodes and their workloads. A personal device cannot join directly.</p>

<p>Follow a packet through the interactive diagram. The public ingress example shows a planned route from Node A to a backend on Node B. Today the workload and its ingress proxy run on the same node.</p>

<NetworkDiagram />

<p>There is a single cluster-wide virtual private network. Spaces, a partition and trust boundary, own a prefix within the network address space. Each virtual-mode instance has a stable inbound address derived from its space, deployment ID and ordinal. WireGuard tunnels are used to bridge traffic across nodes.</p>

<p>Deployment instances run as containers in their own network namespace, joined to their node's host network namespace by a veth pair. Nodes own a pruned network map, scoped to what instances on that node can reach, and the node's agent programs that map into ordinary Linux routes, WireGuard peers, and nftables rules. The node agent is not on the packet path.</p>

<p>The kernel forwards traffic directly between local workloads or through an encrypted tunnel between nodes. The sending node checks the source address. The receiving node enforces <a href="#policy">network policy</a>. Internet traffic leaves through the hosting node.</p>

<p>The built-in proxy, netproxy, serves public traffic and answers internal DNS queries. Each deployment declares its own ingress routes. Cluster-wide policies govern connections between spaces and who can publish a hostname.</p>

<p>The rest of this page takes each stage in turn: <a href="#addressing">addressing</a>, <a href="#discovery">service discovery and load balancing</a>, <a href="#dns">DNS</a>, <a href="#routing">routing and transport</a>, <a href="#rollover">rollover</a>, <a href="#policy">network policy</a>, <a href="#egress">egress</a>, and <a href="#ingress">ingress</a>.</p>
</section>

<!-- ============================================================ -->
<section id="addressing" class="page">
<h2>Addressing</h2>

<p>The cluster owns one private IPv6 prefix: an RFC&nbsp;4193 unique local address block of length <code class="inl">/48</code>, generated once at install and fixed for the life of the cluster. Every workload address in the cluster lies inside it. The 80 bits below the prefix encode identity, and the layout is fixed:</p>

<figure>
<svg viewBox="0 0 880 150" role="img" aria-label="128-bit address layout: 48-bit cluster prefix, 16-bit space, 24-bit deployment, 12-bit instance ordinal, 28-bit outbound discriminator that is all zeros for inbound addresses.">
  <defs>
    <linearGradient id="gPfx" x1="0" x2="1"><stop offset="0" stop-color="var(--inline-bg)"/><stop offset="1" stop-color="var(--inline-bg)"/></linearGradient>
  </defs>
  <!-- boxes: 840px for 128 bits = 6.5625 px/bit, origin x=20 -->
  <rect x="20"    y="30" width="315"   height="48" fill="var(--inline-bg)" stroke="var(--line)" stroke-width="1.5"/>
  <rect x="335"   y="30" width="105"   height="48" fill="var(--accent-soft)" stroke="var(--accent-line)" stroke-width="1.5"/>
  <rect x="440"   y="30" width="157.5" height="48" fill="var(--accent-soft)" stroke="var(--accent-line)" stroke-width="1.5"/>
  <rect x="597.5" y="30" width="78.75" height="48" fill="var(--ok-bg)" stroke="var(--ok-line)" stroke-width="1.5"/>
  <rect x="676.25" y="30" width="183.75" height="48" fill="var(--warn-bg)" stroke="var(--warn-line)" stroke-width="1.5"/>

  <text x="177.5" y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--sub)">cluster prefix</text>
  <text x="177.5" y="67" font-size="11" text-anchor="middle" class="m svg-sub">48 bits</text>
  <text x="387.5" y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--accent)">space</text>
  <text x="387.5" y="67" font-size="11" text-anchor="middle" class="m svg-sub">16</text>
  <text x="518.75" y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--accent)">deployment</text>
  <text x="518.75" y="67" font-size="11" text-anchor="middle" class="m svg-sub">24</text>
  <text x="636.9" y="46" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--ok)">instance</text>
  <text x="636.9" y="59" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--ok)">ordinal</text>
  <text x="636.9" y="72" font-size="11" text-anchor="middle" class="m svg-sub">12</text>
  <text x="768.1" y="46" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--warn)">outbound discriminator</text>
  <text x="768.1" y="59" font-size="11" text-anchor="middle" class="svg-sub">all zeros for inbound addresses</text>
  <text x="768.1" y="72" font-size="11" text-anchor="middle" class="m svg-sub">28</text>

  <!-- prefix boundary ticks -->
  <g class="m" font-size="11" fill="var(--sub)">
    <line x1="335" y1="78" x2="335" y2="96" stroke="var(--line)"/>
    <text x="335" y="112" text-anchor="middle" class="svg-sub">/48</text>
    <line x1="440" y1="78" x2="440" y2="96" stroke="var(--line)"/>
    <text x="440" y="112" text-anchor="middle" class="svg-sub">/64</text>
    <line x1="597.5" y1="78" x2="597.5" y2="96" stroke="var(--line)"/>
    <text x="597.5" y="112" text-anchor="middle" class="svg-sub">/88</text>
    <line x1="676.25" y1="78" x2="676.25" y2="96" stroke="var(--line)"/>
    <text x="676.25" y="112" text-anchor="middle" class="svg-sub">/100</text>
    <line x1="860" y1="78" x2="860" y2="96" stroke="var(--line)"/>
    <text x="860" y="112" text-anchor="middle" class="svg-sub">/128</text>
  </g>
  <text x="335" y="136" font-size="11" text-anchor="middle" class="svg-sub">cluster</text>
  <text x="440" y="136" font-size="11" text-anchor="middle" class="svg-sub">space</text>
  <text x="597.5" y="136" font-size="11" text-anchor="middle" class="svg-sub">deployment</text>
  <text x="676.25" y="136" font-size="11" text-anchor="middle" class="svg-sub">instance</text>
</svg>
<figcaption>The address layout. Each prefix boundary is a level of identity, and routes and policy rules are prefixes at these boundaries.</figcaption>
</figure>

<p>Today each deployment has one ordinal, zero. This example illustrates the planned layout for three ordinals in the global space (ID 1), with cluster prefix <code class="inl">fd11:2233:4455::/48</code> and deployment ID 42 (2a in hex).</p>

<table>
  <thead><tr><th>Address</th><th class="mono f-id">space</th><th class="mono f-id">deployment</th><th class="mono f-ord">ordinal</th><th>Written out</th></tr></thead>
  <tbody>
    <tr><td class="nw">Inbound, ordinal 0</td><td class="mono">0001</td><td class="mono">00002a</td><td class="mono">000</td><td class="mono"><span class="f-pfx">fd11:2233:4455</span>:<span class="f-id">0001:0000:2a</span><span class="f-ord">00</span>:<span class="f-ord">0</span><span class="f-disc">000:0000</span></td></tr>
    <tr><td class="nw">Inbound, ordinal 1</td><td class="mono">0001</td><td class="mono">00002a</td><td class="mono">001</td><td class="mono"><span class="f-pfx">fd11:2233:4455</span>:<span class="f-id">0001:0000:2a</span><span class="f-ord">00</span>:<span class="f-ord">1</span><span class="f-disc">000:0000</span></td></tr>
    <tr><td class="nw">Inbound, ordinal 2</td><td class="mono">0001</td><td class="mono">00002a</td><td class="mono">002</td><td class="mono"><span class="f-pfx">fd11:2233:4455</span>:<span class="f-id">0001:0000:2a</span><span class="f-ord">00</span>:<span class="f-ord">2</span><span class="f-disc">000:0000</span></td></tr>
    <tr><td class="nw">Service</td><td class="mono">0001</td><td class="mono">00002a</td><td class="mono">fff</td><td class="mono"><span class="f-pfx">fd11:2233:4455</span>:<span class="f-id">0001:0000:2a</span><span class="f-ord">ff</span>:<span class="f-ord">f</span><span class="f-disc">000:0000</span></td></tr>
  </tbody>
</table>

<p><strong>Planned.</strong> The design sets aside the top ordinal, 4095, for a <a href="#discovery">service address</a>. The current scheduler and network do not offer this address. Use ordinal zero to reach a deployment today.</p>

<p>The placement and run fields distinguish overlapping instances and restarts. They have 20 and 8 bits respectively. They can wrap, so the node checks for live address collisions.</p>

<h3>Outbound addresses</h3>

<p>Each virtual-mode run has an outbound address alongside its stable inbound address. It shares the instance's prefix, and the 28 discriminator bits, which are all zeros in the inbound address, hold a value unique to the placement and run number. The kernel prefers it for connections the container opens, so it is the address other services see when this instance connects to them. It is never published: not in DNS, and not through config references. It lies in the same deployment prefix as the inbound address, so policy rules cover both without distinguishing them.</p>

<p>The pattern exists because during a zero-downtime upgrade, two containers for the same instance ordinal run at once, and each needs its own address for the replies to the connections it opens. How the switch between them happens is described under <a href="#rollover">Rollover</a>.</p>

<h3>What the container sees</h3>

<p>A container has one interface, <code class="inl">eth0</code>, the container end of a veth pair whose other end is on the node. Listing its addresses shows four. Two are the cluster addresses above. The other two exist only to get packets to the node and out to the internet.</p>

<table>
  <thead><tr><th>Address</th><th>Used for</th></tr></thead>
  <tbody>
    <tr>
      <td><strong>Outbound address</strong><br><span class="sub">cluster IPv6, <code class="inl">/128</code></span></td>
      <td>The default IPv6 source for new connections. A process can also bind a source address explicitly.</td>
    </tr>
    <tr>
      <td><strong>Inbound address</strong><br><span class="sub">cluster IPv6, <code class="inl">/128</code>, flagged <code class="inl">deprecated</code></span></td>
      <td>What other deployments, DNS answers, and ingress backends dial to reach this instance. A TCP connection accepted on this address keeps it for replies. See the <a href="#discovery">UDP binding guidance</a>.</td>
    </tr>
    <tr>
      <td><strong>Link-local address</strong><br><span class="sub"><code class="inl">fe80::/64</code>, generated by the kernel</span></td>
      <td>Reaching the node, which answers as <code class="inl">fe80::1</code> on its end of the veth. The IPv6 default route points there, and it is the same in every container whatever node or space it is in.</td>
    </tr>
    <tr>
      <td><strong>IPv4 address</strong><br><span class="sub"><code class="inl">10.201.0.0/16</code>, one <code class="inl">/30</code> per container</span></td>
      <td>IPv4 <a href="#egress">egress</a> and published IPv4 ports, with the IPv4 default route pointing at the node's end of the <code class="inl">/30</code>. Nodes reuse the same range. It does not carry traffic between workloads.</td>
    </tr>
  </tbody>
</table>

<p>The routing table is as small as the address list. There is one default route per family, both via the node, and no route for the cluster prefix or the space prefix. The container cannot tell which destinations are on its own node and which are elsewhere; it hands every packet to the node and the node's routes decide.</p>

<p>The resolver in <code class="inl">/etc/resolv.conf</code> is the inbound address of the node's built-in DNS service, which is derived like any other address.</p>

<div class="callout">
  <div class="k">Why not a prefix per node?</div>
  <p>The usual alternative gives each node its own prefix and allocates an address per placement, the way Kubernetes hands each node a pod range. Routing then aggregates: one route per node, and the routing table never changes when workloads are scheduled. Deriving addresses from identity gives that up, and gets the following in return.</p>
  <ul>
    <li><strong>No IPAM.</strong> There is no allocator to run, back up, or reconcile after a crash. Two nodes can never disagree about which address belongs to which instance.</li>
    <li><strong>Addresses survive everything but identity changes.</strong> The planned move between nodes preserves the inbound address. The space is part of the address, and a deployment keeps its space for life. A move to another space therefore creates a new deployment, with a new id and a new address, and deletes the old one. It is a deliberate migration between security domains: the deployment is stopped first, and every reference to it is rewritten in the same write.</li>
    <li><strong>Every address is self-describing.</strong> A workload address identifies a space, deployment and ordinal. An outbound address also encodes the placement and run slots.</li>
    <li><strong>Policy compiles to prefixes.</strong> "Same space" is one <code class="inl">/64</code> match. "This deployment" is one <code class="inl">/88</code> match. There is no identity table to distribute.</li>
  </ul>
  <p><strong>Route count grows with the number of visible placements.</strong> Each node needs routes for the placements it can reach and corresponding prefixes for its WireGuard peers. A policy can bring more spaces into a node’s map even if it only authorises connections to a single deployment.</p>
  <p>The per-node prefix model pays in the other currency: an allocator to run and back up, addresses that change whenever an instance moves, and an identity table that policy and packet captures need before an address means anything.</p>
</div>
</section>

<!-- ============================================================ -->
<section id="discovery" class="page">
<h2>Service discovery and load balancing</h2>

<p>Modern software systems often have many internal services, most of which must talk to each other. That raises three concerns:</p>

<ol>
  <li>How does one service know where to reach another?</li>
  <li>When the target service has several instances, how is traffic distributed across them?</li>
  <li>When a target instance is redeployed to a different node, some routing configuration somewhere must change. How is that done?</li>
</ol>

<p>The traditional answer is DNS. Each service has a stable name such as <code class="inl">payments-api</code>, the connecting code refers to that name, and a DNS lookup at connection time resolves it to an IP address or a set of them. The instance addresses underneath can then be ephemeral and change on every redeployment, which is how Kubernetes treats pod addresses. When they change, the DNS server is updated and new queries return the new addresses. OpenDeploy ships a DNS implementation, but it does not use DNS to answer these concerns, for two reasons:</p>

<ul>
  <li>DNS is not suited to frequent change. Its propagation is lazy and passes through caches outside the cluster's control.</li>
  <li>A string name is useful at the level where humans write configuration. It does not need to be part of the routing information that must change and propagate when an instance moves.</li>
</ul>

<p>OpenDeploy's philosophy is that these concerns belong lower in the networking stack, and that one service talking to another is a dependency that should be captured up front as part of the cluster state. The encouraged approach is to put the target's address in an environment variable in your deployment configuration:</p>

<CodeBlock code={serviceEnvironment} language="hcl" title="Target address in an environment variable" />

<p>Your application then connects to that address directly, skipping DNS completely:</p>

<CodeBlock code={applicationDial} language="typescript" title="Connecting from application code" />

<p>The reference is recorded as a dependency, so <code class="inl">payments-api</code> cannot be deleted or changed in a way that would break it. Because deployment addresses are deterministic and static, the application's view is the same whatever the instance placement. Routing changes happen transparently underneath, as updates to the host routing tables on the nodes that can reach the instance, as described under <a href="#routing">Routing and transport</a>. <a href="#dns">DNS</a> covers the cases where a runtime lookup is needed.</p>

<p>Use <a href="{base}/reference/deployment/#env-vars"><code class="inl">own_address()</code></a> to give a virtual-mode workload its own stable inbound address. For UDP, bind the server to this address or reply from the address that received the datagram. A wildcard-bound server can otherwise reply from its outbound address, and a connected client will discard that reply.</p>

<h3>Load balancing <span class="pill p-plan">planned</span></h3>

<p>A direct address always names one ordinal. The planned service address lets the sender’s node select a serving ordinal for each new connection. The sender will exclude peers it cannot reach using local observations. Two mechanisms handle different types of connections.</p>

<ol>
  <li><strong>Connect hook.</strong> A cgroup hook on the <code class="inl">connect()</code> call rewrites the destination from the service address to the inbound address of the selected instance before any packet exists. The socket holds the decision, nothing is tracked per packet, and the choice dies with the socket. This is the preferred mechanism wherever the host can see the syscall.</li>
  <li><strong>DNAT.</strong> For connections the hook cannot see, such as VM-isolated runtimes and unconnected UDP, an nftables rule on the sender's node rewrites the first packet of the flow in the same way, and conntrack applies that choice to the rest of the flow.</li>
</ol>

<p>Only traffic still addressed to the service needs the second step. The service address never crosses the tunnel. The receiver sees ordinary instance addresses and applies the same policy as for direct traffic. An optional HTTP proxy could make a new choice for each request and support retries and traffic splitting.</p>

<p>The hosting node will make the inbound address reachable once the instance is ready and withdraw it on exit. The aim is to fail a connection quickly so the caller can retry another endpoint. Today readiness signalling applies to rollover candidates. The primary uses worker reports for scheduling. It does not broadcast a cluster-wide health list.</p>
</section>

<!-- ============================================================ -->
<section id="dns" class="page">
<h2>DNS</h2>

<p>For virtual networking, the node’s DNS catalogue lists services by deployment and space. The service name returns the inbound addresses of serving ordinals. The second form selects one ordinal.</p>

<CodeBlock code={dnsNames} language="text" title="Internal DNS names" />

<p>For example, <code class="inl">Reports__API</code> in space 2 becomes <code class="inl">reports-api.space-2.internal</code>. See the <a href="{base}/reference/deployment/#identity">deployment naming rules</a>.</p>

<p>A known service with no serving ordinal returns an empty answer. A name absent from this node’s catalogue returns “no such name”. Workloads on a node share its catalogue. A lookup can succeed even when the caller cannot reach the service or the process has crashed. Internal names stay inside the cluster. Other queries go to the node’s upstream resolvers.</p>
</section>

<!-- ============================================================ -->
<section id="routing" class="page">
<h2>Routing and transport</h2>

<p>The OpenDeploy agent runs in the node's host network namespace, where the underlay interface exists. The diagram below illustrates the components it programs there and the paths packets take through them.</p>

<NodeDiagram />

<div class="callout">
  <div class="k">Host mode is the escape hatch</div>
  <p>In rare cases you may want to run a workload container directly in the host network namespace. A <code class="inl">host</code> networking mode exists for this, beside the default <code class="inl">virtual</code> mode that the rest of this page assumes. Creating or editing a deployment in host mode requires additional permissions.</p>
</div>

<p>Each worker receives the peers and routes selected for its workloads, including the return paths for allowed connections. Workers exchange traffic directly over WireGuard. Their underlay endpoints must be reachable from one another. Only public keys enter the map. Changing the tunnel topology would leave workload addresses intact.</p>
</section>

<!-- ============================================================ -->
<section id="rollover" class="page">
<h2>Rollover</h2>

<p>A rollover replaces a running instance with a new one without changing its inbound address. Because the address is a function of identity, not of the container, the replacement inherits it by definition. The only question is when inbound traffic switches, and that is a route flip.</p>

<p><strong>A running placement has one of three network roles.</strong> The node's operator treats all three as "run this placement". They differ only in the network state that derives from them.</p>

<table>
  <thead><tr><th>State</th><th>Owns</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td><strong>Serving</strong></td><td>The instance's <code class="inl">/100</code> and its inbound address</td><td>Exactly one placement per instance holds this.</td></tr>
    <tr><td><strong>Standby</strong></td><td>Its own <code class="inl">/120</code></td><td>A warming replacement. Its <a href="#addressing">outbound address</a> is routable before it serves. It is absent from DNS and ingress because the inbound address does not route to it yet.</td></tr>
    <tr><td><strong>Draining</strong></td><td>Its own <code class="inl">/120</code></td><td>A superseded placement still running. Replies to work already in flight still reach it after the inbound address has moved.</td></tr>
  </tbody>
</table>

<p>A replacement is created as standby from its very first write whenever a serving placement already exists. Creating it as serving, even briefly, would point the inbound route at a node whose container does not exist yet.</p>

<h3>Same-node rollover</h3>

<ol>
  <li>The old container keeps the inbound route.</li>
  <li>The candidate starts in a new namespace with its own outbound address routed, and the inbound address configured but not routed to it.</li>
  <li>The candidate signals readiness.</li>
  <li>The agent flips the host route for the inbound address to the candidate and moves host-port forwarding across.</li>
  <li>The old container is stopped and its network state removed.</li>
</ol>

<p>For two virtual-mode instances the serving node stays the same. The local route changes, while other nodes keep routing the stable inbound address to the same host. Established TCP connections to the old container can break. Holding new ingress requests during the switch is planned.</p>

<h3>Cross-node rollover <span class="pill p-plan">planned</span></h3>
<p>The current scheduler replaces a workload on its assigned node. The following sequence describes a future move between nodes.</p>

<ol>
  <li>The standby starts on the new node. It owns its <code class="inl">/120</code> immediately, so its outbound traffic is routable, and it does not claim the inbound address.</li>
  <li>The standby reports readiness. The scheduler moves the old placement to draining and the standby to serving in one atomic commit. The map re-renders with the <code class="inl">/100</code> pointing at the new node. No snapshot can observe the flip half-applied, so no rendered map ever drops the instance's route or its DNS record.</li>
  <li>The primary tracks the connected workers that received the withdrawn target. Each releases its wait when it reports applying the new network or disconnects. The scheduler can terminate the draining instance when the wait set is empty or the drain deadline expires.</li>
</ol>

<p>Only the serving placement can claim the inbound route. Otherwise the two nodes could each deliver local traffic to a different instance during warmup.</p>

<h3>Multi-instance rollover <span class="pill p-plan">planned</span></h3>

<p>A deployment with several instances rolls one ordinal at a time behind its endpoint set. An ordinal is marked draining, drops out of DNS and balancing, and the remaining instances carry load. The replacement starts, reaches ready, and is marked serving before the next ordinal begins. A new version that never reaches ready halts the rollout with the remaining old instances serving; there is no automatic rollback. Surge mode applies the single-instance candidate flow per ordinal, so it is the same primitive.</p>
</section>

<!-- ============================================================ -->
<section id="policy" class="page">
<h2>Network policy</h2>

<p>A space is a trust boundary within the shared network. The global space is a destination for shared services. For example, a workload in production can call a service in global by default. A new connection from global to production needs an explicit allow. Replies to the original connection are already permitted.</p>

<table>
  <thead><tr><th>Traffic</th><th>Default</th></tr></thead>
  <tbody>
    <tr><td>Between deployments in the same space</td><td><span class="pill p-ok">allowed</span></td></tr>
    <tr><td>To a deployment in the global space</td><td><span class="pill p-ok">allowed</span></td></tr>
    <tr><td>Any workload to internal DNS</td><td><span class="pill p-ok">allowed</span></td></tr>
    <tr><td>Any workload to the external network</td><td><span class="pill p-ok">allowed</span></td></tr>
    <tr><td>Other new connections between spaces</td><td><span class="pill p-no">dropped</span></td></tr>
  </tbody>
</table>

<p>A <a href="{base}/reference/network-policy/">network policy</a> allows new connections in one direction. It can name whole spaces or individual deployments and restrict the protocol and port. Removing an allow affects new connections. Established flows can continue.</p>

<h3>Three enforcement layers</h3>

<p><strong>Source anti-spoofing at the attachment boundary.</strong> A packet entering the host from a workload's veth may carry only that run's inbound or outbound address as its source. Anything else is dropped and counted. This is the root of trust for every other rule: policy matches on source address, so source address must be enforced, not assumed. Relying on replies to spoofed packets going astray is not enough: UDP needs no reply, audit records must attribute correctly, and an allow list keyed on source address must not be forgeable.</p>

<p><strong>A closed edge towards the node's other interfaces.</strong> A packet reaches a workload address from a workload's veth, from the WireGuard device or through a port the node publishes. The node drops every other packet addressed to a workload, and every packet from another interface whose source is a workload address. A machine on the same link as the node can therefore use a published port and nothing else. It cannot route to a workload address through the node, and it cannot pass as a workload by choosing its source. The rule covers the cluster prefix and the machine-local IPv4 range.</p>

<p><strong>Destination policy before delivery.</strong> The host checks a new connection against the defaults above and the explicit allows for the destination workload. System traffic such as internal DNS has its own rules.</p>

<div class="callout">
  <div class="k">Policy evaluates once, at the destination</div>
  <p>For a cross-node packet the sender checks the source before it enters WireGuard. After decryption, the destination applies the same workload policy as for a local connection.</p>
</div>

<p>Policy matches the space prefix (<code class="inl">/64</code>) or deployment prefix (<code class="inl">/88</code>). Both inbound and outbound addresses fall under the same rule.</p>

<p>The primary delivers resolved policy rules in the node projection. Workers apply them without restarting workloads.</p>

<h3>The attachment boundary and runtimes <span class="pill p-plan">planned</span></h3>

<p>Today the host configures both addresses and prefers the outbound one for new connections. The planned attachment rule will also handle a workload that initiates a connection using its inbound address. The host will translate that source to the run’s outbound address so replies return to the right run during rollover. Replies to inbound connections must keep the address the client dialled.</p>

<p>A future VM runtime would attach the guest to the same routed network. The host would still own policy, source checks and route changes.</p>
</section>

<!-- ============================================================ -->
<section id="egress" class="page">
<h2>Egress</h2>

<p>Egress is open by default. The policy boundary governs who may reach a workload and never where a workload may connect to. How a connection leaves depends only on where it is going.</p>

<table>
  <thead><tr><th>Destination</th><th>Path</th></tr></thead>
  <tbody>
    <tr>
      <td>Another deployment</td>
      <td>Routed natively over the virtual private network, on the node or through the WireGuard transport. No translation. The receiver sees the sender's real address, which is what policy matches on.</td>
    </tr>
    <tr>
      <td>The external network</td>
      <td>Masqueraded through the node. IPv6 leaves from the outbound address and IPv4 from the container's machine-local address, and in both cases external services see the node's own address for that family.</td>
    </tr>
  </tbody>
</table>

<p>The virtual private network's addresses are not routable on the public internet, so the node translates both families at its uplink. A node without a global IPv6 address has no IPv6 egress path, and dual-stack clients fall back to IPv4. DNS for external names is forwarded to the node's upstream resolvers.</p>

<p><strong>IPv4 is local to the host.</strong> There is deliberately no IPv4 path between workloads. Service-to-service traffic is IPv6 on the virtual private network, where addresses are stable and policy applies, and the firewall closes the IPv4 range to workload-to-workload traffic so that the invariant cannot be bypassed.</p>
</section>

<!-- ============================================================ -->
<section id="ingress" class="page">
<h2>Ingress</h2>

<p>The Rust core exposes services in two ways. A deployment can forward raw ports. A separate Ingress publishes one hostname through the proxy. The proxy reconciles the latest version even while an older deployment version is serving. Editing a route does not trigger a workload rollout.</p>

<table>
  <thead><tr><th>Mechanism</th><th>Layer</th><th>What it does</th></tr></thead>
  <tbody>
    <tr><td class="mono">port_forward</td><td>Raw TCP/UDP</td><td>Maps a host port straight to a container port with an nftables DNAT rule, optionally restricted to an allow list of source addresses. For non-HTTP protocols.</td></tr>
    <tr><td class="mono">tls_passthrough</td><td>TLS, routed by SNI</td><td>The built-in proxy reads the hostname from the TLS handshake and relays the raw stream to the container without decrypting it. Many hostnames share one port; the service owns its own certificate.</td></tr>
    <tr><td class="mono">https</td><td>HTTP, terminated</td><td>The proxy owns TLS with automatic certificates, routes by hostname and longest path prefix, and redirects HTTP to HTTPS. Port 443 is shared with passthrough; the hostname in the handshake selects which handling applies.</td></tr>
  </tbody>
</table>

<p>One node publishing the hostname opens the ACME order with its own account. The primary records the attempt and distributes the challenge answer to the publishers. The issuer waits for each publisher to report that it serves the answer before requesting validation.</p>
<p>The issuer encrypts the private key under the <a href="{base}/design/values-and-assets/#custody">custody of the ingress scope</a>. The issued attempt pins the exact internal secret version. Only current publishers can request it for ingress. Users and deployments cannot reveal it. Each publisher supplies its proxy with a restricted key bundle and can continue serving the installed certificate while disconnected.</p>

<h3>Listen selectors</h3>

<p>The Rust core accepts the placement node, implicitly or by ID. An empty listener list publishes on all addresses. A listener with no prefixes also selects all addresses. Otherwise the worker publishes on the union of matching reported addresses. With no matches the worker receives neither the route nor access to its certificate.</p>

<p>Hostnames sharing a port on one node need the same address selectors. After destination address translation, the proxy cannot distinguish which local address accepted a connection. Check the actual bindings when changing interfaces.</p>

<CodeBlock code={ingressListener} language="hcl" title="Released HCL listener syntax" />

<p>The primary rejects a selector that overlaps a Web UI or cluster listener. A wildcard on a reserved port also conflicts.</p>

<h3>Multi-node ingress <span class="pill p-plan">planned</span></h3>

<p>Ingress backends come from the node's DNS catalog and can live on any node. The proxy dials a backend on another node over the virtual private network, so a route with <code class="inl">any_node()</code> publishes on every node that can reach its backend without a config change. Public DNS holds one record per ingress node, and DNS round robin is the availability model. Floating addresses and managed-DNS health checks are underlay concerns and stay out of scope. Serving the Web UI through the same proxy is also planned. Today the primary serves it on its public listener.</p>
</section>
