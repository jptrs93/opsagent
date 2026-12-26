<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { deploymentType, ingressType, fullExample, minimalExample, listenExamples, gpuExample } from '$lib/deployment-reference-snippets';
  import { hostMode } from '$lib/networking-snippets';
  import { base } from '$app/paths';

  const functionSignatures = `// References, resolved by display name when the deployment is saved
space(name: string) -> Space.id
node(name: string) -> Node.id
deployment(space: string, name: string) -> Deployment.id
secret(space: string, path: string, version: ?u32) -> SecretRef
plain_value(space: string, path: string, version: ?u32) -> PlainValueRef
asset(space: string, path: string, version: ?u32) -> AssetRef
address(space: string, deployment: string) -> AddressEnv
own_address() -> OwnAddressEnv

// Mount sources
default_volume() -> MountSource
host_path(path: string) -> MountSource
mount(source: MountSource, path: string, options: ?MountOptions) -> Mount

// Ingress
acme(challenge: ?string) -> AcmeCertSource
scheduled_node() -> ListenNode
any_node() -> ListenNode
any_address() -> ListenAddress
ipv4() -> ListenAddress
ipv6() -> ListenAddress
`;
</script>

<svelte:head>
  <title>Deployment — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Deployment</h1>
<p class="lead">A deployment defines a workload, its scheduling, environment and networking. In the Rust core, a separate <a href="#ingress">Ingress</a> publishes each hostname.</p>

<!-- ============================================================ -->
<section id="type" class="page">
<h2>Type definition</h2>
<p>This is the target model. The HCL examples below use the released configuration syntax. The current editor expresses shared memory in KiB. The model uses bytes.</p>

<CodeBlock code={deploymentType} language="typedef" title="Deployment" />
</section>

<!-- ============================================================ -->
<section id="code" class="page">
<h2>Configuration code</h2>

<p>Every block and field, with the defaults in comments. Only the identity, the source, and the scheduling block are required; the minimal form follows, and the rest of this page takes each block in turn.</p>

<CodeBlock code={fullExample} language="hcl" title="Every block" />

<CodeBlock code={minimalExample} language="hcl" title="Minimal deployment" />
</section>

<!-- ============================================================ -->
<section id="identity" class="page">
<h2>Identity</h2>

<p>The space and name identify a deployment in references. Two deployments can have the same name in different spaces. Within one space, a deployment keeps its name even when stopped. Deleting it frees the name.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">name</td><td>string</td><td>required</td><td>Use 1 to 63 ASCII letters, digits, hyphens or underscores. Start and end with a letter or digit. The original spelling is preserved. DNS and uniqueness within the space use the lowercase name with each run of hyphens and underscores replaced by one hyphen. Immutable after creation.</td></tr>
    <tr><td class="mono">space</td><td><code class="inl">space("name")</code></td><td>required</td><td>The space the deployment belongs to. Immutable after creation: an update that names another space is refused. See <a href="#space-move">move to another space</a>.</td></tr>
  </tbody>
</table>
</section>

<!-- ============================================================ -->
<section id="source" class="page">
<h2>container.source</h2>

<p>The source block holds exactly one of two variants. Both produce a container image; the version is part of the variant, not a separate attribute.</p>

<h3>remote_image</h3>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">image</td><td>string</td><td>required</td><td>A full image reference, <code class="inl">repository:tag</code> or <code class="inl">repository@sha256:…</code>. The tag or digest is the version and is required while the deployment is running.</td></tr>
  </tbody>
</table>

<h3>nix_image_build</h3>

