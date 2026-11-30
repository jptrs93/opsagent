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

<p>Policies are cluster-wide records rather than part of any deployment. Creating one requires update access on the destination's space and view access on the source's space. A policy takes effect without restarting either side, and revoking it closes fresh connections while leaving the same-space defaults untouched. A policy whose space or deployment has since been deleted is flagged as dangling and opens nothing. A <a href="{base}/reference/deployment/#space-move">move of a deployment to another space</a> does not leave a policy dangling: the move creates a new deployment under a new id and rewrites each peer that names the old one in the same write. The move is refused when the user may not update the policy, or when the rewritten policy would be invalid, for example because both sides would be in the same space. The defaults that policies build on are described under <a href="{base}/design/networking/#policy">network policy</a> in the networking design.</p>
</section>
