<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type PlainValue root {
    id: u64
    fs: type PlainValueFs {
        key: string
        directory_id: ?VaultDirectory.id
    }
    space_id: Space.id
    value: string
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
  <title>Plain value — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Plain value</h1>

<section id="content" class="page">
<p>Plain values are text values stored in the clear that deployments receive as environment variables, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="PlainValue" />

<p>A plain value shares the folder tree of its space with secrets: the key is a file name of up to 255 characters without slashes, unique among the values and folders beside it, and an absent directory means the root of the space. Unlike a secret, the value is stored and shown in the clear to anyone who can view it, which makes it the right place for settings that are not sensitive. Every change appends a new version rather than editing in place, and a deployment reference pins one version, so a later change reaches a container only when the deployment is saved again. Plain values can also back <a href="{base}/reference/system-settings/">system settings</a>.</p>

<p>Renaming or moving a plain value keeps its id, so references keep working. It can always be moved to the global space, and to another space only if every deployment that references it already lives there. Deleting a referenced plain value is refused. See <a href="{base}/guides/manage-secrets-and-config/">manage secrets and plain values</a> for the workflow.</p>
</section>
