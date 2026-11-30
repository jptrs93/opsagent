<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Asset root {
    id: u64
    fs: type AssetFs {
        key: string
        directory_id: ?AssetDirectory.id
    }
    space_id: Space.id
    size_bytes: u64
    sha256: [32]u8
    storage_key: string
}

type AssetDirectory root {
    id: u64
    space_id: Space.id
    key: string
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

<CodeBlock code={typeDefinition} language="typedef" title="Asset" />

<p>An asset lives at a path in its space's asset folder tree, separate from the tree that holds secrets and plain values: the key is a file name of up to 255 characters without slashes, unique among the assets and folders beside it. Each upload appends an immutable version recorded by its size and SHA-256 hash, and content is stored once per hash, so identical uploads share one copy. The storage key names that copy, which lives on the primary or in S3 according to the backup and large asset <a href="{base}/reference/system-settings/">settings</a>. A deployment references an asset by id and version, either as an environment variable holding the path of a read-only mount or as a mount at a path of its choosing. A reference pins one version, so a new upload reaches a container only when the deployment is saved again.</p>

<p>Renaming an asset or moving it to another folder of its space keeps its id and its version history, so references keep working. Deleting a referenced asset is refused, and a folder can only be deleted when it is empty. The <a href="{base}/reference/deployment/#mounts">deployment reference</a> describes how assets are mounted.</p>

<h3 id="space-move">Move to another space</h3>

<p>An asset keeps one space for life, and so does a folder. A move to another space is one write that does three things.</p>

<ol>
  <li>It creates a new asset in the destination space under a new id. The new asset holds the current content as version 1, with the same size, hash, and storage key. No content is copied. It lands in the folder that was picked, or in the root of the space.</li>
  <li>It rewrites every deployment that references the old asset, in a mount or in an environment variable, to pin the new asset at version 1. A rewritten deployment gets a new version, so a running one restarts through its upgrade strategy.</li>
  <li>It deletes the old asset.</li>
</ol>

<p>The id, the older versions, and the history are not carried. A grant that names the old asset by id does not apply to the new one.</p>

<p>The move is refused as a whole, and changes nothing, in each of these cases.</p>

<ul>
  <li>A deployment pins a version of the asset that is not the current one. Save that deployment on the current version first.</li>
  <li>A deployment that references the asset is not in the destination space, unless the destination is the global space.</li>
  <li>The destination folder already holds an asset or folder with the same key.</li>
  <li>The content of the current version is not stored yet.</li>
  <li>The user may not delete the asset, create an asset in the destination, or update one of the deployments that is rewritten.</li>
</ul>

<p>In the Web UI, select the asset on the Assets page, click <strong>Move</strong>, and pick another space, or drag its row onto another space. A dialog then lists the deployments that are rewritten, the grants that are not carried, and every reason the move would be refused.</p>
</section>
