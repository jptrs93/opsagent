<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Asset root {
    id: u64
    space_id: Space.id
    content_id: AssetContent.id
}

type AssetPlacement root {
    asset_id: Asset.id
    space_id: Space.id
    key: FileName
    directory_id: ?AssetDirectory.id
}

type AssetDirectory root {
    id: u64
    space_id: Space.id
    key: FileName
    parent_id: ?AssetDirectory.id
}
`;
</script>

<svelte:head>
  <title>Asset — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Asset</h1>

<section id="content" class="page">
<p>Assets are versioned files that are mounted into containers, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · Asset" />

<p>The <code>AssetPlacement</code> record gives an asset a path in its space’s asset tree. The file name may use up to 255 UTF-8 bytes without slashes and must be unique among sibling assets and folders.</p>
<p>Each completed upload gets its own content ID and storage key, even if the bytes match an earlier upload. The record includes the size and SHA-256 digest. Attaching it consumes the upload claim. A confirmed bucket copy records the version of the <a href="{base}/reference/system-settings/">settings</a> that locates it. Changing stores leaves existing copies in place.</p>
<p>A deployment pins an asset ID and version. It can mount the file directly or receive the path to a read-only mount in an environment variable. Update the pin to use a new upload.</p>

<p>Renaming an asset or moving it between folders updates only its placement. Its ID and content version stay unchanged. Deleting a referenced asset is refused, and a folder can only be deleted when it is empty. The <a href="{base}/reference/deployment/#mounts">deployment reference</a> describes how assets are mounted.</p>

<h3 id="space-move">Move to another space</h3>

<p>An asset keeps one space for life, and so does a folder. A move to another space is one write that does three things.</p>

<ol>
  <li>It creates a new asset in the destination space under a new id. The new asset holds the current content as version 1, with the same size, hash, and storage key. No content is copied. It lands in the folder that was picked, or in the root of the space.</li>
  <li>It rewrites every deployment that references the old asset, in a mount or in an environment variable, to pin the new asset at version 1. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</li>
  <li>It deletes the old asset.</li>
</ol>

<p>The id, the older versions, and the history are not carried.</p>

<p>The move is refused as a whole, and changes nothing, in each of these cases.</p>

<ul>
  <li>A deployment pins a version of the asset that is not the current one. Save that deployment on the current version first.</li>
  <li>A deployment that references the asset is not in the destination space, unless the destination is the global space.</li>
  <li>An instance that has not ended runs a deployment version that pins the asset. The move deletes the asset it is made from, and a pinned asset is not deleted. Stop those deployments first. To avoid the stop, create a new asset in the destination, save each deployment on it and delete the old one.</li>
  <li>The destination folder already holds an asset or folder with the same key.</li>
  <li>The content of the current version is not stored yet.</li>
  <li>The caller is not a cluster administrator.</li>
</ul>

<p>In the Web UI, select the asset on the Assets page, click <strong>Move</strong>, and pick another space, or drag its row onto another space. A dialog then lists the deployments that are rewritten, the grants that are not carried, and every reason the move would be refused.</p>
</section>
