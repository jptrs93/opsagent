<script lang="ts">
  import { base } from '$app/paths';
</script>

<svelte:head>
  <title>Values and assets — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Values and assets</h1>
<p class="lead">A deployment selects specific versions of its inputs. You can prepare a replacement before changing what runs.</p>

<section id="inputs" class="page">
<h2>Choose an input</h2>
<ul>
  <li>Use a <a href="{base}/reference/config-value/">plain value</a> for configuration that readers may see, such as a service URL.</li>
  <li>Use a <a href="{base}/reference/secret/">secret</a> for credentials. A viewer can see its name and version without receiving the value.</li>
  <li>Use an <a href="{base}/reference/asset/">asset</a> to supply file content. The cluster records the content identity, size and digest. The bytes live in a separate store.</li>
</ul>
</section>

<section id="custody" class="page">
<h2>Who can open a secret?</h2>
<p>When you save a secret, your client encrypts it with a fresh data encryption key. It then wraps that key using the public key of the secret’s scope. No request carries the value in plain text.</p>
<p>Every secret belongs to one of three scopes. Each scope has its own key.</p>
<ul>
  <li><strong>A space</strong> holds the secrets of that space.</li>
  <li><strong>Ingress</strong> holds the private keys of certificates issued through ACME.</li>
  <li><strong>The leader scope</strong> holds the cluster’s own credentials: those named in the <a href="{base}/reference/system-settings/#storage">cluster settings</a> and the workload CA.</li>
</ul>
<p>The <strong>secret guard</strong> encrypts the wrapped key a second time before the leader records it. Opening this outer seal with the guard key still leaves the data key encrypted.</p>
<p>This extra layer protects a copy of the log or a backup if a future quantum computer can defeat the inner encryption. It depends on keeping the guard key and its recovery key private. It cannot protect a copy of the inner wrap obtained during a release.</p>
<p>The guard key has versions. A new value is sealed under the newest version. An existing value keeps the version that sealed it.</p>
<p>A grant determines who may request a value. A <strong>custody entitlement</strong> determines who may hold the keys or shares needed to help with that request. Changing a grant leaves the keys in place.</p>
<p>The <a href="{base}/reference/system-settings/">cluster's custody choice</a> determines what happens when you reveal a version.</p>
<ul>
  <li><strong>Standard</strong> is the default. A custodian holds the full private key of the scope. It decrypts the value and encrypts it again for your client. The custodian sees the password.</li>
  <li><strong>TDH2a</strong> splits the operation between the leader and a custodian. Each sends an encrypted partial result. Your client verifies and combines both results to recover the data key and decrypt the password.</li>
</ul>
<p><strong>The leader of a self-hosted cluster can decrypt alone in either mode.</strong> It runs the secret guard, and the founding decision entitles it to the keys of all spaces and of ingress. The guard key alone cannot reveal a password.</p>
<p>Every release request is signed. When you reveal a version, your client signs the exact version and a fresh recipient key for the reply. A node signs its own requests for the secrets its workloads need. The leader checks the signature and the requester’s permission or workload assignment.</p>
<p>The leader asks a connected custodian for help with a reveal when it lacks the required material. In both trust modes the custodian checks the requester’s signature and signing authority against its own copy of core history. In <code>TrustedLeader</code> it trusts the leader for that history. In <code>VerifiedWrites</code> it verifies the history independently. Neither check can detect a revocation the leader has withheld.</p>

