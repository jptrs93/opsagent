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

  const rotateCa = `opendeploy-node root rotate-cluster-ca \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const replaceLeader = `sudo systemctl stop opendeploy-node
sudo /usr/local/lib/opendeploy/current/opendeploy-node root replace-leader-identity \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase
sudo systemctl start opendeploy-node`;

  const rootStatus = `opendeploy-node root status \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const changeSigners = `# The incoming signer, on a device of their own. Prints the signing key.
opendeploy-node root key --new --phrase-file /run/private/root-phrase

# A current signer saves the control sequence and prepares the decision
opendeploy-node root status --control-out control.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase
opendeploy-node root propose signers --add REPLACE_WITH_SIGNING_KEY --threshold 2 \\
  --out decision.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase

# The incoming signer signs on the saved control sequence
opendeploy-node root sign decision.txt --control control.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase

# Sending takes no key
opendeploy-node root submit decision.txt \\
  --url wss://cluster.example.com/tunnel --trusted-genesis "$CLUSTER_ID"`;

  const rotateRecipient = `opendeploy-node root propose recipient --custody \\
  --key-out /run/private/custody-recipient-key.bin \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const rewrap = `opendeploy-node root rewrap-recovery \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const checkRecovery = `opendeploy-node root check-recovery \\
  --custody-recipient-key /run/private/custody-recipient-key.bin \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const retire = `opendeploy-node root retire-recovery-copies --custody --version 1 \\
  --custody-recipient-key /run/private/custody-recipient-key.bin \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase`;

  const severalSigners = `# The first signer prepares the decision and signs it
opendeploy-node root propose recipient --guard \\
  --key-out /run/private/guard-recipient-key.bin --out decision.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase

# Each further signer reads what the file changes, then signs it
opendeploy-node root status decision.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase
opendeploy-node root sign decision.txt \\
  --url wss://cluster.example.com/tunnel \\
  --trusted-genesis "$CLUSTER_ID" --phrase-file /run/private/root-phrase

# Sending takes no key
opendeploy-node root submit decision.txt \\
  --url wss://cluster.example.com/tunnel --trusted-genesis "$CLUSTER_ID"`;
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

<p>For a <strong>secret</strong>, enter a value or generate a password or passphrase in the browser. Your client encrypts every secret before sending it, so no request carries the value in plain text. Check <a href="{base}/design/values-and-assets/#custody">who can open a secret</a> before storing credentials.</p>
<p>Use <strong>Reveal</strong> to read a saved version if you have permission. The browser signs each request. If this tab has no active <a href="{base}/design/access-control/#identity">temporary signing key</a>, you’ll be prompted to authorise one with your passkey or signing phrase.</p>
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

<p>Vault shows <strong>Secrets store is locked</strong> when the leader does not hold the newest version of the <a href="{base}/design/values-and-assets/#custody">guard key</a>. Plain values remain visible, and no secret can be read or written. Under <strong>Settings</strong>, the <strong>Guard key</strong> row shows the version and whether the node holds it.</p>
<p>The self-hosted primary checks for the guard key at startup and stops without it. The key is in the local key store of the data directory, encrypted under a key of <code class="inl">node.seed</code>. A guard key that is lost with the local key store <a href="{base}/guides/back-up-and-restore/#restore">cannot be restored</a>. <strong>Planned.</strong> A command gives a leader a guard key from its recovery copy.</p>
</section>

<section id="rotate-keys" class="page">
<h2>Rotate encryption keys</h2>

<p>A rotation protects what is written afterwards. Existing secrets keep the keys that sealed them and remain readable. If a secret value was exposed, replace the value as well.</p>

<h3 id="rotate-scope">Scope keys</h3>
<p>To rotate a space's custodial key, open <strong>Cluster → Spaces</strong> and choose <strong>Rotate custodial keys</strong> on that space. For the other two scopes, use <strong>Cluster → Settings → Cluster custody</strong>. <strong>Ingress custodial keys</strong> protect the private keys of issued certificates. <strong>Cluster credential custodial keys</strong> are the leader scope, which protects the cluster’s own credentials. You need <code>custody.rotate</code> for the scope. Only a cluster-wide grant covers these two scopes.</p>
<p>Rotation reserves a new key epoch. Until the new key is ready, new encrypted values in that scope must wait.</p>

<h3 id="rotate-guard">Guard key</h3>
<p>An author with <code>custody.rotate</code> for the cluster reserves the next version of the guard key with the <code>RotateGuardKey</code> operation. The leader then generates the key, establishes the version and writes its recovery copy. New values are sealed under the newest version. The <strong>Guard key</strong> row under <strong>Settings</strong> shows the current version.</p>
<p>The web UI and the node binary have no control for this rotation. Send the operation through the API.</p>

