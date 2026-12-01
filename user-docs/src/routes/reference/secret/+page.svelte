<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Secret root {
    id: u64
    fs: type SecretFs {
        key: string
        directory_id: ?VaultDirectory.id
    }
    space_id: Space.id
    sealed: ?type SealedSecret {
        smk_version: u32
        ciphertext: bytes
        nonce: bytes
    }
}

type VaultDirectory root {
    id: u64
    space_id: Space.id
    key: string
    parent_id: ?VaultDirectory.id
}
`;
</script>

<svelte:head>
  <title>Secret — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Secret</h1>

<section id="content" class="page">
<p>Secrets are encrypted values that deployments receive as environment variables, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="Secret" />

<p>A secret lives at a path in its space's folder tree: the key is a file name of up to 255 characters without slashes, unique among the secrets, plain values, and folders beside it, and an absent directory means the root of the space. The content is sealed under the cluster's secrets master key before it is stored, is never sent to a browser unless a user with the reveal permission asks for it, and reaches only the nodes running a deployment that references it. The editor can generate a random value server-side. Every change appends a new version rather than editing in place, and a deployment reference pins one version, so a later change reaches a container only when the deployment is saved again.</p>

<p>Renaming a secret or moving it to another folder of its space keeps its id, so references keep working. Deleting a referenced secret is refused. While the secrets store is locked, for example after a restore onto a new machine, deployments that reference secrets fail to start rather than start without them, until the store is unlocked with the recovery code. See <a href="{base}/guides/manage-secrets-and-config/">manage secrets and plain values</a> for the workflow.</p>

<h3 id="system-space">Secrets of the system space</h3>

<p>The system space holds two kinds of secret, and the vault lists both to a user who holds secret permissions at the cluster level.</p>

<ul>
  <li>A secret whose name starts with <code class="inl">internal.</code> is the cluster's own: its CA keys, its mTLS material, and the certificate of each hostname with an automatic certificate. The primary alone writes these. They are listed with their versions, and no user reveals, sets, renames, moves, or deletes one.</li>
  <li>Any other secret of the system space belongs to the cluster admins. A <a href="{base}/reference/system-settings/">system setting</a> can name one, which keeps a credential such as a backup key out of every user space. It is created in the vault with the system space as its destination.</li>
</ul>

<p>No deployment can reference a secret of the system space, and no secret moves into or out of it. The system space holds no plain values, assets, or folders.</p>

<h3 id="space-move">Move to another space</h3>

<p>A secret keeps one space for life, and so does a folder. A move to another space is one write that does three things.</p>

<ol>
  <li>It creates a new secret in the destination space under a new id. The new secret holds the current value, sealed again, as version 1. It lands in the folder that was picked, or in the root of the space.</li>
  <li>It rewrites every deployment that references the old secret, in an environment variable or as the certificate of an HTTPS route, to pin the new secret at version 1. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</li>
  <li>It deletes the old secret.</li>
</ol>

<p>The id, the older versions, and the history are not carried. A grant that names the old secret by id does not apply to the new one.</p>

<p>The move is refused as a whole, and changes nothing, in each of these cases.</p>

<ul>
  <li>A deployment pins a version of the secret that is not the current one. Save that deployment on the current version first.</li>
  <li>A deployment that references the secret is not in the destination space, unless the destination is the global space.</li>
  <li>A <a href="{base}/reference/system-settings/">system setting</a> names the secret.</li>
  <li>The destination folder already holds a secret, plain value, or folder with the same key.</li>
  <li>The secret is in the system space, or the secrets store is locked.</li>
  <li>The user may not delete the secret, create a secret in the destination, or update one of the deployments that is rewritten.</li>
</ul>

<p>The <a href="{base}/guides/manage-secrets-and-config/#move">guide</a> shows the move in the Web UI.</p>
</section>
