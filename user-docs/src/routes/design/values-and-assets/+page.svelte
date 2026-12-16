<script lang="ts">
  import { base } from '$app/paths';
</script>

<svelte:head>
  <title>Values and assets — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Values and assets</h1>
<p class="lead">A deployment selects specific versions of its inputs. You can prepare a replacement before changing what runs.</p>

<section id="inputs" class="page">
<h2>Choose an input</h2>
<ul>
  <li>Use a <a href="{base}/reference/config-value/">plain value</a> for configuration that readers may see, such as a service URL.</li>
  <li>Use a <a href="{base}/reference/secret/">secret</a> for credentials. A viewer can see its name and version without receiving the value.</li>
  <li>Use an <a href="{base}/reference/asset/">asset</a> to supply file content. The cluster records the content identity, size and digest. The bytes live in a separate store.</li>
</ul>
</section>

<section id="custody" class="page">
<h2>Who can open a secret?</h2>
<p>When you save a password in a space, your client encrypts it with a fresh data encryption key. It encrypts that key with the space's public key. The keeper adds a second layer of encryption around this wrapped key before the primary records it.</p>
<p>A grant determines who may request a value. A custody assignment determines who holds the keys or shares needed to help with that request. Changing a grant leaves the keys in place.</p>
<p>The <a href="{base}/reference/system-settings/">cluster's custody choice</a> determines what happens when you reveal a version.</p>
<ul>
  <li><strong>Standard</strong> is the default. A custodian holds the space's full private key. It decrypts the value and encrypts it again for your client. The custodian sees the password.</li>
  <li><strong>TDH2a</strong> splits the operation between the primary and a custodian. Each sends an encrypted partial result. Your client verifies and combines both results to recover the data key and decrypt the password.</li>
</ul>
<p><strong>The current self-hosted primary can decrypt alone in either mode.</strong> It also runs the keeper and the first custodian. Every admitted member receives a custody assignment for all spaces and system ingress certificates. Members rely on the primary to authorise requests. Independently operated custodians that verify signed requests are planned.</p>
<p><strong>Planned for <a href="{base}/design/cluster-state/#control">hot standbys</a>.</strong> Every primary runs the keeper. Each standby obtains the primary master and keeper keys and, in TDH2a, a copy of the primary share of every live pair. Adding a standby gives it no custodian keys. Standard has no primary shares to copy. Changing leaders leaves the encrypted values and their key IDs intact.</p>
</section>

<section id="pins" class="page">
<h2>Changing an input</h2>
<p>Suppose a deployment pins version 3 of a database password. Creating version 4 leaves that pin at 3 until the deployment is updated. During a rollover the old and new instances may need different versions. Keep both credentials usable at the database until the old instance has stopped.</p>
<p>A rename within the space preserves the identity of the input. Moving to another space creates a new identity and rewrites the references together. See <a href="{base}/guides/manage-secrets-and-config/">Manage secrets and plain values</a> for the workflow.</p>
</section>

<section id="recovery" class="page">
<h2>Recovery boundaries</h2>
<p>The log contains sealed secrets. Keep the current root key separately so you can recover them after losing the primary. When the worker supplies a secret to a container, the application can read it. Limit who can change that application and keep credentials out of its logs.</p>
<p>Replaying the log restores an asset's record. To read the file you also need its original bytes. Keep local asset storage or the referenced bucket available when planning a <a href="{base}/guides/back-up-and-restore/">restore</a>.</p>
</section>
