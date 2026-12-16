<script lang="ts">
  import { base } from '$app/paths';
</script>

<svelte:head>
  <title>Deployments — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Deployments</h1>
<p class="lead">A deployment says what should run. Its instances tell you where the work has been assigned. Their status tells you what actually happened.</p>

<section id="versions" class="page">
<h2>Versions and instances</h2>
<p>Suppose version 7 of a deployment runs an image tagged <code class="inl">1.4</code>. Raising its memory limit creates deployment version 8 even if you keep the same image tag. Each instance names the exact deployment version it runs, including its <a href="{base}/design/values-and-assets/">pinned inputs</a>.</p>
<p>Saving the edit commits the configuration. A worker may still be pulling the image or starting the container. Look at the instance status and preparation output to tell those cases apart. A restart of a container is another run of the instance. A replacement gets a new instance ID.</p>
</section>

<section id="scheduling" class="page">
<h2>Scheduling</h2>
<p>The scheduler on the primary uses the requested placement, available capacity and existing assignments to choose the next targets. A pending instance records the resource it awaits. The worker receives its assignment once it can run.</p>
<p>The worker prepares the source, obtains the selected inputs and configures the container and network. It reports the outcome to the primary. The primary can then make further scheduling decisions. See <a href="{base}/reference/deployment/#scheduling">scheduling options</a> and <a href="{base}/reference/deployment/#resources">resource reservations</a>.</p>
</section>

<section id="replacement" class="page">
<h2>Replacing a running version</h2>
<p>With recreate, the old workload stops before its replacement starts. With rollover, a standby can start while the previous version still serves. Both instances occupy the same logical position, called the ordinal. They can consume resources at the same time.</p>
<p>When the replacement is ready, the primary changes which instance should serve and which should drain together. Workers apply the <a href="{base}/design/networking/#rollover">route change</a>. The current scheduler replaces the instance on its assigned node. In the planned cross-node rollover, the old instance can stay alive while affected workers catch up. A failed preparation can leave the old version serving.</p>
<p>Use the <a href="{base}/reference/deployment/#upgrade">upgrade settings</a> to choose a strategy and readiness signal. Check how the application handles overlapping access to its data before enabling rollover.</p>
</section>

<section id="outcomes" class="page">
<h2>Failures and stopping</h2>
<p>After a crash the worker waits before restarting the container. Repeated failures increase the delay. Check the run's exit information and <a href="{base}/design/logging/">logs</a>. A failure before the first run belongs to preparation and may have no container logs.</p>
<p>Stopping a deployment changes its desired state. A request to terminate and a confirmed stop are separate events. A finalised instance can also have ended without placement or through node eviction. Its history can outlive the active assignment.</p>
</section>
