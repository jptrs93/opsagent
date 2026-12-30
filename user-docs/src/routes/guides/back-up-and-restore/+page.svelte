<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const restore = `opendeploy-node root replace-leader-identity \\
  --backup /srv/history --data /srv/restored \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;
  const replace = `opendeploy-node root replace-leader-identity \\
  --data /srv/restored --trusted-genesis "$CLUSTER_ID" \\
  --accept-head "$CORE_HEAD" --phrase-file /run/private/root-phrase`;
  const unlock = `opendeploy-node root unlock-leader \\
  --data /srv/restored --trusted-genesis "$CLUSTER_ID" \\
  --guard-recipient-key /run/private/guard \\
  --custody-recipient-key /run/private/custody`;
  const restoreCustody = `opendeploy-node root restore-custody --principal 3 \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;
</script>

<svelte:head>
  <title>Back up and restore — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Back up and restore</h1>
<p class="lead">Replicate the primary's state to an S3 bucket as it changes, and keep what a restore of the cluster needs.</p>

<!-- ============================================================ -->
<section id="what" class="page">
<h2>What is backed up</h2>

<p>The primary copies the durable write log to the backup destination. It records deployment history, users, policies, settings, sealed secrets and references to uploaded files. Keep a separate copy of local asset bytes and preserve access to any buckets containing assets.</p>

<p>Logs and metrics stay on their workers. An optional <a href="#archive">archive</a> copies chunks to object storage.</p>

<p>What is not backed up is the data deployments write to their volumes. A volume belongs to the node the deployment runs on, and a deployment that must survive the loss of that node needs to keep its state elsewhere, in a database with its own backups or in object storage.</p>
</section>

<!-- ============================================================ -->
<section id="enable" class="page">
<h2>Enable backup</h2>

<p>For a self-hosted primary, configure a backup bucket, prefix, region and credentials under <strong>Settings</strong>. For a compatible service outside AWS also set the endpoint. Allow listing the prefix, reading objects, conditional writes and deletion of superseded objects during compaction.</p>
<p>Use <strong>State</strong> and the <strong>Replication</strong> tab to compare the durable position with the uploaded position. A restore can only reach the last complete uploaded history. Preserve every object needed for that history. Avoid expiry rules on the active backup prefix.</p>
</section>

<!-- ============================================================ -->
<section id="archive" class="page">
<h2>Archive logs and metrics</h2>

<p>Without a configured archive destination, logs and metrics stay on the node that produced them. The primary does not collect them for storage.</p>

<p>Choose the host store or a separate archive bucket in <a href="{base}/reference/system-settings/">system settings</a>. Workers upload completed chunks directly using per-object authorisation from the primary. The primary verifies each upload. Workers need connectivity to the storage endpoint.</p>
<p>Use a separate bucket or prefix for each cluster. Queries use local history. Workers keep 30 days of logs and 90 days of metrics locally, even after upload. Set a separate lifecycle policy for the bucket.</p>
</section>

<!-- ============================================================ -->
<section id="recovery" class="page">
<h2>Keep what a restore needs</h2>

<p>Keep the <a href="{base}/guides/getting-started/#root">root phrase</a> offline, separate from the backup. The log holds a recovery copy of every guard key version and every scope key, sealed to the cluster’s two <a href="{base}/design/values-and-assets/#recovery">recovery recipients</a>. The phrase derives the first recovery key of each. A backup alone opens no secret, and neither does a backup together with a node’s <code class="inl">node.keys</code>. Both recovery keys and a backup open every secret the backup retains.</p>
<p>After you <a href="{base}/guides/manage-secrets-and-config/#rotate-recovery">rotate a recovery key</a>, its saved key file takes the place of the phrase for the copies made since. Keep the file offline in the same way, and <a href="{base}/guides/manage-secrets-and-config/#check-recovery">check</a> that it opens the copies.</p>
<p>Record the cluster ID separately from the backup. The installer prints it, and the install command of a node invite shows it as the trusted genesis. A restore checks the backup against it.</p>
<p>Preserve the web certificate and key, browser distribution, origin and listener configuration separately. Record the software version and whether the primary also ran a worker.</p>
</section>

<!-- ============================================================ -->
<section id="restore" class="page">
<h2>Restore onto a new machine</h2>

<p><strong>Keep the old primary offline.</strong> A valid backup may be missing later changes. Check the cluster ID against your independent record and compare the history with other participants. Stop if you know of a newer or conflicting history. Reprovision the old machine before reusing it.</p>
<p>On a trusted replacement machine with the service stopped, restore the backup into a new directory. These examples use a single root signer. With several signers, use the same <code class="inl">--submission FILE</code> to collect signatures.</p>
<CodeBlock code={restore} language="text" />
<p>The command checks the history and stops with a block number and core head. Once you have checked the head and accepted any possible loss, set <code class="inl">CORE_HEAD</code> to that hash. Repeat without <code class="inl">--backup</code>. You can add <code class="inl">--known-head BLOCK:HASH</code> for each head that must appear in the history.</p>
<CodeBlock code={replace} language="text" />
<p>The new machine keeps the leader’s principal and receives fresh keys. If interrupted, repeat the second command with the same head. Restore assets, volumes and listener configuration separately. If the saved web certificate is locked, supply <code class="inl">--cert</code> and <code class="inl">--key</code>.</p>
<h3 id="unlock">Unlock earlier secrets</h3>
<p>The replacement opens the copies it can with the phrase supplied on the final run. The leader can start while older values are locked. Operations that need them must wait, including certificate issuance if the workload CA key remains locked.</p>
<p>Stop the service to supply one or both recovery keys. You can also pass an earlier phrase with <code class="inl">--phrase-file</code>. Repeat as needed, remove private files from the host and restart the service. Check <code class="inl">root status</code> for missing keys.</p>
<CodeBlock code={unlock} language="text" />
<p>The leader only imports material it may hold. For other custodians, use <a href="#restore-custody">assisted recovery</a>.</p>
<p>To give the leader new keys on the machine that still runs it, see <a href="{base}/guides/manage-secrets-and-config/#rotate-keys">Rotate encryption keys</a>.</p>

<h3 id="restore-custody">Supply a custodian from the recovery copies</h3>
<p>While the leader runs, the recovery copies can supply a custodian with the keys that no connected holder has. <strong>Cluster → Control → Key work</strong> lists such a key under <strong>Needs an operator</strong>. That list also holds work of other kinds, and <a href="{base}/guides/manage-secrets-and-config/#root"><code class="inl">root status</code></a> names the command for each item. The node must be connected and its principal must hold a <a href="{base}/guides/enrol-a-node/#custodian">custody entitlement</a> for the scope. Pass the number of that principal.</p>
<CodeBlock code={restoreCustody} language="text" />
<p>The command opens the copies on your device and seals each key to the node, which checks the key before it uses it.</p>
<p>After you <a href="{base}/guides/manage-secrets-and-config/#rotate-recovery">rotate the custody recovery key</a>, add <code class="inl">--custody-recipient-key</code> with the key file you saved. If the signer whose phrase opens the copies has left the root, pass its phrase file there. A run opens copies with one recovery key. If some keys have only a copy for an earlier version, <a href="{base}/guides/manage-secrets-and-config/#check-recovery">seal those copies to the current one</a> first.</p>
</section>