<p>The agent clones the repository at the commit, runs the flake build in an isolated build container, and ingests the resulting image.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">repo</td><td>string</td><td>required</td><td>The git repository, for example <code class="inl">github.com/acme/payments</code>. Private repositories use the node's configured GitHub token.</td></tr>
    <tr><td class="mono">flake</td><td>string</td><td>required</td><td>Path to a <code class="inl">flake.nix</code> relative to the repository root, staying inside it.</td></tr>
    <tr><td class="mono">target</td><td>string</td><td>the flake's default output</td><td>A local flake selector beginning with <code class="inl">.#</code>, such as <code class="inl">.#image</code>.</td></tr>
    <tr><td class="mono">version</td><td>string</td><td>required while running</td><td>A full 40-character commit sha. The primary verifies that the commit exists and contains the flake before accepting a running deployment.</td></tr>
  </tbody>
</table>
</section>

<!-- ============================================================ -->
<section id="process" class="page">
<h2>container.process</h2>

<p>Overrides for how the image's process starts. The whole block is optional, and every field defaults to what the image declares.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">user</td><td>string</td><td>the image's user</td><td>The user the process runs as: a numeric <code class="inl">uid</code> or <code class="inl">uid:gid</code>, or a name from the image's own <code class="inl">/etc/passwd</code>. It never refers to an account on the node. This user owns the default volume. A name the image does not have stops the container from starting, and the instance shows as crashed with the note that the agent could not start it.</td></tr>
    <tr><td class="mono">command</td><td>list of strings</td><td>the image's entrypoint</td><td>Replaces the entrypoint and arguments. Empty strings are dropped.</td></tr>
    <tr><td class="mono">working_dir</td><td>string</td><td>the image's working directory</td><td>Replaces the working directory.</td></tr>
  </tbody>
</table>
</section>

<!-- ============================================================ -->
<section id="env-vars" class="page">
<h2>container.env_vars</h2>

<p>Each variable maps to a quoted string or one of the functions below. The worker obtains pinned inputs for the assigned workload and can reuse a locally encrypted copy after a restart. The running application can read the <a href="{base}/design/values-and-assets/#custody">secret</a>.</p>

<table>
  <thead><tr><th>Value</th><th>Resolves to</th><th>Notes</th></tr></thead>
  <tbody>
    <tr><td class="mono">"text"</td><td>The literal text.</td><td></td></tr>
    <tr><td class="mono">secret("space", "folder/name"[, version])</td><td>The secret's content.</td><td>The space must be the deployment's own or the global space. Without a version the latest at save time is pinned.</td></tr>
    <tr><td class="mono">plain_value("space", "folder/name"[, version])</td><td>The plain value's content.</td><td>Same locality and pinning rules as secrets.</td></tr>
    <tr><td class="mono">asset("space", "folder/key"[, version])</td><td>The path of the asset inside the container.</td><td>The asset is mounted read-only under <code class="inl">/opendeploy-env-assets</code> and the variable holds its path.</td></tr>
    <tr><td class="mono">address("space", "deployment")</td><td>The target's inbound IPv6 address.</td><td>The target must be in virtual mode and in the deployment's own or the global space, and cannot be the deployment itself. The reference is recorded as a dependency: the target cannot be deleted or switched to host mode while it exists. A <a href="#space-move">move</a> of the target rewrites the reference to the new deployment.</td></tr>
    <tr><td class="mono">own_address()</td><td>This instance’s stable inbound IPv6 address.</td><td>Requires virtual networking. Uses the receiving instance’s ordinal and creates no dependency on another deployment.</td></tr>
  </tbody>
</table>

<p>In the target model, creating or updating a deployment requires view access to every secret, plain value and asset in the proposed spec, even when a pin stays unchanged. Pinning needs <code>secret.view</code> only. Reading the secret directly requires <code>secret.reveal</code>. Removing a pin needs no access to that file.</p>

<p>A reference without a version is resolved when the config is saved and stored pinned to the version that was newest then, so a saved config is always reproducible: a later version of a secret does not reach the container until the config is saved again. The editor hides the number while the pinned version is still the newest and shows it, as <code class="inl">secret("prod", "db/password", 3)</code>, once a newer one exists. The variable <code class="inl">OPENDEPLOY_READINESS_SOCK_PATH</code> is reserved when the upgrade strategy is rollover.</p>
</section>

