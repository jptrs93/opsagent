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
<p>The leader records each accepted write once in a single sequence and groups writes into numbered blocks. A write can change either or both partitions of cluster state.</p>
<ul>
  <li><strong>Core</strong> contains configuration, users, grants, signing keys, instance sessions, node facts and workload assignments.</li>
  <li><strong>Reported</strong> contains user and agent read sessions, instance status, node health and inventories of log and metric chunks.</li>
</ul>
<p>For example, when you approve an agent, your signed write registers the agent’s signing key in core. The leader records the read session approval in reported. The two writes commit in the same block. When the agent collects the approval, its key and read session become active. You can revoke them separately.</p>
<p>Each block seal records a history hash and a state root for each partition. A worker can check an agent’s signing authority from core without receiving every report. The current Rust build uses provisional state roots. The backup source must be trusted.</p>
</section>

<section id="control" class="page">
<h2>Control and leadership</h2>
<p>The cluster records the decisions about its own authority in a <strong>control sequence</strong>. A control decision states who leads, who stands by, who may hold keys and who may change these arrangements. The decisions are the versions of one record in core, beside the ordinary writes of the same log. Each decision commits together with the changes it causes. A node can therefore verify every decision without downloading every deployment or status update.</p>
<p>Control names each participant as a <strong>principal</strong>, an ID with a signing key that a decision can replace. The leader and each standby are appointments of a principal. A node is bound to the principal that carries its signing key. Enrolling a node appoints nobody.</p>
<p>The self-hosted installation runs one leader by default. A host running the Rust engine can also configure hot standbys and coordinate a handover. Each standby keeps a full copy of the log. Only the leader accepts writes and signs new blocks.</p>
<p>The <strong>leadership epoch</strong> advances only when the leader or the leader’s signing key changes. Each block states its epoch, which tells a verifier whose key signs the seal. Appointing a standby, entitling a custodian or replacing a recovery key leaves the epoch unchanged.</p>
<p>For example, a standby that has durably stored block 1004 proposes taking over from that exact block. It supplies the previous leader’s signed seal. A signer that last saw block 998 can check the seal and sign the decision. The new leader records the decision as the only write of block 1005. The seal proves which history was selected. It cannot tell you whether another machine has a later block.</p>
<p>Before a planned move, the destination catches up on both the log and the <a href="{base}/design/values-and-assets/#custody">control material</a>. The host collects the signatures the decision needs and directs connections to the new leader.</p>
<p>By default the leader publishes after saving the block durably in its own log. A standby following published blocks can still be behind. Promoting it at an earlier block can lose acknowledged changes, including revocations. A host can require a signed receipt from a standby before publication by providing a separate replication channel.</p>
<p><strong>Planned.</strong> An installed cluster has no command or page that promotes a standby. Automatic failover also needs a way to prevent the former leader from continuing to write and to resolve conflicting decisions.</p>
<p><strong>Planned.</strong> A distributor serves projections to workers in place of the leader. A decision can appoint a distributor, and nothing is served through one.</p>
</section>

<section id="root" class="page">
<h2>The root of a cluster</h2>
<p>The root is a set of principals, the <strong>root signers</strong>, with a threshold. A decision of the root needs signatures from that many different signers, and the root can make every control decision. The cluster holds no private key of its root.</p>
<p>Each decision yields a <strong>control head</strong>, a digest of the head before it, the decision and the control state that results. Signers sign the control head. The founding decision carries no signature, and its control head is the <strong>cluster ID</strong>. Whoever verifies the control sequence from a trusted cluster ID therefore verifies the root as well. The cluster ID stays fixed through every change of leader, signing key, recovery recipient and cluster CA.</p>
<p>A node that joins later can start from a <strong>control checkpoint</strong> in place of the cluster ID. Its operator vouches for the control state at that checkpoint, and the node verifies every decision after it.</p>
<p>The root decides the following. Each takes effect in the write that records the decision.</p>
<ul>
  <li><strong>The root signers</strong>, their keys and the threshold. A threshold of the incoming signers signs such a change as well, which proves that their keys exist.</li>
  <li><strong>The leader and the standbys.</strong></li>
  <li><strong><a href="{base}/design/values-and-assets/#entitlements">Custody entitlements</a></strong>, the scopes whose keys a principal may hold.</li>
  <li><strong>Two <a href="{base}/design/values-and-assets/#recovery">recovery recipients</a></strong>, the custody recipient and the guard recipient. The log holds a recovery copy of each of the cluster’s keys for one of them.</li>
  <li><strong>The write trust</strong> and the least verification a worker or a custodian runs with.</li>
  <li><strong>The cluster CA.</strong></li>
  <li><strong>Control grants.</strong></li>
