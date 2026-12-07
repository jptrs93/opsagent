<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const installCommand = `curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_secondary.sh | bash -s -- \\
   --cluster-addr "opendeploy.example.com:9443" \\
   --invite "https://opendeploy.example.com/node-invite/n_3.Zk3v…?ca=sha256:4f3a…" \\
   --version "v0.0.620"
`;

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
<p class="lead">Add a second machine to a cluster. You create a node invite, install the agent in secondary mode on the new machine with the invite's link, and accept the machine from the Nodes page of the primary.</p>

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

<p>The dialog then shows the install command and the link. The link is shown once, so copy the command before you close the dialog.</p>
</section>

<!-- ============================================================ -->
<section id="install" class="page">
<h2>Install the agent</h2>

<p>Run the command on the new machine. It is filled in for your cluster: the primary's cluster address, the link of the invite, and the agent version the primary runs.</p>

<CodeBlock code={installCommand} language="text" />

<p>The link starts with the address your browser used for the Web UI. If the new machine reaches the primary at another address, replace the host of the link with that address.</p>

<p>The installer makes the same changes to the machine as a primary install, described under <a href="{base}/guides/getting-started/#install-effects">What does the installation do?</a>, except that it creates no database and no root key. When the service starts, the agent generates a key pair and sends its request to the primary's Web UI address with the invite. It then waits to be accepted and asks at intervals, retrying if the primary is unreachable. The private key never leaves the machine.</p>

</section>

<!-- ============================================================ -->
<section id="accept" class="page">
<h2>Accept the request</h2>

<p>Back on the <strong>Enrollments</strong> tab the new machine appears under <strong>Pending requests</strong> with its identifier, its remote address, its agent version and the invite it used. The agent prints the same identifier in its log when it starts, which is how you tell one machine from another. Type the name the node should have in the cluster, and click <strong>Accept</strong>.</p>

<p>A request waits until you answer it. <strong>Reject</strong> refuses the machine for good: it stops asking, and the primary refuses a later request from it. To add a rejected machine after all, uninstall and install the agent again, which gives it a new identity.</p>

<p>The name is just a display label that can be changed at any time.</p>
</section>

<!-- ============================================================ -->
<section id="revoke" class="page">
<h2>Revoke the invite</h2>

<p>When the machines are added, revoke the invite with the bin icon on its row under <strong>Node invites</strong>. Revoke it at once if the link may have reached someone it was not meant for. The nodes it added stay in the cluster, and requests that are still pending stay pending.</p>

<p>The <strong>Nodes requested</strong> column counts every machine that asked with the invite, including rejected ones. An invite with a limit stops working when the count reaches it.</p>

<p>A machine whose invite was revoked before it asked waits without joining. Set <code class="inl">OPENDEPLOY_NODE_INVITE</code> in <code class="inl">/etc/opendeploy/env</code> on that machine to the link of a new invite and restart <code class="inl">opendeploy.service</code>.</p>
</section>

<!-- ============================================================ -->
<section id="after" class="page">
<h2>After enrolment</h2>

<p>The node joins the <strong>Nodes</strong> tab within a few seconds, and two system deployments start on it, the agent and the network proxy. Its logs and metrics appear in the Web UI without further configuration.</p>

<p>To run a deployment on the new node, name it in the deployment's scheduling block. Deployments on different nodes reach each other by DNS name over the tunnel, as described in <a href="{base}/guides/connect-two-deployments/">Connect two deployments</a>.</p>

<CodeBlock code={placement} language="hcl" />
</section>

<!-- ============================================================ -->
<section id="remove" class="page">
<h2>Remove a node</h2>

<p>Select the node on the <strong>Nodes</strong> tab and click <strong>Evict</strong>. Eviction is permanent: the node is removed from the cluster, its containers and data are wiped, and its identifier stays listed so the same machine cannot rejoin by accident. Move or stop the deployments placed on it first, since they have nowhere to run once it is gone. To reuse the machine, uninstall and install the agent again, which gives it a new identity.</p>
</section>