<!-- ============================================================ -->
<section id="mounts" class="page">
<h2>container.mounts</h2>

<p>A list of <code class="inl">mount(source, "/container/path"[, options])</code> calls. Every container path must be a clean absolute path other than root. The source decides what is mounted and which options apply.</p>

<table>
  <thead><tr><th>Source</th><th>Mounts</th><th>Options</th><th>Notes</th></tr></thead>
  <tbody>
    <tr><td class="mono">default_volume()</td><td>The deployment's persistent volume, created on the node the first time it runs.</td><td>none</td><td>At most one, and the only place the volume's path is set. Omitting it disables the volume. The conventional path is <code class="inl">/data</code>. Writable. The volume is deleted with the deployment, and a <a href="#space-move">move</a> keeps it.</td></tr>
    <tr><td class="mono">asset("space", "folder/key"[, version])</td><td>One versioned file.</td><td><code class="inl">executable = true</code></td><td>Read-only, or read-and-execute with the option. Same locality and pinning rules as asset env vars.</td></tr>
    <tr><td class="mono">deployment("space", "deployment")</td><td>Another deployment's default volume.</td><td><code class="inl">read_only = true</code></td><td>The other deployment must run on the same node and have its default volume enabled. Creating or updating the deployment requires <code class="inl">deployment.write</code> on the other deployment, also when the mount stays unchanged. Writable unless the option is set. A <a href="#space-move">move</a> of the other deployment rewrites the mount to the new deployment.</td></tr>
    <tr><td class="mono">host_path("/host/path")</td><td>A directory or file on the node.</td><td><code class="inl">read_only = true</code></td><td>Requires the <code class="inl">use_host_mounts</code> permission to create or update the deployment. Protected system directories, their parents, and their children are rejected. Writable unless the option is set.</td></tr>
  </tbody>
</table>
</section>

<!-- ============================================================ -->
<section id="resources" class="page">
<h2>container.resources</h2>

<p>What each instance reserves on its node and is limited to. The block is optional, and so is every field. A deployment that states no memory has no memory limit, and one that states no CPU reserves none.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">memory_bytes</td><td>integer ≥ 4194304 (4 MiB)</td><td>none</td><td>The memory the instance reserves, which is also its limit. The file cache of the instance counts. An instance that passes it is killed and started again.</td></tr>
    <tr><td class="mono">cpu_millis</td><td>integer ≥ 1</td><td>none</td><td>The CPU the instance reserves, in thousandths of a CPU: <code class="inl">500</code> is half a CPU. It is a share, so the instance may use more while CPUs are idle. The share is approximate: under contention an instance receives 90 to 100% of what it reserved.</td></tr>
    <tr><td class="mono">cpu_limit_millis</td><td>integer ≥ 1, and ≥ <code class="inl">cpu_millis</code></td><td>none</td><td>A hard limit on the CPU the instance uses, in thousandths of a CPU. The instance is held to it even while CPUs are idle. It may be stated without <code class="inl">cpu_millis</code>, and then it reserves nothing.</td></tr>
    <tr><td class="mono">nvidia_gpus</td><td>integer ≥ 1</td><td>none</td><td>The number of whole NVIDIA GPUs the instance is given. The upgrade strategy must be recreate. The node needs the NVIDIA driver and the NVIDIA Container Toolkit 1.20.1 or later.</td></tr>
    <tr><td class="mono">dev_shm_size_kb</td><td>integer ≥ 1</td><td>the container runtime's default</td><td>The editor accepts KiB and the Rust model stores bytes in <code>dev_shm_size_bytes</code>. Size of the container's <code class="inl">/dev/shm</code> in KiB.</td></tr>
    <tr><td class="mono">file_descriptor_limit</td><td>integer ≥ 1</td><td>2048</td><td>The open-file limit applied to the process.</td></tr>
  </tbody>
</table>

