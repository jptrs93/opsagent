<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const restore = `opendeploy-node restore /srv/history /srv/restored --single
opendeploy-node init --data /srv/restored --root-key-file /run/private/root-key`;
</script>

<svelte:head>
  <title>Back up and restore — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Back up and restore</h1>
<p class="lead">Replicate the primary's state to an S3 bucket as it changes, and bring a cluster back on a new machine if the primary is lost.</p>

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

<p>Keep the root key offline, separate from the backup. Use the key active at the last block you restore. It recovers the primary master key, the keeper key and the custody material for retained key versions. After rotation, confirm the backup includes the rotation before relying on the new key. An older backup and its matching key can still expose old values.</p>
<p>Preserve the web certificate and key, browser distribution, origin and listener configuration separately. Record the software version and whether the primary also ran a worker.</p>
</section>

<!-- ============================================================ -->
<section id="restore" class="page">
<h2>Restore onto a new machine</h2>

<p>Isolate the old primary before bringing up its replacement. Copy a single complete, trusted history from <code class="inl">physical-v1/&lt;log-id&gt;/</code> into <code class="inl">/srv/history</code>, including compacted objects. Use the matching Rust binary and a new output directory. This example is for a single cluster. Keep the root key file readable only by the administrator.</p>
<CodeBlock code={restore} language="text" />
<p><code>restore</code> replays the log. The subsequent <code>init</code> uses the root key to install fresh local key slots and restore the original custody mode. Verify access to a secret pinned before the backup as well as one written after recovery.</p>
<p>Start the primary against the restored directory with the original web distribution, origin and TLS settings. Use <code class="inl">--no-local-worker</code> during initialisation if that was the original role configuration. Restore local asset files before restarting workloads. Check sign-in, worker connections and access to pinned inputs. A restored primary begins a new physical backup history.</p>
</section>
