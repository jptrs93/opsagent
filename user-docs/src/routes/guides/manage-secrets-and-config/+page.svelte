<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const useValues = `container {
  source {
    remote_image {
      image = "ghcr.io/acme/api:1.4.2"
    }
  }
  env_vars = {
    "DATABASE_PASSWORD" = secret("prod", "db/password")
    "LOG_LEVEL"         = plain_value("prod", "api/log-level")
    "TEMPLATE_PATH"     = asset("prod", "templates/welcome.html")
  }
}
`;

  const pinned = `"DATABASE_PASSWORD" = secret("prod", "db/password", 3)
`;
</script>

<svelte:head>
  <title>Manage secrets and plain values — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Manage secrets and plain values</h1>
<p class="lead">Keep passwords, tokens, and settings out of deployment configs. A deployment names a value by its path, and the cluster hands the right version to the container.</p>

<!-- ============================================================ -->
<section id="create" class="page">
<h2>Create a value</h2>

<p>Open <strong>Vault</strong>. Every space has its own tree of folders, and a value lives at a path inside it such as <code class="inl">db/password</code>. Pick the space and folder, then click <strong>New secret</strong> or <strong>New plain value</strong>, give it a name and a value, and save.</p>

<p>For a <strong>secret</strong>, enter a value or generate a password or passphrase in the browser. Your client encrypts a space secret before sending it. Use <strong>Reveal</strong> to read a saved version if you have permission. Check <a href="{base}/design/values-and-assets/#custody">who can open a secret</a> before storing credentials.</p>
<p>Use a <strong>plain value</strong> for a log level, feature flag or URL that readers may see. OpenDeploy stores it in the clear and displays it in the table.</p>

<p>Use <strong>Assets</strong> for files such as templates that a container reads at startup. An asset has its own storage and access rules. Keep passwords and private keys in secrets.</p>
</section>

<!-- ============================================================ -->
<section id="reference" class="page">
<h2>Use it in a deployment</h2>

<p>Reference a value from the deployment's environment variables. The container sees ordinary variables and needs no OpenDeploy awareness.</p>

<CodeBlock code={useValues} language="hcl" />

<p>A secret or plain value reference puts the content in the variable. An asset reference mounts the file read-only and puts its path in the variable; an asset can also be mounted at a path of your choosing from the container's mounts, as the <a href="{base}/reference/deployment/#mounts">deployment reference</a> describes. A deployment may reference values from its own space or from the global space, and nothing else.</p>

<p>Saving the deployment pins each reference to the version that is newest at that moment, so a running deployment is reproducible: a change to the value later does not reach the container on its own. The editor hides the number while the pinned version is still the newest and shows it once it is not.</p>

<CodeBlock code={pinned} language="hcl" />

<p>If the worker cannot obtain a required version from its local cache or the primary, the container cannot start. Check the pin, the worker connection and whether the <a href="#locked">secrets store is locked</a>.</p>
</section>

<!-- ============================================================ -->
<section id="rotate" class="page">
<h2>Change a value</h2>

<p>A value is never changed in place. Select it, click <strong>Edit</strong>, and save the new content, which becomes the next version; the old versions stay listed in the details pane and anything pinned to them keeps working. If deployments reference the value, the editor offers <strong>Update referencing deployments</strong>. Leave it on and every one of them is saved again pinned to the new version, which rolls them over like any other change. Leave it off to adopt the new version deployment by deployment, by saving each when you are ready.</p>
</section>

<!-- ============================================================ -->
<section id="move" class="page">
<h2>Move a value</h2>

<p>Select the value and click <strong>Move</strong>, then pick a folder. You can also drag its row onto a folder. Renaming a value or moving it to another folder of its space changes nothing for the deployments that use it: a reference is stored by identity, and the path in the editor updates to match.</p>

<p>A value keeps its space for life. To move one to another space, pick that space in the <strong>Move</strong> dialog and then a folder, or drag the row onto the other space. A second dialog shows what the move does before anything is written.</p>

<ul>
  <li>A new value is created in the destination under a new id. It holds the current content as version 1.</li>
  <li>Every deployment that references the old value is saved again, pinned to the new one. A running deployment restarts through its upgrade strategy. The dialog lists these deployments.</li>
  <li>The source is deleted. Earlier versions remain in its history. For a secret, the client must first reveal the current version and encrypt it for the destination.</li>
  <li>Grants that name the old value are not carried to the new one. The dialog lists them.</li>
</ul>

<p>The dialog also lists every reason the move would be refused, and <strong>Move</strong> stays disabled while there is one. These are the common reasons.</p>

<ul>
  <li>A deployment pins an older version of the value. Save that deployment on the current version, then move.</li>
  <li>A deployment that uses the value is in a space other than the destination. A value that deployments use can move into the global space, or out of the global space into the one space that holds all of them.</li>
  <li>The destination folder already holds something with the same name.</li>
  <li>A system setting uses the value.</li>
</ul>

<p>Assets move the same way from the <strong>Assets</strong> page. The <a href="{base}/reference/secret/#space-move">secret</a>, <a href="{base}/reference/config-value/#space-move">plain value</a>, and <a href="{base}/reference/asset/#space-move">asset</a> references give every rule.</p>
</section>

<!-- ============================================================ -->
<section id="locked" class="page">
<h2>If the store is locked</h2>

<p>If Vault shows <strong>Secrets store is locked</strong>, plain values remain visible while secrets are hidden. The current self-hosted primary opens the local keys at startup. The <strong>Unlock</strong> action checks the root code and requires those keys to be available. If the machine key is missing, use <a href="{base}/guides/back-up-and-restore/#restore">offline restore</a>.</p>

<p>A cluster administrator can rotate the root key under <strong>Settings</strong>, <strong>Root key and recovery</strong>. Save the new key offline and check <a href="{base}/guides/back-up-and-restore/#recovery">which backup it covers</a>.</p>
</section>