<h3 id="rotate-ca">Cluster CA</h3>
<p><strong>Rotate cluster CA</strong> on the <strong>Cluster CA</strong> row under <strong>Settings</strong> replaces the internal certificate authority and immediately disconnects all member tunnels. Upgrade the nodes first and check that each remote node can reach the <a href="{base}/guides/enrol-a-node/#prerequisites">public enrolment endpoint</a>. Record the fingerprint shown on the row, then enter the <a href="{base}/guides/getting-started/#root">root phrase</a>. The browser signs with it locally. If the response is lost, check the fingerprint before retrying. The public website and workload certificates stay unchanged.</p>
<p>To keep the phrase out of the browser, run the same rotation from a trusted device. <code class="inl">root cluster-ca-fingerprint</code> takes the same options and prints the current fingerprint from the verified control sequence.</p>
<CodeBlock code={rotateCa} language="text" />
<p>Under a root of several signers the dialog saves <code class="inl">decision.txt</code> in place of rotating. The other signers <a href="#several-signers">add their signatures</a>, and the last of them submits the file under <strong>Cluster → Control → Signatures</strong>. On the command line, start with <code class="inl">--out decision.txt</code>, have each other signer run <code class="inl">root sign</code> and finish with <code class="inl">root rotate-cluster-ca --submit decision.txt</code>. The leader keeps the CA it offered for a day, or until it restarts or accepts another decision.</p>

<h3 id="rotate-leader">The leader’s keys</h3>
<p>The leader derives its signing, TLS and WireGuard keys and the key of its local key store from <code class="inl">node.seed</code>. If that file may have been copied, give the leader a new seed. Run the command on the primary’s machine with the node stopped. Copy the phrase file to the machine for this run and remove it afterwards.</p>
<CodeBlock code={replaceLeader} language="text" />
<p>The command verifies the log against the cluster ID, moves the local key store to a new seed and writes one block that gives the leader’s node its new keys. The node ID and the cluster CA stay the same. Pass <code class="inl">--data</code> for a data directory other than <code class="inl">/var/lib/opendeploy</code>. To refuse a history that lacks a block you saw elsewhere, pass <code class="inl">--known-head BLOCK:HASH</code>. If the command is interrupted, run it again. The primary refuses to start until it has finished.</p>
<p>Under a root of several signers, add <code class="inl">--submission decision.txt</code>. The first run prepares the new seed and writes the decision file. Each further signer adds a signature by another run on this machine with the same file and their phrase. A signer can also sign on a device of their own with <code class="inl">root sign --control</code>, on a control sequence file saved with <code class="inl">root status --control-out</code> before the node was stopped. The run that has the last signature replaces the keys. The node stays stopped until then.</p>
<p>The command works on the machine that holds the current seed and local key store. <strong>Planned.</strong> <a href="{base}/guides/back-up-and-restore/#restore">Moving the leader to a machine without them</a>.</p>
<p>A copy of the seed and the key store also exposes what the store held: the guard key and the scope keys of that time. Rotate them afterwards, then the cluster CA.</p>
</section>

<!-- ============================================================ -->
<section id="root" class="page">
<h2>The root and its recovery keys</h2>

<p>The <a href="{base}/design/cluster-state/#root">root</a> signs the decisions about the cluster’s own authority. Run the commands below on a trusted device that holds a <a href="{base}/guides/getting-started/#root">root phrase</a>. Each takes the public tunnel URL, the cluster ID and the phrase file. It verifies every decision since the cluster was founded before it signs anything.</p>
<CodeBlock code={rootStatus} language="text" />
<p><code class="inl">root status</code> prints the verified control state: the root signers and their threshold, the leader, the principals, the custody entitlements and the two recovery recipients. Below that it lists the recovery copies of every key and the pending key work.</p>
<p>The <strong>Control</strong> page under <strong>Cluster</strong> shows the same to a user with <code>cluster.view</code>, as the leader states it. Enter a root phrase there and click <strong>Verify</strong> to check the state against the cluster ID in the browser.</p>

<h3 id="rotate-root">Change the root signers</h3>
<p>A decision of the root adds and removes signers and sets the threshold. An incoming signer signs the decision as well, which proves that its key exists. The commands receive the control sequence from the leader only for a current root signer, so a current signer saves it to a file for the incoming one.</p>
<CodeBlock code={changeSigners} language="text" />
<p>The example adds a second signer and sets the threshold to two. To remove a signer, pass <code class="inl">--remove</code> with the principal ID that <code class="inl">root status</code> lists for it. A signing key that has left the root cannot return to it.</p>
<p><strong>Rotate both recovery keys before you remove the signer that founded the cluster.</strong> The phrase of that signer derives the first two recovery keys, and a change of signers leaves them in place. First rotate the custody recipient and the guard recipient, then complete and check the copies, as described next. Remove the signer last. The command warns you if the phrase that leaves may still derive a recovery key in use.</p>
<p>If the signer has already left, keep the phrase. Pass its file as <code class="inl">--custody-recipient-key</code> and <code class="inl">--guard-recipient-key</code> beside the phrase file of a current signer, and it still opens the copies.</p>

