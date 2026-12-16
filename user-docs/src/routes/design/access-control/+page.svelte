<script lang="ts">
  import { base } from '$app/paths';
</script>

<svelte:head>
  <title>Access control — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Access control</h1>
<p class="lead">OpenDeploy checks who is acting, which action they request and which resources it affects. A space groups resources within a cluster. One organisation can use separate spaces for production and testing.</p>

<section id="identity" class="page">
<h2>Who is acting?</h2>
<p>A password or passkey establishes a user session. Following an invite sets up credentials. An administrator must approve the account before the user can sign in. Recovery also requires approval. The root key provides a separate way to create or recover an administrator.</p>
<p>An agent session acts for a user with the permissions that apply to delegated access. A workload can act for the service account named by its deployment through its instance session. It does not inherit the permissions of whoever deployed it.</p>
</section>

<section id="grants" class="page">
<h2>Which actions are allowed?</h2>
<p>A grant selects users or service accounts and supplies rules directly or through a template. The primary considers the enabled grants that apply to the caller. Where a rule grants a permission, a matching deny takes precedence. A grant covering a single deployment can let you edit it without letting you create another in the same space.</p>
<p>For example, a user may see a deployment while having no permission to read its logs. Giving the user access to logs still leaves editing subject to its own check. See the <a href="{base}/reference/user-and-access-rule/">rule reference</a> for scopes, delegation and permissions.</p>
<p>Consider the authority a workload will have. Someone who can configure a workload to consume a secret and control what it runs can obtain that value through the workload. Restrict deployment changes and the inputs a user may select as well as direct secret access.</p>
</section>

<section id="visibility" class="page">
<h2>What reaches a viewer?</h2>
<p>The primary selects the visible part of <a href="{base}/design/cluster-state/">cluster state</a> for each viewer. When a grant changes, an open view can lose a deployment even though nobody deleted it. Removing access cannot recall data already copied elsewhere.</p>
<p>Placement and traffic have separate controls. A <a href="{base}/reference/node-access-policy/">node access policy</a> governs where a workload may run. A <a href="{base}/reference/network-policy/">network policy</a> governs which workloads may communicate.</p>
</section>
