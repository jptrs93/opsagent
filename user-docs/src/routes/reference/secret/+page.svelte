<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Secret root {
    id: u64
    key: FileName
    space_id: ?Space.id
    sealed: ?oneof {
        type PrimarySealed {
            master_key_version: PositiveU32
            ciphertext: NonEmptyBytes
            nonce: NonEmptyBytes
        }
        type CustodialSealed {
            key_id: CustodialKey.id
            encrypted_value: NonEmptyBytes
            wrap_hash: [32]u8
            sealed_dek_wrap: type KeeperSeal {
                keeper_key_version: PositiveU32
                ciphertext: NonEmptyBytes
                nonce: NonEmptyBytes
            }
        }
    }
    value: ?NonEmptyBytes
    directory_id: ?VaultDirectory.id
}

type VaultDirectory root {
    id: u64
    space_id: Space.id
    key: FileName
    parent_id: ?VaultDirectory.id
}
`;
</script>

<svelte:head>
  <title>Secret — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Secret</h1>

<section id="content" class="page">
<p>A workload secret belongs to one space. A deployment can pin a specific version for an environment variable or an HTTPS certificate. Viewing metadata requires <code>secret.view</code>. Revealing the value requires <code>secret.reveal</code>.</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · Secret" />

<p>The <code>key</code> is a file name of up to 255 UTF-8 bytes without slashes. It must be unique among sibling secrets, plain values and folders. Omit <code>directory_id</code> for the root of the space.</p>

<p>Every stored version has a seal. Viewer records omit both <code>sealed</code> and <code>value</code>. Only a write of a primary credential can supply plaintext in <code>value</code>.</p>
<ul>
  <li><code>CustodialSealed</code> holds the encrypted value, the ID of its scope key, a digest of the wrapped data key and the keeper's encrypted copy of that wrap. Space secrets and issued ingress private keys use <a href="{base}/design/values-and-assets/#custody">custody</a> with separate keys for each space and for system ingress.</li>
  <li><code>PrimarySealed</code> holds a system credential that the primary encrypts directly with its own master key.</li>
</ul>
<p>Renaming a secret or changing its folder within a space preserves its ID and seal. Saving new content creates a version with a fresh data key. Existing deployments keep their pins until updated. See <a href="{base}/guides/manage-secrets-and-config/">Manage secrets and plain values</a>.</p>

<h3 id="system-space">System secrets</h3>

<p>A system secret has no space or folder. Its metadata is visible with <code>cluster.view</code>. An administrator with <code>cluster.configure</code> can supply credentials for <a href="{base}/reference/system-settings/">cluster settings</a>. Deployments cannot use system secrets.</p>

<p>The platform manages system secrets whose keys start with <code>internal.</code>. The prefix has no special meaning within a space. A user cannot set, reveal, rename or delete them. An issued ACME attempt pins the certificate version that the nodes publishing its hostname receive.</p>

<h3 id="space-move">Move to another space</h3>

<p>Before submitting a move, the client requests the current version, decrypts it locally and encrypts it for the destination space. The caller needs permission to reveal the source. The primary then applies three changes in one write.</p>

<ol>
  <li>It creates a new secret in the destination space under a new id. The new secret holds the current value, sealed again, as version 1. It lands in the folder that was picked, or in the root of the space.</li>
  <li>It rewrites every deployment that references the old secret, in an environment variable or as the certificate of an HTTPS route, to pin the new secret at version 1. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</li>
  <li>It deletes the old secret.</li>
</ol>

<p>Earlier versions stay in the source history. The destination starts its own history.</p>

<p>The move is refused as a whole, and changes nothing, in each of these cases.</p>

<ul>
  <li>A deployment pins a version of the secret that is not the current one. Save that deployment on the current version first.</li>
  <li>A deployment that references the secret is not in the destination space, unless the destination is the global space.</li>
  <li>An instance that has not ended runs a deployment version that pins the secret. The move deletes the secret it is made from, and a pinned secret is not deleted. Stop those deployments first. To avoid the stop, create a new secret in the destination, save each deployment on it and delete the old one.</li>
  <li>A <a href="{base}/reference/system-settings/">system setting</a> names the secret.</li>
  <li>The destination folder already holds a secret, plain value, or folder with the same key.</li>
  <li>The secret is a system secret, or the secrets store is locked.</li>
  <li>The caller is not a cluster administrator.</li>
</ul>

<p>The <a href="{base}/guides/manage-secrets-and-config/#move">guide</a> shows the move in the Web UI.</p>
</section>