<CodeBlock code={gpuExample} language="hcl" title="A deployment with a GPU" />

<p>Memory is one number: the reservation and the limit are the same amount, so no instance takes memory that another reserved. Size it for the processes and for the files the workload reads through the cache. An instance that passes its limit is killed, and it shows as crashed with the note that it passed its memory limit. When the node itself runs short, the kernel kills the instances that state no memory first, and such an instance shows the note that the node ran short.</p>

<p>A deployment that asks for more than its node has is refused. A create or an update is refused when <code class="inl">memory_bytes</code> is more than the memory of the node, <code class="inl">cpu_millis</code> is more than 1000 times its CPUs, or <code class="inl">nvidia_gpus</code> is more than its GPUs. The check reads the total capacity the node states and not what is free.</p>

<p>An instance that does not fit waits. The reservations on a node sum to no more than its CPUs, its GPUs, and its memory less a reserve for the host. The reserve is 5% of the memory, no less than 500 MiB and no more than 8 GiB. An instance that does not fit beside the others is pending: it holds nothing, and it starts when room frees up. The Deployments page shows what it waits for, and the inspector of a node shows what is reserved on it.</p>

<p>A GPU is held by one instance. The node chooses which of its GPUs an instance gets. A rollover runs two instances at once and would need the GPU twice, so a deployment with a GPU states the recreate strategy. An instance whose node cannot give it a GPU shows as crashed with the note that the device is unavailable.</p>
</section>

<!-- ============================================================ -->
<section id="upgrade" class="page">
<h2>container.upgrade</h2>

<p>How a new version replaces the running one. The block is optional; without it the strategy is recreate.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">strategy</td><td><code class="inl">"recreate"</code> or <code class="inl">"rollover"</code></td><td><code class="inl">"recreate"</code></td><td>Recreate stops the old container, then starts the new one. Rollover starts the new container beside the old one, waits for it to signal readiness, then switches inbound traffic and stops the old one.</td></tr>
    <tr><td class="mono">readiness_timeout_seconds</td><td>integer ≥ 1</td><td>600</td><td>Rollover only. How long the candidate may take to signal readiness across all of its start attempts. On expiry the candidate is stopped and the old container keeps serving.</td></tr>
  </tbody>
</table>

<p>A rollover candidate finds a Unix socket path in <code class="inl">OPENDEPLOY_READINESS_SOCK_PATH</code> and signals readiness by writing <code class="inl">ready</code> followed by a newline to it once it can serve. If the write fails, exit with an error: the node may have been restarting its agent at that moment, and it starts the candidate again. In virtual mode the switch is a route change on the node and no port contention exists. In host mode the candidate shares the host's ports, so it must defer binding them until after it has signalled. See <a href="{base}/design/networking/#rollover">Rollover</a> for what happens on the network.</p>
</section>

<!-- ============================================================ -->
<section id="network" class="page">
<h2>network</h2>

<p>Virtual mode is the default. Raw TCP and UDP port forwards belong to the deployment. Host mode disables port forwarding and ingress.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">mode</td><td><code class="inl">"virtual"</code> or <code class="inl">"host"</code></td><td><code class="inl">"virtual"</code></td><td>Virtual gives the container its own network namespace and cluster addresses. Host runs it in the node's network namespace with no addresses of its own, no ingress, and no policy. Creating or updating a host-mode deployment requires the <code class="inl">use_host_network</code> permission.</td></tr>
    <tr><td class="mono">port_forwarding</td><td>list</td><td>empty</td><td>Direct TCP or UDP forwards in virtual mode.</td></tr>
  </tbody>
</table>

<CodeBlock code={hostMode} language="hcl" title="Host network mode" />
</section>

<!-- ============================================================ -->
<section id="ingress" class="page">
<h2>Ingress and port forwards</h2>

<p>In the Rust core, create the deployment first, then create an Ingress for each hostname. All HTTPS paths in one ingress currently target the same deployment. They can use different ports and share one certificate. TLS passthrough selects one target. Each hostname belongs to one ingress across the cluster.</p>

