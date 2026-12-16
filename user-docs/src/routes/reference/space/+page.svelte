<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Space root {
    id: SpaceNumber
    name: Label
}
`;
</script>

<svelte:head>
  <title>Space — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Space</h1>

<section id="content" class="page">
<p>Spaces are an organisational and trust boundary and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · Space" />

<p>Space names are unique and cannot be blank. The global space has ID 1 and cannot be renamed or deleted. New spaces start at ID 2. System secrets belong to the cluster and have no space.</p>

<p>Deployments, workload secrets, plain values and assets each belong to exactly one space, and a deployment may only reference values and addresses from its own space or the global space. Traffic between deployments in the same space is allowed and traffic between spaces is denied unless a <a href="{base}/reference/network-policy/">network policy</a> opens it, except that traffic into the global space is allowed from every space. Which space may publish which ingress hostname is set by the <a href="{base}/reference/domain-policy/">domain policies</a>. A node may be limited to a set of spaces it will run deployments for. A space cannot be deleted while any deployment, value, asset, policy, or access rule still uses it.</p>
</section>
