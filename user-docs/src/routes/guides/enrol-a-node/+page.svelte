<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const installCommand = `sudo ./opendeploy-node install worker \\
  --cluster-addr primary.example.org:9443 \\
  --invite "https://primary.example.org/node-invite/#REPLACE_WITH_INVITE" \\
  --trusted-genesis REPLACE_WITH_CLUSTER_ID \\
  --underlay-address 192.0.2.11`;

  const identity = `sudo journalctl -u opendeploy-node | grep "Worker identity"`;

  const entitle = `opendeploy-node root propose entitlement \\
  --key REPLACE_WITH_SIGNING_KEY --all-spaces --ingress \\
  --url wss://primary.example.org/tunnel \\
  --trusted-genesis REPLACE_WITH_CLUSTER_ID --phrase-file /run/private/root-phrase`;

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

<p>Keep the public Web UI port reachable after enrolment. When the internal cluster CA changes, the node uses its existing key to obtain a replacement certificate over that public connection. It saves the public tunnel address from the invitation. To override the address, supply <code>--recovery-endpoint wss://primary.example.org/tunnel</code>. No new invitation is required.</p>
</section>

<!-- ============================================================ -->
<section id="invite" class="page">
<h2>Create a node invite</h2>

<p>A node invite is a link that lets a machine ask to join the cluster. It does not let the machine in: every machine that asks waits until you accept it. One invite serves many machines, so you create one for a batch of nodes and reuse its install command on each.</p>

<p>On the primary's Web UI open <strong>Nodes</strong>, then the <strong>Enrollments</strong> tab, and click <strong>New node invite</strong>. Give it a label. You can also limit how many machines may ask with it and set a number of days after which it expires. Both are optional, and an invite with neither works until you revoke it.</p>

<p>The dialog then shows the install command and the link. You can generate another link from the invite while it remains open and you have enrolment permission. All copies share its expiry and remaining uses.</p>
</section>

<!-- ============================================================ -->
<section id="install" class="page">
<h2>Install the agent</h2>

<p>Use the command from the dialog, or run the matching node binary as shown below. Replace the entire invite URL with the one from the primary and check the underlay address. Keep the invite private. The <code class="inl">--trusted-genesis</code> value is the <a href="{base}/guides/getting-started/#root">cluster ID</a>. Confirm its 64 hexadecimal digits with the cluster administrator over an independent channel. If the primary uses a private web CA, supply its public certificate with <code class="inl">--web-ca</code>.</p>
<CodeBlock code={installCommand} language="text" />
<p>The worker creates a seed in <code class="inl">node.seed</code> in its data directory and derives its signing, TLS and WireGuard keys from it. The seed stays on the machine. The worker signs its request with the signing key and submits it to the web listener. The signature covers the cluster ID, the invite and all three public keys.</p>
<p>After approval the worker verifies the control sequence from the cluster ID: every decision about the root, the leader and the cluster CA since the cluster was founded. It checks the internal certificate authority and its own certificate against the result before connecting to the member listener. The optional <code class="inl">--verify-history</code> flag also enables verification of core history.</p>
<p>A worker can start from a control checkpoint in place of the cluster ID. Pass <code class="inl">--trusted-checkpoint</code> with the value the leader logs as <code class="inl">control checkpoint</code>: a sequence number and 64 hexadecimal digits, joined by a colon. Confirm that value over an independent channel too. The worker verifies the decisions after the checkpoint and relies on whoever supplied it for the earlier ones. A checkpoint excludes <code class="inl">--verify-history</code> and stays fixed once the worker is enrolled.</p>
</section>

<!-- ============================================================ -->
<section id="accept" class="page">
<h2>Accept the request</h2>
<p><strong>Check the machine before accepting it.</strong> An accepted node runs the workloads assigned to it and receives the secrets those workloads use. Acceptance gives it none of the cluster’s keys. Holding keys takes a separate decision of the root, described under <a href="#custodian">Make the node a custodian</a>.</p>

