<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const installCommand = `sudo ./opendeploy-node install worker \\
  --cluster-addr primary.example.org:9443 \\
  --invite "https://primary.example.org/node-invite/REPLACE_WITH_INVITE?ca=sha256:REPLACE_WITH_FINGERPRINT" \\
  --underlay-address 192.0.2.11`;

  const placement = `scheduling {
  running = true
  dedicated_nodes {
    nodes = [node("worker-1")]
  }
}
`;
</script>

<svelte:head>
  <title>Enrol a node — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Enrol a node</h1>
<p class="lead">Add a second machine to a cluster. You create a node invite, install the agent in worker mode on the new machine with the invite's link, and accept the machine from the Nodes page of the primary.</p>

<!-- ============================================================ -->
<section id="prerequisites" class="page">
<h2>Prerequisites</h2>

<p>The new machine has the same requirements as the primary: Linux with systemd on amd64 or arm64, outbound internet access, and sudo. It must reach the primary on the Web UI port, which is 443 by default, and on port 9443, and the two machines must reach each other on UDP port 51833, which carries the encrypted tunnel that cross-node traffic rides. Both machines need addresses of the same family, both IPv4 or both IPv6.</p>
</section>

<!-- ============================================================ -->
<section id="invite" class="page">
<h2>Create a node invite</h2>

<p>A node invite is a link that lets a machine ask to join the cluster. It does not let the machine in: every machine that asks waits until you accept it. One invite serves many machines, so you create one for a batch of nodes and reuse its install command on each.</p>

<p>On the primary's Web UI open <strong>Nodes</strong>, then the <strong>Enrollments</strong> tab, and click <strong>New node invite</strong>. Give it a label. You can also limit how many machines may ask with it and set a number of days after which it expires. Both are optional, and an invite with neither works until you revoke it.</p>

<p>The dialog then shows the install command and the link. You can copy the link again while it is open if you have permission to view the invite.</p>
</section>

<!-- ============================================================ -->
<section id="install" class="page">
<h2>Install the agent</h2>

<p>Use the command from the dialog, or run the matching node binary as shown below. Replace the entire invite URL with the one from the primary and check the underlay address. Keep the invite private. If the primary uses a private web CA, supply its public certificate with <code class="inl">--web-ca</code>.</p>
<CodeBlock code={installCommand} language="text" />
<p>The worker generates its own identity and submits the request to the web listener. The private key stays on the machine. After approval the worker uses the cluster certificate and the separate member listener.</p>
</section>

<!-- ============================================================ -->
<section id="accept" class="page">
<h2>Accept the request</h2>
<p><strong>Check the machine before accepting it.</strong> In the current self-hosted build, admission also assigns the node <a href="{base}/design/values-and-assets/#custody">custody</a> for every space and system ingress. A remote member receives redacted core history and, in Standard mode, full private keys for those scopes. Restricting workload placement does not narrow this assignment.</p>

<p>Back on the <strong>Enrollments</strong> tab the new machine appears under <strong>Pending requests</strong> with its identifier, its remote address, its agent version and the invite it used. The agent prints the same identifier in its log when it starts, which is how you tell one machine from another. Type the name the node should have in the cluster, and click <strong>Accept</strong>.</p>

<p>A request waits until you answer it. <strong>Reject</strong> refuses the machine for good: it stops asking, and the primary refuses a later request from it. A fresh enrolment requires a new machine identity.</p>

<p>The name is just a display label that can be changed at any time.</p>
</section>

<!-- ============================================================ -->
<section id="revoke" class="page">
<h2>Revoke the invite</h2>

<p>When the machines are added, revoke the invite with the bin icon on its row under <strong>Node invites</strong>. Revoke it at once if the link may have reached someone it was not meant for. The nodes it added stay in the cluster, and requests that are still pending stay pending.</p>

<p>The <strong>Nodes requested</strong> column counts every machine that asked with the invite, including rejected ones. An invite with a limit stops working when the count reaches it.</p>

<p>If the invite expired before the request was submitted, create a fresh invite.</p>
</section>

<!-- ============================================================ -->
<section id="after" class="page">
<h2>After enrolment</h2>

<p>The node joins the <strong>Nodes</strong> tab within a few seconds, and its agent starts the network proxy. Its logs and metrics appear in the Web UI without further configuration.</p>

<p>To run a deployment on the new node, name it in the deployment's scheduling block. Deployments on different nodes reach each other by DNS name over the tunnel, as described in <a href="{base}/guides/connect-two-deployments/">Connect two deployments</a>.</p>

<CodeBlock code={placement} language="hcl" />
</section>

<!-- ============================================================ -->
<section id="remove" class="page">
<h2>Remove a node</h2>

<p>Stop or move the workloads and preserve any data you need first. Select the node and click <strong>Evict</strong>. Eviction is permanent. A disconnected worker learns of it on reconnect. Confirm local shutdown and data removal separately before reusing a host.</p>
</section>