<h3 id="rotate-recovery">Rotate a recovery key</h3>
<p>The cluster seals a recovery copy of each of its keys to one of two recovery recipients, the custody recipient and the guard recipient. Rotate the key of a recipient when its private half may have been exposed. The command generates a key, saves the private half to a new file and submits the decision.</p>
<CodeBlock code={rotateRecipient} language="text" />
<p>Pass <code class="inl">--guard</code> and a second file for the guard recipient. <strong>Store each file as you store the phrase</strong>, apart from the backup. The rotation takes effect when the leader accepts the decision. Every recovery copy made afterwards opens only with the saved key, which no phrase derives.</p>
<p>In the browser, open <strong>Cluster → Control → Recovery</strong>, enter the root phrase and click <strong>Rotate custody recipient</strong> or <strong>Rotate guard recipient</strong>. The browser downloads <code class="inl">custody-recipient-key.bin</code> or <code class="inl">guard-recipient-key.bin</code> and opens the decision under <strong>Signatures</strong>. Store the key file, then click <strong>Submit</strong>. The commands read the downloaded files as well.</p>

<h3 id="check-recovery">Complete and check the recovery copies</h3>
<p>After a rotation, the keys that already existed have a copy for the earlier key version only. The leader has each connected holder seal its keys to the current recipient. <strong>Control → Key work</strong> lists what is pending. <strong>Recovery</strong> shows for each key whether it has a current copy, a copy for an older version only or no copy. <code class="inl">root status</code> prints the same.</p>
<p>A key with no connected holder stays on the older version. Seal those copies yourself from the earlier ones. Run the command with the keys that open the earlier copies: the phrase alone after a first rotation, or the earlier key file after a later one.</p>
<CodeBlock code={rewrap} language="text" />
<p>Then check that the saved keys open the copies. Pass each key file you saved. A key file takes the place of the key that the phrase derives for that recipient.</p>
<CodeBlock code={checkRecovery} language="text" />
<p>The command opens every copy it can and reports them by recipient version. It ends with <code class="inl">The keys of this device recover every custodial key and every guard key</code> when the keys you passed open a copy of each for the current recipients. Copies for an earlier version are listed apart and do not count. If a current copy is missing or does not open, the command fails and names the keys. A recorded copy that nobody has opened proves nothing. In the browser, choose the key files under <strong>Recovery</strong> and click <strong>Check copies</strong> or <strong>Rewrap copies</strong>.</p>
<p>Once the check passes, delete the copies of the earlier version. Pass the saved key file again. The command opens the current copy of each key first and deletes nothing if one does not open. It keeps the copy of any key that has no current one.</p>
<CodeBlock code={retire} language="text" />
<p>Keep the earlier recovery key until this step is done. Once the earlier copies are deleted, <a href="{base}/guides/back-up-and-restore/#restore-custody"><code class="inl">root restore-custody</code></a> takes the saved key file of the custody recipient. <strong>Planned.</strong> The cluster deletes superseded copies without an operator.</p>

<h3 id="several-signers">Sign with several signers</h3>
<p>Under a threshold above one, a command with <code class="inl">--out</code> saves its decision to a file in place of sending it. The file holds the decision and the signatures so far, and no secret. Pass it to the next signer, who reads what it changes and adds a signature.</p>
<CodeBlock code={severalSigners} language="text" />
<p><code class="inl">root status</code> with the file prints each change, who has signed and how many signatures the decision still takes. <code class="inl">root sign</code> prints the same and asks before it signs. In a script, read the report first and pass <code class="inl">--yes</code>. Compare the public key of a new recipient, signer or node with the one its owner gave you. A decision is for one exact control state. If the leader accepts another decision first, prepare and sign it again.</p>
<p>A write of the root travels the same way. <code class="inl">root rewrap-recovery</code> and <code class="inl">root retire-recovery-copies</code> take <code class="inl">--out</code>, and <code class="inl">root sign</code> and <code class="inl">root submit</code> take the file. The report names the administrator and the sign-in key that a write admits, or the keys and the recipient of recovery copies. Do not sign a file with a line that starts with <code class="inl">NOT RECOGNISED</code>. A file for many keys holds several writes. If sending stops halfway, send the same file again. The leader accepts such a write for seven days after it was prepared.</p>
<p>In the browser, open <strong>Cluster → Control → Signatures</strong>, enter your root phrase, click <strong>Open file</strong> and read the changes. <strong>Sign</strong> adds your signature and <strong>Download</strong> saves the file for the next signer. <strong>Submit</strong> is available once the file shows <strong>ready to submit</strong>. A signer with no account in the cluster chooses <strong>Use the root phrase</strong> on the sign-in page, then <strong>Sign a decision or a write</strong>.</p>
<p>The root can let one principal make some decisions alone with <code class="inl">root propose grant</code>. The holder of such a control grant signs with <code class="inl">--key-file</code> in place of a phrase and passes <code class="inl">--control</code> with a control sequence file from a root signer. The <a href="{base}/reference/user-and-access-rule/#control">reference</a> lists what a grant can cover.</p>
</section>