<p>Back on the <strong>Enrollments</strong> tab the new machine appears under <strong>Pending requests</strong> with the fingerprint of its signing key, its remote address, its agent version and the invite it used. The fingerprint has eight groups of four hexadecimal digits. The agent logs the same fingerprint when it starts.</p>
<CodeBlock code={identity} language="text" />
<p>Compare the two fingerprints. The request is signed by that key, so one comparison vouches for the node’s TLS and WireGuard keys as well. Type the name the node should have in the cluster, and click <strong>Accept</strong>. A request marked <strong>Not signed by its own key</strong> can only be rejected.</p>

<p>A request waits until you answer it. <strong>Reject</strong> refuses the machine for good: it stops asking, and the primary refuses a later request with the same key. A fresh enrolment needs a new seed. Install the worker again with an empty data directory.</p>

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
<section id="custodian" class="page">
<h2>Make the node a custodian</h2>

<p>A custodian holds keys of the cluster’s secrets and can supply them to another custodian. The leader of a self-hosted cluster is a custodian of every space and of ingress from the start. Making a worker a custodian gives those keys a second holder. <strong>Decide this for each machine.</strong> A custodian receives redacted core history and, in Standard mode, the full private keys of the scopes it is entitled to. Restricting workload placement does not narrow that. No worker receives the key of the leader scope, which protects the cluster’s own credentials.</p>

<p>A <a href="{base}/design/values-and-assets/#entitlements">custody entitlement</a> is a decision of the <a href="{base}/design/cluster-state/#root">root</a>. It names the node by its signing key in hex. The worker logs the key on the <code class="inl">Worker identity</code> line after the fingerprint, and the <strong>Nodes</strong> page shows it as <strong>Signing key in hex</strong> when you select the node. Run the command on a trusted device that holds the root phrase.</p>

<p><strong>Before you run it, start the worker with <code class="inl">--verify-history</code>.</strong> A new cluster verifies every write, and there a custodian must check the signed history from block 1 before it uses a key. An entitled worker without the flag takes no key and stops following the cluster. Its log repeats <code class="inl">start it with --verify-history</code>, and its running containers keep the secrets they have. Restart it with the flag, which it keeps for later starts, or remove the entitlement. A worker enrolled with <code class="inl">--trusted-checkpoint</code> cannot take the flag: enrol the machine again with the cluster ID.</p>
<CodeBlock code={entitle} language="text" />

<p>The example entitles the node to the keys of every space, including spaces created later, and of ingress. Pass <code class="inl">--space</code> with a space number in place of <code class="inl">--all-spaces</code> to name single spaces. The decision creates a principal for the node, and the node’s <strong>Principal</strong> row shows its number. For a later change, pass <code class="inl">--principal</code> with that number in place of <code class="inl">--key</code>. The scopes you name replace the earlier ones, and a command with no scope removes the entitlement.</p>

<p>The node then reconnects and acquires each key from a custodian that holds it. <strong>Cluster → Control → Key work</strong> lists the keys it has yet to acquire and shows <strong>No pending key work.</strong> when it holds them all. Under a root of several signers, add <code class="inl">--out decision.txt</code> and <a href="{base}/guides/manage-secrets-and-config/#several-signers">collect the signatures</a>.</p>
</section>

<!-- ============================================================ -->
<section id="remove" class="page">
<h2>Remove a node</h2>

<p>A node whose principal holds a custody entitlement or is a standby cannot be evicted. Remove the entitlement or the appointment by a decision first. Removing an entitlement also starts a new key for each scope the node held under Standard custody. Wait until the node has reconnected after that decision before you evict it.</p>

<p>Stop or move the workloads and preserve any data you need first. Select the node and click <strong>Evict</strong>. Eviction is permanent. A disconnected worker learns of it on reconnect. An evicted worker deletes its seed and stops. A worker that was offline since before the decision still sees its own appointment. It deletes nothing and logs <code class="inl">still appoints its principal</code>. If you did evict it, stop the worker and remove its data directory. Confirm local shutdown and data removal separately before reusing a host. To enrol the host again, install the worker with an empty data directory.</p>
</section>
