<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type PlainValue root {
    id: u64
    space_id: Space.id
    value: string
}

type PlainValuePlacement root {
    plain_value_id: PlainValue.id
    space_id: Space.id
    key: FileName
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
  <title>Plain value — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Plain value</h1>

<section id="content" class="page">
<p>Plain values are text values stored in the clear that deployments receive as environment variables, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · PlainValue" />

<p>A plain value shares its space’s folders with secrets. <code>PlainValuePlacement</code> gives the value its name and folder. The name can contain up to 255 UTF-8 bytes without slashes and must be unique among sibling files and folders. Omit the directory for the root of the space.</p>
<p>Anyone who can view a plain value can read its contents. Use it for non-sensitive settings. Each edit to the contents creates a new version. Deployments keep using the version they pin until updated. Plain values can also back <a href="{base}/reference/system-settings/">system settings</a>.</p>

<p>Renaming a plain value or moving it between folders updates only its placement. Its ID and content version stay unchanged. Deleting a referenced plain value is refused. See <a href="{base}/guides/manage-secrets-and-config/">manage secrets and plain values</a> for the workflow.</p>

<h3 id="space-move">Move to another space</h3>

<p>A plain value keeps one space for life, and so does a folder. A move to another space is one write that does three things.</p>

<ol>
  <li>It creates a new plain value in the destination space under a new id. The new plain value holds the current value as version 1. It lands in the folder that was picked, or in the root of the space.</li>
  <li>It rewrites every deployment that references the old plain value to pin the new one at version 1. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</li>
  <li>It deletes the old plain value.</li>
</ol>

<p>The id, the older versions, and the history are not carried.</p>

<p>The move is refused as a whole, and changes nothing, in each of these cases.</p>

<ul>
  <li>A deployment pins a version of the plain value that is not the current one. Save that deployment on the current version first.</li>
  <li>A deployment that references the plain value is not in the destination space, unless the destination is the global space.</li>
  <li>An instance that has not ended runs a deployment version that pins the plain value. The move deletes the plain value it is made from, and a pinned plain value is not deleted. Stop those deployments first. To avoid the stop, create a new plain value in the destination, save each deployment on it and delete the old one.</li>
  <li>A <a href="{base}/reference/system-settings/">system setting</a> names the plain value.</li>
  <li>The destination folder already holds a secret, plain value, or folder with the same key.</li>
  <li>The caller is not a cluster administrator.</li>
</ul>

<p>The <a href="{base}/guides/manage-secrets-and-config/#move">guide</a> shows the move in the Web UI.</p>
</section>
