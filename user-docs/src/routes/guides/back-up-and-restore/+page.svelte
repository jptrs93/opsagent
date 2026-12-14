<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const restore = `# 1. Copy the backup from the bucket. Set AWS_SECRET_ACCESS_KEY first.
export AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE
aws s3 sync s3://opendeploy-backups/opendeploy/primary opendeploy-blocks \\
  --exclude '*' \\
  --include 'format*/*' \\
  --region us-east-1

# 2. Restore the primary from the copy. It asks for the root key.
curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/restore_primary.sh | bash -s -- \\
  --web-hosts opendeploy.example.com \\
  --restore-blocks opendeploy-blocks
`;
</script>

<svelte:head>
  <title>Back up and restore — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Back up and restore</h1>
<p class="lead">Replicate the primary's state to an S3 bucket as it changes, and bring a cluster back on a new machine if the primary is lost.</p>

<!-- ============================================================ -->
<section id="what" class="page">
<h2>What is backed up</h2>

<p>Everything the cluster is configured with lives in one database on the primary: spaces, deployments and their history, secrets, plain values, users, policies, and settings. With backup enabled the primary streams every change in that database to the bucket within seconds, continuously rather than on a schedule, and uploaded assets are stored in the bucket as well. Secondary nodes hold no cluster state that is not refetched from the primary, so they need no backup of their own.</p>

<p>Logs and metrics are not part of that database. They stay on the node that produced them, and the <a href="#archive">archive</a> copies them to the bucket.</p>

<p>What is not backed up is the data deployments write to their volumes. A volume belongs to the node the deployment runs on, and a deployment that must survive the loss of that node needs to keep its state elsewhere, in a database with its own backups or in object storage.</p>
</section>

<!-- ============================================================ -->
<section id="enable" class="page">
<h2>Enable backup</h2>

<p>You need a bucket and a key pair that can read, write, and list in it. Any S3 compatible service works; for one other than AWS, fill in its endpoint. Open <strong>Settings</strong>, <strong>Backup</strong>, enter the credentials, bucket, path, and region, turn <strong>Backup enabled</strong> on, and save.</p>

<p>Replication starts at once. Open <strong>State</strong> and the <strong>Replication</strong> tab to watch it: the status reads <em>syncing</em> until the bucket has caught up and <em>in sync</em> afterwards, with the time of the last sync. Existing assets move to the bucket in the background and the tab counts down the ones still pending. Once it reads in sync, a copy of every change reaches the bucket moments after it is made.</p>

<p>Keep the bucket's lifecycle policy in mind: OpenDeploy does not delete replaced asset content from the bucket, so a policy that expires old objects keeps it tidy. Set it to keep objects for longer than you would ever restore back to.</p>
</section>

<!-- ============================================================ -->
<section id="archive" class="page">
<h2>Archive logs and metrics</h2>

<p>The archive copies each node's log and metrics files to the backup bucket. With backup enabled, turn <strong>Archive logs and metrics</strong> on in the same section and save. The files go under <strong>Archive S3 path</strong>, beside the backup.</p>

<p>A node archives a file once it is sealed, which is after its UTC day ends. Each node sends its own files, once an hour, so every node needs to reach the bucket endpoint. A node holds no bucket credentials: the primary signs each upload for one file with its size and SHA-256, and counts the file as archived only after it finds the object in the bucket.</p>

<p>The <strong>Replication</strong> tab lists every node with the files in the bucket out of the files recorded, for logs, deployment metrics, and node metrics, and what is still to send.</p>

<p>The archive is a copy for safekeeping. OpenDeploy does not read logs or metrics back from the bucket, and it removes nothing: files on a node follow their usual retention, 30 days for logs and 90 for metrics, and objects stay in the bucket until a lifecycle policy expires them. The agent's own log is not archived.</p>
</section>

<!-- ============================================================ -->
<section id="recovery" class="page">
<h2>Keep what a restore needs</h2>

<p>Secrets in the backup are encrypted with a key that never leaves the primary machine. The only other way to open them is the root key: the one the first administrator was shown when the dashboard asked to rotate the installer's key, or the latest one made under <strong>Settings</strong>, <strong>Root key and recovery</strong>. Store it with your other credentials. A root key is shown once, and without it a restored cluster has plain values and deployments but no secrets. The same section shows a <strong>Restore command</strong> filled in from the current settings; copy it somewhere outside the cluster too, along with the S3 credentials.</p>

<p>Do this when you enable backup, not when you need it. A backup whose root key was never written down cannot be fully restored. Rotating the root key again gives a new one and ends the old.</p>
</section>

<!-- ============================================================ -->
<section id="restore" class="page">
<h2>Restore onto a new machine</h2>

<p>Prepare a fresh machine as you would for an <a href="{base}/guides/getting-started/#install">install</a>, and point the primary's DNS name at it so that browsers, secondary nodes, and certificate issuance find it. Then run the restore command you saved. Its first step copies the backup from the bucket to the machine, with the S3 secret in the environment. Its second step builds the primary from the copy and asks for the root key at the terminal; <code class="inl">--root-key-file</code> reads the key from a file instead. The second step takes the same options as the installer, so an install that used its own certificate passes the certificate flag again here.</p>

<CodeBlock code={restore} language="text" />

<p>The command installs the agent, rebuilds the database from the copy, unlocks the secrets with the root key, seals them with a new machine key, and starts the service. The cluster comes back as it was: the same users and root key, the same deployments, and the same certificates. Deployments assigned to the primary are prepared again from their saved configs, since the old machine's containers are gone, while deployments on secondary nodes keep running throughout and the nodes reconnect on their own once the name resolves to the new machine. Assets stay in the bucket, where the new primary reads them.</p>

<p>The restore takes the newest state in the bucket. Going back to an earlier point in time is not supported, because asset content that only older versions referenced may already have expired. A restore refuses to run on a machine that already has a primary database.</p>
</section>