<CodeBlock code={ingressType} language="typedef" title="Ingress" />

<p>Editing an ingress replaces the current routing configuration without restarting the workload. You can retarget it within the same space. To rename a hostname, create a new ingress and delete the old one. Stopping a deployment keeps the hostname and certificate active. Delete or retarget the ingress before deleting or moving the deployment.</p>

<p>Viewing requires <code>deployment.view</code>. Changes require that permission and <code>deployment.manage_ingress</code> on every old and new target. Check the <a href="{base}/reference/domain-policy/">domain policy</a> for the target space. Pinning a custom certificate also requires <code>secret.view</code>.</p>

<h3>Released configuration syntax</h3>
<p>The released HCL syntax groups HTTPS, TLS passthrough and port forwards under <code>network.ingress</code>. The following tables describe that syntax.</p>

<h3>https</h3>

<p>The proxy terminates TLS on port 443, routes by hostname and path prefix, and redirects plain HTTP on port 80 to HTTPS. Many routes share the port.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">hostname</td><td>string</td><td>required</td><td>A DNS host name. One route per hostname and path prefix.</td></tr>
    <tr><td class="mono">container_port</td><td>1 to 65535</td><td>required</td><td>The port the container listens on.</td></tr>
    <tr><td class="mono">path_prefix</td><td>string</td><td><code class="inl">"/"</code></td><td>A clean absolute path. The longest matching prefix wins among routes for the same hostname.</td></tr>
    <tr><td class="mono">strip_prefix</td><td>boolean</td><td>false</td><td>Remove the prefix from the path before forwarding.</td></tr>
    <tr><td class="mono">backend</td><td><code class="inl">"http1"</code> or <code class="inl">"h2c"</code></td><td><code class="inl">"http1"</code></td><td>The protocol spoken to the container.</td></tr>
    <tr><td class="mono">max_request_body_bytes</td><td>integer ≥ 1</td><td>unlimited</td><td>Requests with a larger body are rejected.</td></tr>
    <tr><td class="mono">flush_interval_ms</td><td>1 to 60000</td><td>the proxy's default</td><td>How often buffered response bytes are flushed to the client. Set it low for streaming responses.</td></tr>
    <tr><td class="mono">cert</td><td><code class="inl">acme()</code>, <code class="inl">acme("tls-alpn-01")</code>, or <code class="inl">secret("space", "folder/name"[, version])</code></td><td><code class="inl">acme()</code></td><td>Where the certificate comes from. With <code class="inl">acme()</code> a node that publishes the hostname orders a certificate from the ACME CA and renews it. The challenge is HTTP-01, answered on port 80, unless the route states <code class="inl">"tls-alpn-01"</code>, which is answered on port 443. Every route of a hostname must state the same challenge, in every deployment, and a save that breaks this is refused. A secret must hold a PEM certificate and key valid for the hostname.</td></tr>
    <tr><td class="mono">listen</td><td>block, repeatable</td><td>the scheduled node, every address</td><td>Where the route is published. See listen below.</td></tr>
  </tbody>
</table>

<h3>tls_passthrough</h3>

<p>The proxy reads the hostname from the TLS handshake and relays the raw stream to the container without decrypting it. The container owns its own certificate.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">hostname</td><td>string</td><td>required</td><td>The SNI name to match. One route per hostname and host port.</td></tr>
    <tr><td class="mono">container_port</td><td>1 to 65535</td><td>required</td><td>The port the container listens on.</td></tr>
    <tr><td class="mono">host_port</td><td>1 to 65535</td><td>443</td><td>The port the proxy listens on. Ports 53 and 80 are reserved, and any other port below 1024 except 443 requires the <code class="inl">use_privileged_ports</code> permission. A hostname cannot have both an https and a passthrough route on port 443.</td></tr>
    <tr><td class="mono">listen</td><td>block, repeatable</td><td>the scheduled node, every address</td><td>See listen below.</td></tr>
  </tbody>