</ul>
<p>A <strong>control grant</strong> lets one principal make some decisions alone, in place of the root. It covers any of four things: exchanging the leader with a standby, appointing and removing standbys, appointing and removing distributors, and changing custody entitlements. A hosting provider with a grant can change the standbys without holding a root key. The root revokes a grant without the consent of its holder. Every other decision needs the root, including a change of the grants themselves.</p>
<p>The root signers also authorise a few ordinary writes. A write of the root admits or recovers a cluster administrator, or adds and deletes recovery copies. Each signature covers the control head, so an accepted decision invalidates every pending decision and write that was signed before it.</p>
<p>Signers can sign at different times and on different devices. A decision or a write of the root travels as a file from one signer to the next until it has its signatures. A write of the root is accepted for seven days after its author time, where other authors have five minutes.</p>
<p>A phrase of 24 words derives one signing key and two recovery keys. The installer and <code>root create</code> make a root of this form, with a threshold of one. Whoever holds the phrase holds every power of that root. <code>root create</code> also makes a root of several signers. The root bundle is the installation file that carries the signers, the threshold and the two recovery recipients to the installer, with the signature of every signer. A recovery key that replaces one of the first two comes from no phrase and is kept as a file.</p>
<p><strong>Planned.</strong> The following parts are not built.</p>
<ul>
  <li><a href="{base}/guides/back-up-and-restore/#restore">Restoring a lost leader</a> from a backup and its recovery copies.</li>
  <li>A custodian with no node.</li>
  <li>Deleting superseded recovery copies without an operator.</li>
  <li>Root signers with a P-256 key in the commands and the browser.</li>
  <li>Upgrading a cluster that an earlier release founded to the control sequence.</li>
</ul>
</section>

<section id="views" class="page">
<h2>Views and updates</h2>
<p>The dashboard subscribes to a snapshot limited by your <a href="{base}/design/access-control/">access</a>. The primary sends related information such as node access alongside the view. Later updates replace or remove visible paths. For example, losing access to a space removes its deployments from your view even if nobody edited them. Blocks with no visible change may be skipped. Reconnecting starts a fresh view.</p>

<h3 id="members">Member subscriptions</h3>
<p>When a member connects, the primary selects a subscription mode based on the member's duties and the mode it requests. On reconnect the member reports how far it has saved each history. These positions let it resume a transfer without granting any access.</p>
<ul>
  <li><strong>Projection</strong> starts with a snapshot of the worker's assignments, pinned references, network and routes. Each subsequent block brings an update, even if nothing changed for that worker. The updates carry the control sequence, which the worker verifies. The primary's local worker uses this mode by default.</li>
  <li><strong>Redacted</strong> adds core history for a remote worker whose principal holds a <a href="{base}/design/values-and-assets/#entitlements">custody entitlement</a>. The worker catches up through the block of its snapshot. Each later update includes that block's redacted core events when present. Reported-only blocks still advance its position. The worker checks the state transitions it can see and uses this history to maintain its keys. It trusts the primary's projection.</li>
  <li><strong>Entities</strong> lets the worker build its own projection. After replaying redacted core history, it receives a snapshot of its own node, its applicable profile and the exact deployment versions assigned to it. The primary determines which records the worker receives. For each subsequent block the worker applies the redacted history and changes to that set of records together.</li>
  <li><strong>Full</strong> gives a node whose principal is appointed as a standby every published block. The standby checks and stores the blocks and derives its own views.</li>
</ul>
<p>Redacted and Entities workers see the same core history. For a split record, <code>unredacted</code> contains the fields every subscriber can read. The first digest in <code>commitments</code> covers the redacted fields. An Entities worker can use both to check a complete version supplied separately by the primary.</p>
<p>Set <code>OPENDEPLOY_ENTITY_REPLAY=1</code> on a worker to request Entities when it opens its usual subscription. The snapshot and updates arrive over that same connection. The worker checks the supplied versions against the log even when signature verification is off.</p>
<p>Experimental verification of signed history automatically selects Entities mode. It requires an independently trusted starting point and a history of supported signed operations. The worker also checks signatures and the permissions it can see. These checks cannot establish that the worker has the latest history or that the primary recorded every required consequence.</p>
<p>Control states the least mode for a worker and for a custodian. A worker that connects in a mode below the minimum of its role refuses to run. Only the worker makes this check.</p>
<p>A change of mode ends the connection. After reconnecting, a worker receiving only a projection performs no custody service. Disconnecting alone leaves entitlements in place.</p>
<p>A committed write can survive a dropped connection even when its reply never reaches you. Check the current state before retrying. A committed deployment edit can also precede a successful <a href="{base}/design/deployments/">rollout</a>.</p>
</section>

<section id="disk-layout" class="page">
<h2>Disk layout</h2>
<p>The Rust primary appends blocks durably before publishing changes. The materialised state file holds the results of applying those blocks and records how far it has progressed. A restart can replay newer log entries and rebuild indexes and projection paths. A dashboard snapshot lacks the history and private data needed for recovery.</p>
<p>The data directory of a node also holds <code>node.seed</code>. The node derives its signing, TLS and WireGuard keys from this seed, and a key that encrypts its local key store. The store holds the guard key versions, scope keys and shares the node holds. A backup holds neither the seed nor the store.</p>
<p>A worker also stores the cluster ID or control checkpoint it was given and the control sequence it has verified from there. A restart resumes from that sequence.</p>
<p>Container output and metric samples stay on workers. Asset bytes have their own store. See <a href="{base}/guides/back-up-and-restore/">Back up and restore</a> for what to keep alongside the log.</p>
</section>
