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
<p>You sign in with a permanent key. The web UI supports passkeys and 12-word signing phrases. Both sign a fresh challenge to open a read session. If you use a phrase, the browser derives the signing key locally. The cluster receives the signature and public key. A read session can last up to 48 hours.</p>
<p>The first time you make an ordinary change in a tab, the browser asks you to authorise a temporary signing key. The tab can use it for up to 12 hours. Some changes always require a permanent key, including approving a user or node, changing grants and adding or revoking a permanent key.</p>
<p>To let an agent act for you, check that the approval code under <strong>Sessions</strong> matches the code the agent shows. Approval lets the agent activate its own signing key and read session. Only permissions delegated to agents apply.</p>
<p>Read sessions and temporary signing keys can be revoked independently. To cut off both, revoke the session under <strong>User sessions</strong> or <strong>Agent sessions</strong> and any affected keys under <strong>Signing keys</strong>. Manage your permanent keys under <strong>Users &amp; access</strong>, <strong>You</strong>. See <a href="{base}/reference/user-and-access-rule/#recovery">account recovery</a> if you lose access to all of them.</p>
<p>A workload acts through the service account on its deployment. A space account can run and receive permissions only in its own space. A cluster account can run in one space and receive separate grants in others. For example, a build runner in tools can deploy to staging while production stays private.</p>
<p>To attach a cluster account, you need <code>cluster_service_account.run_as</code> for that account. You also need it to change or delete the deployment. To withdraw the workload’s access, revoke the grants held by the account.</p>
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
