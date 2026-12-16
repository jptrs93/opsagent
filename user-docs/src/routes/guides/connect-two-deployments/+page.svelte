<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const consumer = `deployment {
  name  = "web"
  space = space("prod")

  container {
    source {
      remote_image {
        image = "ghcr.io/acme/web:2.1.0"
      }
    }
    env_vars = {
      "API_HOST" = address("prod", "api")
      "API_PORT" = "8080"
    }
  }
}
`;

  const dnsForms = `api.space-2.internal      # serving ordinals of api in space 2
0.api.space-2.internal    # instance 0 only
`;
</script>

<svelte:head>
  <title>Connect two deployments — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Connect two deployments</h1>
<p class="lead">Let one deployment call another over the cluster's private network, without publishing anything to the outside.</p>

<!-- ============================================================ -->
<section id="reference" class="page">
<h2>Reference the address</h2>

<p>Use the stable inbound IPv6 address for a virtual-mode deployment. It survives restarts and upgrades. You do not need a public ingress route for this connection.</p>

<p>The encouraged way to hand one deployment the address of another is a reference in its configuration. An <code class="inl">api</code> deployment in the space <code class="inl">prod</code> listens on port 8080, and a <code class="inl">web</code> deployment in the same space is told where to find it.</p>

<CodeBlock code={consumer} language="hcl" />

<p>The web container starts with the api's address in the variable, and the application dials it. The value is a bare IPv6 address, so put it in square brackets when building a URL from it. The reference is recorded as a dependency: the api cannot be deleted or switched to host networking while the web deployment holds it. A <a href="{base}/reference/deployment/#space-move">move</a> must preserve a valid reference. The target must be in the same space as the deployment or in the global space.</p>

<p>The two can run on different nodes. Traffic between nodes crosses an encrypted tunnel and the address means the same thing on both sides. If the web container logs a connection refused, the api instance is not up yet or listens on another port. The address layout is described under <a href="{base}/design/networking/#addressing">Addressing</a> in the networking design.</p>
</section>

<!-- ============================================================ -->
<section id="dns" class="page">
<h2>When a name is needed</h2>

<p>A reference needs configuration to live in. For the cases it cannot cover, discovering the instances of a deployment at runtime, or reaching one from something that holds no reference, every container can resolve the cluster's internal names. Names have two forms.</p>

<CodeBlock code={dnsForms} language="text" />

<p>Replace 2 with the space ID. The global space has ID 1. Use the deployment’s <a href="{base}/reference/deployment/#identity">DNS label</a>. Check <a href="{base}/design/networking/#dns">the node’s DNS catalogue</a> if the name is missing. A successful lookup does not tell you whether the workload is ready or the connection is allowed.</p>
</section>

<!-- ============================================================ -->
<section id="spaces" class="page">
<h2>Across spaces</h2>

<p>Suppose <code class="inl">web</code> in the global space needs to call <code class="inl">api</code> in production. The <a href="{base}/design/networking/#policy">default rules</a> allow production to call global. For this direction, create a <a href="{base}/reference/network-policy/">network policy</a> on the <strong>Policies</strong> page.</p>

<ol>
  <li>Select <code class="inl">web</code> as the source and <code class="inl">api</code> as the destination.</li>
  <li>Allow TCP on port 8080 and save. One rule covers the request and its replies.</li>
  <li>Use the production service’s internal DNS name in the caller. An <code class="inl">address()</code> reference can only name a peer in the caller’s own space or global.</li>
</ol>
</section>