<h3 id="entitlements">Custody entitlements</h3>
<p>A custody entitlement names the scopes whose keys one <a href="{base}/design/cluster-state/#control">principal</a> may hold: all spaces, single spaces or ingress. All spaces includes the spaces created later and excludes ingress. The entitlement covers every retained key of a scope, including the keys from before a rotation.</p>
<p>Only a <a href="{base}/design/cluster-state/#root">control decision</a> creates, changes or removes an entitlement. Enrolling a node entitles nobody, so a machine that joins to run workloads holds no scope key. A custodian is a principal that holds a key or share on the node bound to it. <strong>Planned.</strong> An administrator or a hosting provider serves as a custodian without enrolling a node.</p>
<p>The leader runs a <strong>key reconciler</strong>. It compares the entitlements and the standby appointments with the keys that exist and with the keys each node reports holding. The difference is the pending key work: a node that has yet to acquire a key, a recovery copy that has yet to be made and material that needs an operator because no connected holder can supply it. An entitled node acquires each key it lacks from a connected holder. A report can start an exchange and authorises none.</p>
<p>A principal that loses a scope may still hold the keys it received. Under Standard the decision therefore reserves the next key of each lost scope in the same write, and new values use that key once it is established. Under TDH2a the write deletes the pairs of that principal for the lost scopes, and other pairs of the same key keep serving. Existing values keep the key that sealed them. Replace a credential that the former holder must not be able to read.</p>
<p>The leader scope has no entitlement. The leader and its <a href="{base}/design/cluster-state/#control">standbys</a> hold its key by their appointment, and the leader opens the cluster’s credentials itself. A deployment cannot use one.</p>
<p>The leader and its standbys need the same control material: every guard key version and the keys of the leader scope. In TDH2a they also need the leader share of every live pair. Appointing a standby gives it no entitlement. Changing leaders preserves the encrypted values and their key IDs.</p>
<p>A leader or standby that loses its appointment keeps the keys it held. The decision that removes it therefore reserves a new guard key version and a new leader scope key in the same write. A handover that keeps both machines as leader and standby needs neither.</p>

<h3 id="key-transfer">Moving key material</h3>
<p>A node receives a scope key, a share or a guard key version through one exchange. The receiver creates a one-time key pair and signs a request with its signing key. The request names the cluster, the current <a href="{base}/design/cluster-state/#control">control head</a>, the material and the entitlement or standby appointment that permits it. The sender checks the signature and that appointment against the control sequence it has verified, and the scope against the key it holds. It seals the material to the one-time key and signs the result.</p>
<p>The leader relays requests between workers and cannot substitute a key of its own. A node key stolen later opens no earlier transfer. A decision accepted in between changes the control head, and the receiver signs a new request.</p>
</section>

<section id="pins" class="page">
<h2>Changing an input</h2>
<p>Suppose a deployment pins version 3 of a database password. Creating version 4 leaves that pin at 3 until the deployment is updated. During a rollover the old and new instances may need different versions. Keep both credentials usable at the database until the old instance has stopped.</p>
<p>Names and folders have their own version history. Renaming a file within a space leaves its content version and all deployment pins unchanged. Moving to another space creates a new identity and rewrites the references together. See <a href="{base}/guides/manage-secrets-and-config/">Manage secrets and plain values</a> for the workflow.</p>
</section>

<section id="recovery" class="page">
<h2>Recovery boundaries</h2>
<p>The log contains sealed secrets. It also holds a recovery copy of every guard key version and every scope key. Each copy is sealed to the public key of a <strong>recovery recipient</strong>: a scope key to the custody recipient and a guard key version to the guard recipient. <a href="{base}/design/cluster-state/#root">Control</a> names both recipients. A new key and its first copy are written together.</p>
<p>The private half of a recipient’s key is a <strong>recovery key</strong>, and it stays outside the cluster. Neither recovery key opens a secret alone, because every secret has both layers. A copy of the log opens no secret without both recovery keys, and no key of a node opens anything in it. The root phrase derives the first key of each recipient, so keep it apart from the backup.</p>
<p>A decision of the root gives a recipient a new key. The change takes effect when the leader accepts the decision. It does not wait for copies, because the key reconciler tracks which keys still lack one. Every copy made afterwards is for the new key. Each copy records the recipient and the key version it is sealed to.</p>
<p>A key that existed before the change has a copy for the earlier version only. The key reconciler lists it, and a connected holder seals the key to the current recipient. This rewrap adds a copy and changes no key. Where no holder is connected, a root signer opens the earlier copy with the earlier recovery key and seals a new one. Keep the earlier recovery key until every key has a current copy that has been checked.</p>
<p>A recorded copy is no proof that it opens. Only a holder of the recovery key can check that. A root signer can also use the copies to supply keys to an entitled custodian that no connected holder can serve. A key with no holder and no copy that a kept recovery key opens is lost, along with the values sealed under it.</p>
<p>After a <a href="{base}/guides/back-up-and-restore/#restore">restore from backup</a>, the root authorises a new leader identity. Recovery keys unlock earlier values independently.</p>
<p>When the worker supplies a secret to a container, the application can read it. Limit who can change that application and keep credentials out of its logs.</p>
<p>Replaying the log restores an asset's record. To read the file you also need its original bytes. Keep local asset storage or the referenced bucket available when planning a <a href="{base}/guides/back-up-and-restore/">restore</a>.</p>
</section>
