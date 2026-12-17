<script lang="ts">
  import { base } from '$app/paths';
</script>

<svelte:head>
  <title>Cluster state — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Cluster state</h1>
<p class="lead">The primary records changes in a write log. From that history it builds the current state and the views sent to users and workers.</p>

<section id="blocks" class="page">
<h2>Blocks</h2>
<p>A write can change several entities together. A move between spaces, for instance, can create the destination, update references and delete the source. Either every mutation succeeds or the entire write is refused.</p>
<p>The primary records an accepted write as an event in each stream it changes. It groups events into numbered blocks and publishes the complete result of each block. Two streams advance independently within the log.</p>
<ul>
  <li><strong>Core</strong> contains configuration, users, grants, signing keys, instance sessions, node facts and workload assignments.</li>
  <li><strong>Reported</strong> contains user and agent read sessions, instance status, node health and inventories of log and metric chunks.</li>
</ul>
<p>For example, revoking a signed-in user's session can also revoke its signing keys. The session change appears in reported and the key changes appear in core. Readers see both changes together. A worker checking a signed write can verify the author's authority from core without receiving the read session.</p>
<p>A block can change either stream or both. Its seal records both stream heads. The stream hash covers the history of events. The state root covers the information retained after applying those events. The current Rust build uses provisional commitments. The backup source must be trusted.</p>
</section>

<section id="control" class="page">
<h2>Leadership and failover</h2>
<p>The self-hosted installation runs one leader by default. A host running the Rust engine can also configure hot standbys and coordinate a handover. Each standby keeps a full copy of the log. Only the leader accepts writes and signs new blocks.</p>
<p>A signed control record in core names the leader and standbys by node ID and signing key. Each change starts a new leadership epoch and links to the previous decision. You can verify that chain from the founding record without downloading every deployment or status update.</p>
<p>For example, a standby that has durably stored block 1004 proposes taking over from that exact block. It supplies the previous leader’s signed seal. An authority that last saw block 998 can check the seal and approve the handover. The new leader records the decision in block 1005. The seal proves which history was selected. It cannot tell you whether another machine has a later block.</p>
<p>Before a planned move, the destination catches up on both the log and the <a href="{base}/design/values-and-assets/#custody">primary key material</a>. The host arranges approval under the current control policy and directs connections to the new leader.</p>
<p>By default the leader publishes after saving the block durably in its own log. A standby following published blocks can still be behind. Promoting it at an earlier block can lose acknowledged changes, including revocations. A host can require a signed receipt from a standby before publication by providing a separate replication channel.</p>
<p><strong>Planned.</strong> Automatic failover needs a way to prevent the former leader from continuing to write and to resolve conflicting decisions. The control model allows selected workers to approve promotion of an existing standby without changing membership or policy. Worker elections remain future work.</p>
</section>

<section id="views" class="page">
<h2>Views and updates</h2>
<p>The dashboard subscribes to a snapshot limited by your <a href="{base}/design/access-control/">access</a>. The primary sends related information such as node access alongside the view. Later updates replace or remove visible paths. For example, losing access to a space removes its deployments from your view even if nobody edited them. Blocks with no visible change may be skipped. Reconnecting starts a fresh view.</p>

<h3 id="members">Member subscriptions</h3>
<p>When a member connects, the primary selects a subscription mode based on the member's duties and the mode it requests. On reconnect the member reports how far it has saved each history. These positions let it resume a transfer without granting any access.</p>
<ul>
  <li><strong>Projection</strong> starts with a snapshot of the worker's assignments, pinned references, network and routes. Each subsequent block brings an update, even if nothing changed for that worker. The primary's local worker uses this mode by default.</li>
  <li><strong>Redacted</strong> adds core history for a remote <a href="{base}/design/values-and-assets/#custody">custodian</a>. The worker catches up through the block of its snapshot. Each later update includes that block's redacted core events when present. Reported-only blocks still advance its position. The worker checks the state transitions it can see and uses this history to maintain its keys. It trusts the primary's projection.</li>
  <li><strong>Entities</strong> lets the worker build its own projection. After replaying redacted core history, it receives a snapshot of its own node, its applicable profile and the exact deployment versions assigned to it. The primary determines which records the worker receives. For each subsequent block the worker applies the redacted history and changes to that set of records together.</li>
  <li><strong>Full</strong> gives a standby named in the current control record every published block. The standby checks and stores the blocks and derives its own views.</li>
</ul>
<p>Redacted and Entities workers see the same core history. For a split record, <code>unredacted</code> contains the fields every subscriber can read. The first digest in <code>commitments</code> covers the redacted fields. An Entities worker can use both to check a complete version supplied separately by the primary.</p>
<p>Set <code>OPENDEPLOY_ENTITY_REPLAY=1</code> on a worker to request Entities when it opens its usual subscription. The snapshot and updates arrive over that same connection. The worker checks the supplied versions against the log even when signature verification is off.</p>
<p>Experimental verification of signed history automatically selects Entities mode. It requires an independently trusted starting point and a history of supported signed operations. The worker also checks signatures and the permissions it can see. These checks cannot establish that the worker has the latest history or that the primary recorded every required consequence.</p>
<p>A change of mode ends the connection. After reconnecting, a worker receiving only a projection suspends custody service and retains its stored keys. Disconnecting alone leaves assignments in place.</p>
<p>A committed write can survive a dropped connection even when its reply never reaches you. Check the current state before retrying. A committed deployment edit can also precede a successful <a href="{base}/design/deployments/">rollout</a>.</p>
</section>

<section id="disk-layout" class="page">
<h2>Disk layout</h2>
<p>The Rust primary appends blocks durably before publishing changes. The materialised state file holds the results of applying those blocks and records how far it has progressed. A restart can replay newer log entries and rebuild indexes and projection paths. A dashboard snapshot lacks the history and private data needed for recovery.</p>
<p>Container output and metric samples stay on workers. Asset bytes have their own store. See <a href="{base}/guides/back-up-and-restore/">Back up and restore</a> for what to keep alongside the log.</p>
</section>
