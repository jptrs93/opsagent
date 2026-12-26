<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';
  import { page } from '$app/state';
  import { replaceState } from '$app/navigation';
  import { onMount } from 'svelte';
  import { buildBundle, installPrimary, installPrivate, createRoot, createSharedRoot, firstDeployment, checkIt, changeIt } from '$lib/getting-started-snippets';

  type Cert = 'public' | 'private';
  const certs: { id: Cert; label: string }[] = [
    { id: 'public', label: 'Public CA' },
    { id: 'private', label: 'Private CA' },
  ];
  let selected = $state<Cert>('public');
  const activeIndex = $derived(certs.findIndex((cert) => cert.id === selected));

  function isCert(value: unknown): value is Cert {
    return certs.some((cert) => cert.id === value);
  }

  function select(cert: Cert) {
    selected = cert;
    try { localStorage.setItem('install-cert', cert); } catch {}
    const url = new URL(page.url);
    if (cert === 'public') url.searchParams.delete('cert');
    else url.searchParams.set('cert', cert);
    try { replaceState(url, page.state); } catch {}
  }

  function navigate(event: KeyboardEvent, index: number) {
    let next: number;
    switch (event.key) {
      case 'ArrowRight': next = (index + 1) % certs.length; break;
      case 'ArrowLeft': next = (index - 1 + certs.length) % certs.length; break;
      case 'Home': next = 0; break;
      case 'End': next = certs.length - 1; break;
      default: return;
    }
    event.preventDefault();
    select(certs[next].id);
    const button = event.currentTarget as HTMLButtonElement;
    button.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
  }

  onMount(() => {
    const fromUrl = page.url.searchParams.get('cert');
    if (isCert(fromUrl)) { selected = fromUrl; return; }
    try {
      const stored = localStorage.getItem('install-cert');
      if (isCert(stored)) selected = stored;
    } catch {}
  });
</script>

<svelte:head>
  <title>Getting started — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Getting started</h1>
<p class="lead">Install OpenDeploy on one machine, sign in, and run your first container.</p>

<section id="install" class="page">
<h2>Install OpenDeploy</h2>
<h3 id="overview">Overview</h3>
<p>One machine is enough to try OpenDeploy. The installer sets it up as the primary and runs a worker alongside it, so the same machine can run your first deployment. You can <a href="{base}/guides/enrol-a-node/">enrol additional machines</a> in the cluster as you need them.</p>

<p>In OpenDeploy, cluster configuration is application state. You manage it in the Web UI after installation, and changes are versioned like changes to any other resource. For example, you can set up backups later under <a href="{base}/reference/system-settings/">System settings</a>. A few choices, including how the cluster protects secrets, are fixed when you create it.</p>