</table>

<h3>port_forward</h3>

<p>A kernel DNAT rule from a host port to the container, with no proxy in the path. For protocols that are not TLS.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">protocol</td><td><code class="inl">"tcp"</code> or <code class="inl">"udp"</code></td><td>required</td><td></td></tr>
    <tr><td class="mono">container_port</td><td>1 to 65535</td><td>required</td><td>The port the container listens on.</td></tr>
    <tr><td class="mono">host_port</td><td>1 to 65535</td><td>container_port</td><td>The port opened on the node. One forward per node, protocol and host port: a port another deployment forwards, or one the platform listens on, is refused at save. A port below 1024 requires the <code class="inl">use_privileged_ports</code> permission. The forward answers on the node's addresses, not on <code class="inl">localhost</code>.</td></tr>
    <tr><td class="mono">allow</td><td>list of addresses or prefixes</td><td>everyone</td><td>Only these sources may connect. Others see the port as closed. Tightening the list does not cut established connections.</td></tr>
    <tr><td class="mono">deny</td><td>list of addresses or prefixes</td><td>none</td><td>Reserved. Defined to win over allow, but not enforced yet, so a config that sets it is rejected at save.</td></tr>
  </tbody>
</table>

<h3>listen</h3>

<p><strong>Rust support.</strong> Only the placement node can publish. Address prefixes match its reported addresses. Hostnames on the same node and port must use matching address selectors. See the <a href="{base}/design/networking/#ingress">listener rules</a>.</p>

<p>In the target design, https and tls_passthrough routes use listen blocks to select publishing nodes and addresses. Each block is a node selector crossed with an address selector. No block means the node the deployment is scheduled on, on every address it has.</p>

<CodeBlock code={listenExamples} language="hcl" title="Listen selectors" />

<table>
  <thead><tr><th>Field</th><th>Values</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">node</td><td><code class="inl">scheduled_node()</code>, <code class="inl">any_node()</code>, <code class="inl">node("name")</code></td><td><code class="inl">scheduled_node()</code></td><td>Which nodes publish the route. Today only the scheduled node is eligible. A named node must be that node, and <code class="inl">any_node()</code> currently selects it too.</td></tr>
    <tr><td class="mono">address</td><td><code class="inl">any_address()</code>, <code class="inl">ipv4()</code>, <code class="inl">ipv6()</code>, an address or prefix, or a list of them</td><td><code class="inl">any_address()</code></td><td>Which of the selected nodes' public addresses the route binds. A literal that no selected node has publishes nothing there.</td></tr>
  </tbody>
</table>

<p>See <a href="{base}/design/networking/#ingress">listen selectors</a> for how the design handles conflicts with the Web UI.</p>
</section>

<!-- ============================================================ -->
<section id="scheduling" class="page">
<h2>scheduling</h2>

<p>Whether the deployment runs and where. The block is required.</p>

<table>
  <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Meaning</th></tr></thead>
  <tbody>
    <tr><td class="mono">running</td><td>boolean</td><td>required</td><td>False keeps the configuration and stops the container. A version may be empty only while this is false.</td></tr>
    <tr><td class="mono">dedicated_nodes.nodes</td><td>list of <code class="inl">node("name")</code></td><td>required</td><td>The node the deployment runs on. Exactly one entry today. Immutable after creation: moving a deployment is a new deployment. The node must allow the deployment's space and must not be draining.</td></tr>
  </tbody>
</table>
</section>

<!-- ============================================================ -->
<section id="space-move" class="page">
<h2>Move to another space</h2>

<p>A deployment keeps one space for life. Its inbound address and DNS name are derived from the space, so no update changes it. A move to another space is one write that does three things.</p>

<ol>
  <li>It creates a new deployment in the destination space, with a new id and the current definition.</li>
  <li>It rewrites every reference to the old deployment so that it names the new one.</li>
  <li>It deletes the old deployment.</li>
