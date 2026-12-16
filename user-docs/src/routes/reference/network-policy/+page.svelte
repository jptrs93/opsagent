<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type NetworkPolicy root {
    id: u64
    action: enum NetworkPolicyAction {
        Allow
    }
    source: type NetworkPolicyPeer {
        target: type SpacePeer {
            space_id: Space.id
        } | type DeploymentPeer {
            deployment_id: Deployment.id
        }
    }
    destination: NetworkPolicy.NetworkPolicyPeer
    ports: []type NetPortMatch {
        protocol: enum NetProtocol {
            Tcp
            Udp
        }
        range: type PortRange {
            start: u32
            end: u32
        }
    }
}
`;
</script>

<svelte:head>
  <title>Network policy — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Network policy</h1>

<section id="content" class="page">
<p>Network policies open traffic between spaces that the default rules would drop, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="NetworkPolicy" />

<p>The source and the destination are each a whole space or a single deployment. A deployment peer names one deployment by id, and a deployment keeps its space for life, so the space a peer resolves to never changes. An empty port list opens every port and protocol; otherwise each entry opens one protocol over an inclusive range whose start and end lie between 1 and 65535 with the start no greater than the end. The only action is allow. A policy whose source and destination resolve to the same space is rejected, since traffic within a space is already allowed.</p>

<p>Policies are cluster-wide. Viewing them requires <code class="inl">network_policy.view</code>. Creating a policy requires <code class="inl">network_policy.manage</code>. Editing or deleting one requires both. Managing a space alone does not grant these permissions.</p>

<p>Remove or update references before deleting a deployment or space named in a policy. A <a href="{base}/reference/deployment/#space-move">move between spaces</a> rewrites deployment peers in the same write. The move is refused if the resulting policy would be invalid, for example if both sides would be in the same space.</p>

<p>See <a href="{base}/design/networking/#policy">network policy</a> for the defaults and the effect of revoking an allow.</p>
</section>