<h3 id="prerequisites">Prerequisites</h3>
<p>Use a dedicated Linux machine with systemd and a stable hostname. Point the hostname at the machine. Have a TLS certificate chain and its private key in separate PEM files. Browsers and joining workers must reach the web listener on TCP 443. Workers also need TCP 9443 to the primary and UDP 51833 between nodes.</p>
<p>Build a Linux bundle from the repository root on a machine with Docker and the same architecture as your server. The example uses a local version label.</p>
<CodeBlock code={buildBundle} language="text" />
<p>Copy the resulting archive from <code class="inl">rust/target/</code> to the server and extract it into a fresh directory. Keep the executables, checksums and web distribution together.</p>
<h3 id="install-https">Install with HTTPS</h3>
<p>Run the command from that directory. Replace the public origin, certificate paths and example underlay address with the hostname and address other workers can reach. See <a href="#install-effects">What does the installation do?</a></p>
<div class="install-tabs">
  <div class="tab-list" role="tablist" aria-label="Certificate management" aria-orientation="horizontal">
    {#each certs as cert, index}
      <button
        type="button"
        role="tab"
        id={`install-tab-${cert.id}`}
        aria-selected={index === activeIndex}
        aria-controls="install-panel"
        tabindex={index === activeIndex ? 0 : -1}
        onclick={() => select(cert.id)}
        onkeydown={(event) => navigate(event, index)}
      >{cert.label}</button>
    {/each}
  </div>

  <div id="install-panel" role="tabpanel" class:first-active={activeIndex === 0} aria-labelledby={`install-tab-${selected}`} tabindex="0">
    {#if selected === 'public'}
      <p>Use a chain trusted by your browsers and workers. Arrange renewal of the certificate on the host.</p>
      <CodeBlock code={installPrimary} language="text" />
    {:else}
      <p>Supply the private authority's public certificate and configure your browsers and workers to trust it. Keep the authority's signing key offline.</p>
      <CodeBlock code={installPrivate} language="text" />
    {/if}
  </div>
</div>

<h3 id="root">The root phrase and the cluster ID</h3>
<p>The installer prints two values once. Save both before you continue.</p>
<ul>
  <li><code class="inl">Root phrase:</code> is followed by 24 words. The phrase is the root of the cluster. It creates and recovers administrators. It also signs the decisions about the cluster’s own authority, such as who may hold its keys, the cluster CA and the leader’s keys. The recovery copies of the cluster’s keys in the write log are sealed to keys that the phrase derives. The installer shows the phrase before it writes the first block and never stores it.</li>
  <li><code class="inl">Cluster ID:</code> is followed by 64 hexadecimal digits. It identifies the founding decision of the cluster and stays the same for the life of the cluster. Workers and the <code class="inl">root</code> commands verify the cluster from this value, which they take as <code class="inl">--trusted-genesis</code>.</li>
</ul>
<p>To keep the phrase off the server, create the root before you run the installer. Run this command from the extracted bundle on a separate Linux machine you trust.</p>
<CodeBlock code={createRoot} language="text" />
<p>The command saves the phrase to <code class="inl">root-phrase</code> and the root bundle to <code class="inl">root-bundle</code>. The bundle holds the public keys of the root and no secret. Both files are new and readable only by you. The command never overwrites a file. Without <code class="inl">--phrase-file</code> it prints the phrase once. Copy <code class="inl">root-bundle</code> to the server and add <code class="inl">--root-bundle root-bundle</code> to the installation command. The installer then prints the cluster ID and no phrase.</p>
<p>A root can also have several signers, of whom a threshold signs each decision. Every signer keeps a phrase of their own. The example makes a root of three signers that needs two of them.</p>
<CodeBlock code={createSharedRoot} language="text" />
<p><code class="inl">root create</code> and <code class="inl">root sign-bundle</code> print the bundle digest. Check that every signer sees the same digest. The installer refuses the bundle until every signer has signed it. The recovery copies of this cluster are sealed to keys of the phrase that ran <code class="inl">root create</code>. With a backup, that one phrase opens every secret, whatever the threshold.</p>

<h3 id="install-effects">What does the installation do?</h3>
<p>The commands above create a cluster with Standard <a href="{base}/design/values-and-assets/#custody">secret custody</a>. To use TDH2a, add <code>--custody tdh2a</code> to the installation command before the first run. This choice is permanent. In both modes the leader of a self-hosted cluster can open its secrets.</p>
<p>The installer creates the first block and enables <code class="inl">opendeploy-node.service</code>. A local worker runs alongside the primary, with containerd in a separate service. The default data directory is <code class="inl">/var/lib/opendeploy</code>. Keep it private.</p>
</section>

<section id="sign-in" class="page">
<h2>Sign in</h2>
<p>Use the <a href="#root">root phrase</a> to create the first administrator. You’ll then sign in with that administrator’s own key.</p>
<ol>
  <li>Open the web UI at the HTTPS address you supplied. Choose <strong>Use the root phrase</strong>, enter the 24 words and click <strong>Continue</strong>. The browser signs with the phrase locally. The phrase stays in the tab.</li>
  <li>Choose <strong>Create a cluster admin</strong>, enter a username, select <strong>Passkey</strong> or <strong>Signing phrase</strong> and click <strong>Create administrator</strong>.</li>
  <li>For a passkey, follow the prompt on your device. For a signing phrase, write down all 12 words in order, store them privately and re-enter them to confirm your backup. Anyone with the words can sign as you.</li>
  <li>Back on the sign-in page, click <strong>Sign in with passkey</strong> or enter your username and 12 words and click <strong>Sign in with phrase</strong>.</li>
</ol>

<p>Under a root of several signers, creating the administrator ends with a write that has the signature of your phrase. Click <strong>Download</strong> and pass <code class="inl">root-write.txt</code> to the next signer. That signer chooses <strong>Use the root phrase</strong>, then <strong>Sign a decision or a write</strong>, opens the file and clicks <strong>Sign</strong>. The signer who completes the threshold clicks <strong>Submit</strong>. The leader accepts the write for seven days after you made it.</p>

<p>Keep the root phrase offline and separate from your own signing keys. Whoever holds the phrase of a root with one signer holds every power of the <a href="{base}/design/cluster-state/#root">root</a>. You need it to <a href="{base}/reference/user-and-access-rule/#recovery">recover an administrator</a> when nobody can sign in, to decide <a href="{base}/guides/enrol-a-node/#custodian">who holds the cluster’s keys</a> and to <a href="{base}/guides/manage-secrets-and-config/#rotate-keys">replace the cluster CA or the leader’s keys</a>.</p>

<p>A cluster installed without <code class="inl">--root-bundle</code> has a phrase that its server has seen. To stop relying on that phrase, <a href="{base}/guides/manage-secrets-and-config/#rotate-root">change the root signers and the recovery keys</a>.</p>

<p>To add other users, open <strong>Users &amp; access</strong>, click <strong>Invite or recover user</strong> and choose <strong>Invite new users</strong>. Send the link privately. Each recipient chooses a username and creates a key. Check who made the request before you click <strong>Approve</strong> and sign with your own permanent key.</p>

<div class="callout">
  <div class="k">Keep a second way in</div>
  <p>Under <strong>Users &amp; access</strong>, open <strong>You</strong> and choose <strong>Add passkey</strong> or <strong>Add signing phrase</strong>. Approve the new key with an existing one. If passkeys aren’t offered, check your browser and the cluster’s <a href="{base}/reference/system-settings/#public-origin">public origin</a>.</p>
</div>
</section>

<!-- ============================================================ -->
<section id="look-around" class="page">
<h2>Look around</h2>

<p>Three things are already there.</p>

<ul>
  <li><strong>One node.</strong> The Nodes page lists the machine you installed on, named <code class="inl">primary</code>. You will refer to it by that name in a moment.</li>
  <li><strong>The global space.</strong> Your first deployment goes in <code class="inl">global</code>. The platform keeps its internal secrets outside workload spaces.</li>
  <li><strong>An empty Deployments page.</strong> A deployment is one container plus how it runs and where. Everything you configure lives on it.</li>
</ul>
</section>

<!-- ============================================================ -->
<section id="first-deployment" class="page">
<h2>Run your first deployment</h2>

<p>On the Deployments page click <strong>New deployment</strong>, then <strong>Code</strong> to switch the editor to its text form. Replace the contents with this and click <strong>Create</strong>.</p>

<CodeBlock code={firstDeployment} language="hcl" title="hello" copy />

<p>Reading it top to bottom: the deployment is called <code class="inl">hello</code> and lives in the global space. It runs the public nginx image. The node forwards its port 8081 to the container's port 80, so you can reach nginx from outside; that port must be free on the node and open in any firewall in front of it. It is set to run, on the node named primary.</p>

<p>The new row shows the deployment pulling the image, then starting, then running. The first pull takes a minute or two. Click the row to see its status and the version it is running.</p>

<p>Every field in that document is explained in the <a href="{base}/reference/deployment/">Deployment reference</a>.</p>
</section>

<!-- ============================================================ -->
<section id="check" class="page">
<h2>Check it works</h2>

<p>From your laptop, or from the machine itself, fetch the forwarded port. You should get nginx's welcome page back.</p>

<CodeBlock code={checkIt} language="text" />

<p>Back in the Web UI, the <strong>Logs</strong> page shows the request arriving in nginx's access log a moment later. Logs from every container are collected here without any configuration.</p>
</section>

<!-- ============================================================ -->
<section id="change" class="page">
<h2>Change it</h2>

<p>Open the deployment, switch to <strong>Code</strong> again, and change the image tag.</p>

<CodeBlock code={changeIt} language="hcl" />

<p>Click <strong>Update deployment</strong>. OpenDeploy pulls the new image, stops the old container, and starts the new one; the row reports each step. Every save is a new version of the deployment, and the history is kept, so you can see what changed and when. Zero-downtime replacement is a one-line change to the upgrade strategy, described under <a href="{base}/reference/deployment/#upgrade">container.upgrade</a>.</p>
</section>

<!-- ============================================================ -->
<section id="uninstall" class="page">
<h2>Retire the test installation</h2>
<p>Stop the test deployment and confirm it has stopped. Preserve any data you need and check your <a href="{base}/guides/back-up-and-restore/">backup</a> before retiring the host. The Rust installer has no automated uninstall command. Stopping the node service alone leaves running containers under containerd.</p>
</section>

<section id="next" class="page">
<h2>Where next</h2>

<ul>
  <li><a href="{base}/guides/enrol-a-node/">Enrol a node</a> to add a second machine to the cluster.</li>
  <li><a href="{base}/guides/expose-a-service/">Expose a service</a> on a real hostname with an automatic certificate.</li>
  <li><a href="{base}/guides/deploy-from-nix-flake/">Deploy from a Nix flake</a> to build images from your own repository.</li>
  <li><a href="{base}/design/networking/">Networking design</a> for how deployments reach each other and the outside world.</li>
</ul>

</section>

<style>
  .install-tabs { min-width: 0; max-width: 100%; margin: 4px 0 0; }
  .tab-list { display: flex; gap: 4px; overflow-x: auto; position: relative; z-index: 1; }
  .tab-list button {
    flex-shrink: 0;
    padding: 9px 14px 10px;
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
    background: transparent;
    color: var(--sub);
    font: 600 14px/1.4 -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
    cursor: pointer;
  }
  .tab-list button:hover { color: var(--accent); }
  .tab-list button[aria-selected='false']:hover { background: var(--accent-soft); }
  .tab-list button[aria-selected='true'] { color: var(--accent); border-color: var(--line); background: var(--card); }
  .tab-list button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  [role='tabpanel'] {
    min-width: 0;
    margin-top: -1px;
    padding: 6px 16px 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--card);
  }
  [role='tabpanel'].first-active { border-top-left-radius: 0; }
  [role='tabpanel']:focus { outline: none; }
</style>