</ol>

<p>The move is refused as a whole when any part is refused, and a refused move changes nothing.</p>

<table>
  <thead><tr><th>Part</th><th>What happens</th></tr></thead>
  <tbody>
    <tr><td class="nw">Definition</td><td>Carried. The new deployment has the current name, node, and spec. It starts at version 1 and is stopped.</td></tr>
    <tr><td class="nw">Volume</td><td>Carried. The node keeps the directory and the new deployment mounts it. <code class="inl">volume_id</code> names the volume on the new deployment. It is absent on a deployment that was never moved, and no create or update can set it.</td></tr>
    <tr><td class="nw">Id, address, DNS name</td><td>Not carried. They are those of the new id and the new space. The old id is never used again.</td></tr>
    <tr><td class="nw">Versions and history</td><td>Not carried. They stay with the old deployment, which is a deleted deployment in the old space.</td></tr>
    <tr><td class="nw">Logs and metrics</td><td>Not carried. They stay under the old id. Open the old deployment from <strong>Deleted deployments</strong> on the Deployments page to read them.</td></tr>
    <tr><td class="nw">Grants</td><td>Not carried. A grant that names the old deployment by id does not apply to the new one.</td></tr>
  </tbody>
</table>

<p>Three kinds of reference are rewritten: an <code class="inl">address()</code> environment variable of another deployment, a <code class="inl">deployment()</code> mount of another deployment, and a deployment peer of a <a href="{base}/reference/network-policy/">network policy</a>. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</p>

<p>A move requires all of the following.</p>

<ul>
  <li>The deployment is stopped, and each of its instances has reported that it stopped.</li>
  <li>The new deployment would be accepted as a create in the destination. Its name is free in the destination space. The node may run the space. Its own references name values, assets, and deployments in the destination or the global space. Remove or retarget its ingress records before the move.</li>
  <li>Every deployment that references it is in the destination space, or the destination is the global space.</li>
  <li>Every rewritten deployment and network policy is still valid. A policy whose two sides would end up in the same space refuses the move.</li>
  <li>The caller is a cluster administrator.</li>
</ul>

<p>In the Web UI, select the deployment on the Deployments page and click <strong>Move</strong> in the details pane. The dialog asks for the destination space. It then lists what the move does, the deployments and network policies it rewrites, the grants that are not carried, and every reason the move would be refused. <strong>Move</strong> stays disabled while there is a reason.</p>
</section>

<!-- ============================================================ -->
<section id="functions" class="page">
<h2>Functions</h2>

<p>Functions are how the configuration code refers to other resources and names a few values that have no literal form. Each is described in the section where it is used; this is the complete list.</p>

<CodeBlock code={functionSignatures} language="typedef" title="Functions" />

<p>A reference function finds the named resource when the deployment is saved and the stored deployment holds its id, so renaming the resource does not change what the deployment points at, and the code shows the current name the next time it is opened. The versioned functions pin the newest version at save time unless one is given, and the editor shows the number only once a newer version exists. How functions are evaluated is explained under <a href="{base}/design/configuration-code/">configuration code</a>.</p>
</section>

<!-- ============================================================ -->
<section id="related" class="page">
<h2>Related design</h2>

<ul>
  <li><a href="{base}/design/networking/#addressing">Addressing</a>: how a deployment's addresses are derived from its space, id, and ordinal, and what an <code class="inl">address()</code> reference resolves to.</li>
  <li><a href="{base}/design/networking/#rollover">Rollover</a>: what happens on the network when a candidate is promoted.</li>
  <li><a href="{base}/design/networking/#ingress">Ingress</a> and <a href="{base}/design/networking/#policy">Network policy</a>: how routes are published and which traffic is allowed.</li>
  <li><a href="{base}/design/deployments/">Deployments</a>: lifecycle, versions, and crash recovery.</li>
</ul>
</section>
