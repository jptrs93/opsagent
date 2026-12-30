"""bunait inspect datamodel | python3 -B rust/crates/datamodel/generate_redaction_report.py

Use the codec generator's inventory. Each unredacted branch needs exactly
one reason. Shared option and union tags are listed separately.
"""
import json
import re
import sys
from html import escape
from pathlib import Path

from generate_partitions import Schema

ROOT = Path(__file__).resolve().parents[3]
ROLES = {"W": "Worker", "C": "Custodian", "O": "Other"}
WHY = {
    "Deployment": [
        ("WC", "id space_id", "Locate the version’s space for placement, network policy and release checks."),
        ("WC", "dependencies", "The exact secret, plain value and asset pins define authorised inputs. Custodians can check a requested secret against the assigned version. Workers can also resolve peer and volume targets, check moves and account for references without seeing environment keys."),
        ("W", "spec.ContainerSpec.uses_host_mounts", "Check the privilege needed on both the old and new deployment without revealing host paths."),
        ("W", "spec.ContainerSpec.container.runtime.default_volume.NoVolume spec.ContainerSpec.container.runtime.default_volume.DefaultPath",
         "Distinguish a disabled volume from an available one when checking mount targets. The AtPath case is visible but its path stays private."),
        ("W", "name", "Derive DNS labels for peers, including deployments running elsewhere."),
        ("WC", "scheduling", "Check placement constraints and identify the node eligible to publish ingress for this deployment."),
        ("W", "volume_id spec.ContainerSpec.upgrade_strategy spec.ContainerSpec.container.runtime.resources",
         "Check reservations, volume ownership and rollout state. The scheduler can choose any legal placement."),
        ("WC", "spec.ContainerSpec.networking",
         "Derive virtual routes and host port forwards. Check that an ingress target uses virtual networking."),
        ("WC", "spec.ContainerSpec.source_ref spec.ContainerSpec.artifact_sha256 spec.ContainerSpec.input_signature spec.ContainerSpec.input_digest",
         "Check the selected source version and input approval before starting a workload or releasing source credentials."),
        ("WC", "spec.ContainerSpec.service_account", "Bind workload sessions to the account in the pinned deployment version."),
    ],
    "Instance": [
        ("WC", "id node_id instance_ordinal state deployment",
         "Identify the exact version, worker, slot and lifecycle of each workload. These bound the local payload set and candidate release recipients."),
        ("O", "pending_resource ending", "Explain placement delays and how an instance ended."),
    ],
    "Node": [
        ("WC", "id status operator invite reported signing_key enrollment_signature",
         "Trace enrolment, check that the node signed its own request, distinguish worker and control roles, resolve node signatures and exclude evicted members. Worker reports supply transport pins, network addresses, capacity and release information."),
        ("W", "release capabilities profile.NodeProfileReference", "Identify the authorised agent and reconciler release pins, what the node runs with its proxy release pin, and the profile version allowed to configure this host."),
    ],
    "Secret": [
        ("WC", "id space_id purpose ingress_hostname", "Resolve version pins and check the immutable scope and purpose of the credential."),
    ],
    "PlainValue": [
        ("W", "id space_id", "Resolve a local deployment’s reference and check scope. Reading the referenced value requires separate disclosure."),
    ],
    "SecretPlacement": [
        ("O", "secret_id space_id directory_id", "Check paired creation, placement authority and directory scope independently of the sealed value."),
    ],
    "PlainValuePlacement": [
        ("O", "plain_value_id space_id directory_id", "Check paired creation, placement authority and directory scope independently of the value."),
    ],
    "Asset": [
        ("W", "id space_id content_id", "Resolve a pinned asset in its scope to an uploaded object."),
    ],
    "AssetPlacement": [
        ("O", "asset_id space_id directory_id", "Check paired creation, placement authority and directory scope independently of the upload."),
    ],
    "NetworkPolicy": [
        ("W", "id space_id action source destination ports", "Evaluate every cross-space allowance by peer, protocol and port, including rules affecting remote peers."),
    ],
    "Ingress": [
        ("WC", "id hostname listen",
         "Identify which worker may listen for the hostname and receive its certificate. Publications sharing a host port on a node need matching address selectors."),
        ("WC", "config",
         "Build HTTPS routes or TLS passthrough, check targets against placement and domain policy, and identify the exact certificate pin or ACME method."),
    ],
    "Space": [
        ("WC", "id", "Join placement, grant and custody rules to a live space."),
        ("O", "name", "Keep a readable label for operators and viewers."),
    ],
    "User": [
        ("WC", "id status invite", "Follow account creation and suspension. Check whether the user can request a write or a release."),
    ],
    "UserProfile": [
        ("WC", "user_id", "Check paired creation and identify the user authorised to rename the account. Full profiles are needed to check the email and name."),
    ],
    "VaultDirectory": [
        ("WC", "id space_id parent_id", "Check that value and secret references resolve under the expected space and directory ancestry."),
    ],
    "AssetDirectory": [
        ("W", "id space_id parent_id", "Resolve the directory ancestry and space of a referenced asset."),
    ],
    "ClusterGrantTemplate": [
        ("WC", "id builtin spec", "Expand current cluster rules and check permission targets."),
        ("O", "name", "Identify the template in policy reviews."),
    ],
    "SpaceGrantTemplate": [
        ("WC", "id space_id builtin spec", "Expand shared or local rules and enforce binding scope."),
        ("O", "name", "Identify the template in policy reviews."),
    ],
    "ClusterGrant": [
        ("WC", "id disabled builtin subjects terms", "Resolve cluster permissions for users and cluster service accounts."),
        ("O", "name", "Show a readable policy label."),
    ],
    "SpaceGrant": [
        ("WC", "id space_id disabled subjects terms", "Resolve a user or workload’s permissions in one space, including template targets and denies."),
        ("O", "name", "Show a readable policy label."),
    ],
    "Source": [
        ("WC", "id space_id available_to origin verification credential", "Check the origin, input approval, live availability and credential reference against the assignment."),
        ("O", "name", "Identify the source within its owning scope."),
    ],
    "SystemConfig": [
        ("WC", "id settings.auth settings.host.ManagedHost settings.host.SelfHosted.public.hostnames",
         "Identify the hosting model, passkey policy and candidate origins. A reference to a hidden plain value still needs resolution."),
        ("W", "network_ula_prefix", "Derive stable cluster addresses."),
        ("C", "custody_suite", "Select Standard or TDH2a rules fixed at genesis."),
        ("O", "settings.host.SelfHosted.public.listen settings.host.SelfHosted.cluster settings.host.SelfHosted.public.tls.PlainHttp settings.host.SelfHosted.public.tls.LocalCa settings.host.SelfHosted.public.tls.CertificateSecret",
         "Expose listener configuration, TLS mode and system credential references for configuration review. Credential bytes remain separate."),
        ("O", "settings.discovery", "Derive externally routed addresses."),
        ("O", "settings.retention", "Track pruning policy changes separately from actual prune operations."),
    ],
    "InstanceStatus": [
        ("O", "instance_id updated_at runner.status runner.number_of_restarts runner.last_restart_at", "Associate a runner’s state and restart history with the observed instance and time."),
    ],
    "NodeObservedStatus": [
        ("O", "node_id updated_at is_connected last_connected_at", "Track connectivity separately from node membership."),
    ],
    "AgentSession": [
        ("O", "requested_signing_key signing_key_id", "Compare the approved agent key with the exact key in the request."),
        ("O", "id session_id user_id status token.lifetime invite",
         "Trace delegation to the approving user and check approval, expiry and revocation at a proposed action."),
        ("O", "token.prefix", "Identify an issued token for audit without disclosing its hash."),
    ],
    "UserSession": [
        ("O", "id session_id user_id lifetime status", "Associate a session with its owner and bound its validity in the observed history."),
        ("O", "user_key_id", "Identify the passkey used at sign-in, if any."),
    ],
    "NixStoreGeneration": [
        ("W", "id repo", "Bind a cache reset to its repository and apply the latest generation from the record version."),
    ],
    "GuardKey": [
        ("C", "id version commitment", "Tell an established version from a pending one and check received key material against its commitment."),
    ],
    "ParticipantConnectivity": [
        ("O", "id principal_id public member", "Check publication by the appointed principal and derive its routes."),
    ],
    "PrincipalInventory": [
        ("C", "id principal_id signing_key", "Check the participant that signed this report. Material holdings remain private."),
    ],
    "GuardKeyRecovery": [
        ("C", "id guard_key_id recipient",
         "Inventory the copies of each guard version by the recipient reference they are sealed to. Only opening a copy can test its contents."),
    ],
    "DomainAllocation": [
        ("WC", "id space_id domains", "Check whether a space may publish an ingress hostname or receive its certificate."),
    ],
    "NodeAccessPolicy": [
        ("WC", "id disabled builtin nodes rule", "Decide which nodes may host a space’s workloads and thus qualify for related release checks."),
        ("O", "name", "Identify the rule for review."),
    ],
    "AcmeIssuanceAttempt": [
        ("WC", "id hostname attempt method initiator answering_nodes state certificate",
         "Bind an issuance attempt to eligible publishers, the responsible node and the exact issued certificate secret version."),
        ("W", "challenge ready_reports", "Identify the challenge to serve and track which publishers are ready."),
        ("O", "failure", "Explain an unsuccessful attempt."),
    ],
    "UserInvite": [
        ("WC", "id max_uses uses expires_at status", "Trace valid enrolment windows and use limits for new users."),
        ("O", "grants", "Record grant suggestions for approval. Only a subsequent grant gives authority."),
    ],
    "UserRecovery": [
        ("WC", "id user_id expires_at status", "Recognise a one-time identity reset and trace its effect on prior sessions."),
    ],
    "NodeInvite": [
        ("WC", "id max_uses uses expires_at status", "Trace worker admission to an available invitation at enrolment."),
    ],
    "NodeProfile": [
        ("W", "id", "Resolve the assigned profile. Only an assigned worker needs the full SSH and sudo configuration."),
    ],
    "SpaceServiceAccount": [
        ("WC", "id space_id", "Resolve the workload identity in its owning space."),
        ("O", "name", "Show a readable account label."),
    ],
    "ClusterServiceAccount": [
        ("WC", "id", "Resolve a workload identity in deployment pins, grants and sessions, including account deletion."),
        ("O", "name", "Show a readable account label."),
    ],
    "InstanceSession": [
        ("WC", "signing_public_key", "Verify service-account writes using the key endorsed by the assigned node."),
        ("WC", "id service_account instance_id node_id", "Tie the session to a specific node, live instance and permitted workload identity."),
    ],
    "UserKey": [
        ("WC", "id user_id material status", "Verify the admitted credential, new-key proofs and cascading revocation."),
        ("O", "label", "Distinguish credentials when reviewing a user's keys."),
    ],
    "UserSigningKey": [
        ("WC", "id user_id user_key_id public_key lifetime status", "Verify the exact delegation and the signing key of each write, including expiry and revocation."),
    ],
    "UserInviteKey": [
        ("WC", "id invite_id issuer_signing_key_id public_key", "Verify the signed creation of an invitation copy and bind each acceptance to its issuer and shared invitation."),
    ],
    "AgentSessionInviteKey": [
        ("WC", "id invite_id issuer_signing_key_id public_key", "Bind each agent request to a registered invitation copy. Approval of the agent’s own key is separate."),
    ],
    "NodeInviteKey": [
        ("WC", "id invite_id issuer_signing_key_id public_key", "Verify the node.enrol delegation and the signed request for this worker identity."),
    ],
    "UserRecoveryKey": [
        ("WC", "id recovery_id issuer_signing_key_id public_key target_user_id", "Check the exact account, issuer and copy key before accepting credential replacement and revocation."),
    ],
    "AgentSigningKey": [
        ("WC", "id user_key_id public_key lifetime user_id status", "Verify the owner, endorsed key, pickup, expiry and revocation independently of reported sessions."),
    ],
    "AgentSessionInvite": [
        ("WC", "id max_uses uses expires_at status user_id", "Check ownership and enforce the shared lifetime and request budget across all copies."),
    ],
    "AssetContent": [
        ("W", "id sha256 size_bytes", "Check the content and size of fetched bytes before local use."),
        ("O", "state", "Track attachment eligibility, including the uploading session and expiry while unclaimed."),
    ],
    "CustodialKey": [
        ("C", "id scope epoch state", "Resolve an established public key, detect a pending rotation and distinguish old retained epochs."),
    ],
    "CustodialKeyRecovery": [
        ("C", "id key_id recipient material.Threshold.custodian_point material.Threshold.leader_point",
         "Bind recovery to the right key and to the recipient reference the copy is sealed to. TDH2a exposes both public points for comparison with establishment evidence."),
    ],
    "CustodianPair": [
        ("C", "id key_id holder custodian_point leader_point custodian_proof leader_proof",
         "Identify a live TDH2a pair, the two public contributions and their proofs of possession. Retirement removes that pair."),
    ],
    "CustodianContribution": [
        ("C", "id offer custodian_point proof recovery_hash",
         "Bind the mint to the signed offer, holder contribution and recovery wrap digest for the reserved key."),
    ],
    "ControlWrite": [
        ("WC", "changes signatures", "Follow the root signers, the leader, the standbys, custody entitlements, wrapping recipients, participant keys and the verification policy from a pinned cluster ID or control checkpoint across every control decision. An entitlement alone grants no reveal."),
    ],
}
for name in ("LogChunk", "DeploymentMetricsChunk", "NodeMetricsChunk"):
    owner = "node_id" if name == "NodeMetricsChunk" else "deployment_id node_id"
    level = " level" if name == "LogChunk" else ""
    WHY[name] = [
        ("O", f"id {owner} day seq min_time max_time{level}", "Locate an observation in its producer’s time series."),
        ("O", "row_count size_bytes sha256", "Compare a retrieved chunk with the registered size, row count and digest."),
    ]
WHY["NodeReportedStatus"] = [
    ("O", "node_id node_version", "Relate observations to the requested node version."),
]


def labels(roles):
    return "".join(f'<small class="{key}">{label}</small>'
                   for key, label in ROLES.items() if key in roles)


def paths(fields):
    return " ".join(f"<code>{escape(field)}</code>" for field in fields)


def entry(row):
    name, stream = row["name"], row["module"]
    groups = WHY[name]
    fields = [path for _, group, _ in groups for path in group.split()]
    if sorted(fields) != sorted(row["unredacted"]):
        raise ValueError(f"Update {name} reasons for {row['unredacted']}")
    roles = "".join(key for key in ROLES if any(key in group[0] for group in groups))
    source = re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()
    if name in ("ClusterServiceAccount", "SpaceServiceAccount"):
        source = "service_account"
    elif name in ("ClusterGrant", "SpaceGrant"):
        source = "authz_grant"
    elif name in ("ClusterGrantTemplate", "SpaceGrantTemplate"):
        source = "authz_grant_template"
    link = f"datamodel/entities/{stream}/{source}.dm"
    if not (ROOT / link).is_file():
        raise ValueError(link)
    hidden = paths(row["redacted"]) or "None. The complete entity is unredacted."
    shared = ""
    if row["shared"]:
        shared = f'<p><b>Shared structure</b>{paths(row["shared"])}</p>'
    body = "".join(f'<div class="reason"><div>{paths(group.split())}</div>'
                   f'<div>{labels(role)} {escape(why)}</div></div>'
                   for role, group, why in groups)
    split = "Split" if row["redacted"] else "Whole"
    opened = " open" if name == "Deployment" else ""
    return f'''<details id="{name}" data-stream="{stream}" data-roles="{roles}" data-shape="{split}"{opened}>
<summary><span>R{row["tag"]}</span><strong>{name}</strong><span>{stream.title()} · {split}</span><span>{labels(roles)}</span></summary>
<div class="body"><a href="../../{link}">Model ↗</a><b>Unredacted</b>{body}
{shared}<p class="hidden"><b>Redacted</b>{hidden}</p></div></details>'''


HEAD = """<!doctype html>
<!-- Generated by rust/crates/datamodel/generate_redaction_report.py from bunait inspect datamodel. -->
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Entity redaction · OpenDeploy</title>
<style>
:root{color-scheme:light;--line:#d8dfe9;--ink:#19283c;--sub:#4d6077;--blue:#25579e}
*{box-sizing:border-box}
body{margin:0;background:#f4f6fa;color:var(--ink);font:15px/1.5 system-ui,sans-serif}
main{width:min(1100px,94%);margin:36px auto 64px}
h1{font-size:clamp(28px,4.8vw,48px);line-height:1.1;letter-spacing:-.045em;margin:12px 0}
header>span,b{font-size:12px;letter-spacing:.065em;text-transform:uppercase;color:var(--sub);font-weight:680}
header>span,a{color:var(--blue)}
a{text-underline-offset:.18em}
header p{max-width:76ch;margin:0 0 22px;font-size:17px}
section{display:grid;gap:14px;grid-template-columns:1fr 1fr}
article,details,.tools{background:white;border:1px solid var(--line);border-radius:10px}
article{padding:16px 20px;border-top:3px solid var(--blue)}
article+article{border-top-color:#15816d}
h2{font-size:17px;margin:0 0 6px}
article p{margin:0}article p+p{margin-top:6px}
.guide{color:var(--sub);font-size:14px;margin:16px 0}
small{display:inline-block;font-weight:620;font-size:12px;line-height:1.65;padding:0 7px;margin:0 4px 2px 0;border-radius:6px}
.W{color:#224e8a;background:#e5effe}.C{color:#12634f;background:#dcf4e9}.O{color:#505767;background:#ebedf3}
.tools{display:flex;flex-wrap:wrap;gap:8px;padding:12px;align-items:center;margin:20px 0 12px}
input,button,select{background:white;font:inherit;font-size:14px;border:1px solid #bdc9d8;border-radius:6px;padding:7px 9px;color:inherit}
input{flex:1;min-width:150px}
button{background:var(--ink);color:white;cursor:pointer;border-color:var(--ink)}
output{font-variant-numeric:tabular-nums;color:var(--sub);padding:0 6px}
details{margin-bottom:6px;scroll-margin:12px}
summary{cursor:pointer;display:grid;grid-template-columns:12px 42px minmax(0,1fr) 132px 236px;align-items:center;gap:8px;list-style:none;padding:11px 16px;border-radius:10px}
summary::-webkit-details-marker{display:none}
summary:before{content:"";width:6px;height:6px;border:solid var(--sub);border-width:0 1.5px 1.5px 0;transform:rotate(-45deg)}
[open]>summary:before{transform:rotate(45deg)}
summary:hover,[open]>summary{background:#edf3fc}
[open]>summary{border-radius:10px 10px 0 0}
summary strong{overflow-wrap:anywhere}
summary span{font-size:13px;color:var(--sub);font-variant-numeric:tabular-nums}
.body{padding:12px 20px;font-size:14px}
.body a{float:right}
.body b{display:block;margin-bottom:6px}
.reason{display:grid;grid-template-columns:1fr 1fr;gap:16px;align-items:start;padding:9px 0;border-top:1px solid var(--line)}
code{display:inline-block;max-width:100%;overflow-wrap:anywhere;font:13px/1.5 ui-monospace,monospace;background:#eff3f8;border-radius:4px;padding:1px 5px;margin-bottom:3px}
.body p{margin:6px 0}
.hidden{padding:10px 12px;background:#fbf6ee;border-radius:6px}
.hidden code{background:#f4e8d7}
footer{font-size:13px;color:var(--sub);margin-top:24px}
@media(max-width:810px){
 section,.reason{grid-template-columns:1fr;gap:6px}
 summary{grid-template-columns:10px 34px minmax(0,1fr);gap:4px;padding:12px}
 summary span:nth-last-child(-n+2){grid-column:3}
 .body{padding:12px}input{flex-basis:100%}main{margin-top:20px}
}
@media print{
 body{background:white;font-size:12px}main{margin:0;width:auto}.tools{display:none}
 details,article{break-inside:avoid}.body{font-size:12px}
}
</style></head><body><main>
<header><span>OpenDeploy &nbsp; / &nbsp; Data model review &nbsp; / &nbsp; @inventory</span>
<h1>Entity redaction</h1>
<p>The redacted core stream exposes topology and policy across the cluster. A worker can reconstruct its projection with a few complete records. <strong>Reconstruction does not authenticate the leader or authorise execution.</strong></p></header>
<section>
<article><h2>Worker · local execution</h2>
<p>The <a href="../../datamodel/protocols/cluster/connection.dm">Entities subscription</a> pairs replay with a snapshot of the worker’s own Node, its assigned NodeProfile and each Deployment version pinned by a local instance. This includes historical and terminating assignments. Pending and finalised instances need no payload. Live changes arrive atomically with each core block.</p>
<p>The <a href="../../rust/crates/projection/src/node/topology/local.rs">local builder</a> also uses Instance, NetworkPolicy, Ingress, AcmeIssuanceAttempt and SystemConfig. The intended check is whether a placement is allowed. It need never repeat the scheduler’s choice.</p></article>
<article><h2>Custodian · release evidence</h2>
<p>Core exposes the control decisions with their custody entitlements, and the public keys, epochs, proofs and recovery wrap digests. For a custodially sealed Secret, <code>commitments</code> lists the redacted partition digest, key ID digest, encrypted value digest and wrap hash in that order. These let a verifier compare proposed inputs.</p>
<p>Readers of the redacted core stream see the dependency graph. A custodian can look up an exact secret ID and version in the assigned Deployment’s declaration. It still needs authenticated, fresh history and proof that the requester may receive the value. Only a full reader can check the private indexes against the declaration. Neither check establishes that a process consumed the value.</p>
<p>For a <a href="../../rust/crates/engine/src/sources.rs">source credential</a>, check the pinned input and the current source definition against the requesting instance’s assignment.</p></article>
</section>
<div class="guide">
<p><strong>Read each path as the whole branch beneath it.</strong> Fields start unredacted. The nearest <code>[redact]</code> or <code>[unredact]</code> wins. Lists, arrays and maps stay whole. The <a href="../../rust/crates/datamodel/src/partitions.rs">codec</a> preserves field tags. Split options and unions reveal presence or variant on both sides, which must agree to merge.</p>
<p><strong>What travels.</strong> For a split <a href="../../datamodel/wire/core_stream.dm">core mutation</a>, <code>unredacted</code> carries the unredacted partition. The first digest in <code>commitments</code> is SHA-256 of the redacted partition, even if empty. Unsplit records carry the whole value in <code>unredacted</code>. Deletes omit it. Both have an empty <code>commitments</code> list. Renaming a secret changes its <a href="../../datamodel/entities/core/secret_placement.dm">placement</a> and leaves the sealed version intact. A cross-space move creates a new secret and updates the affected pins. Mixed writes carry every mutation under the same field redaction rules. Each core frame includes the reported head digest. Historical subscriptions may skip reported-only blocks, except before an epoch change and at the end of a batch.</p>
<p><strong>Roles explain why a field stays visible.</strong> Worker and Custodian include proposed checks. Other covers administration, viewer labels and reported data. Every redacted core subscriber sees the same unredacted fields, including names, infrastructure addresses and the access graph. Client views have separate access rules. A digest can expose equality and allow guesses about short values.</p>
<p><strong>Verification boundary.</strong> Workers receiving core history check <a href="../../rust/crates/engine/README.md#redacted-core-state">disclosed state transitions</a> before accepting frames. Each verifier needs only the protocol laws relevant to its guarantee. Entities mode checks full records against their commitments. The experimental <a href="../engineering/signed-core.md">authenticated mode</a> checks history, authority and visible permissions. Ordinary browser writes still lack these proofs. Freshness and the authority for a release need separate checks. Fetched inputs, software updates and reset commands also need checks before use.</p>
</div>
<div class="tools">
<input id="search" type="search" placeholder="Search entities, fields or reasons" aria-label="Search inventory">
<select id="stream" aria-label="Partition"><option value="">All partitions</option><option value="core">Core</option><option value="reported">Reported</option></select>
<select id="role" aria-label="Reason"><option value="">All roles</option><option value="W">Worker</option><option value="C">Custodian</option><option value="O">Other</option></select>
<select id="shape" aria-label="Partition shape"><option value="">Any shape</option><option>Split</option><option>Whole</option></select>
<button id="toggle" type="button">Expand all</button>
"""
TAIL = """
<footer>Generated from the same entity annotations as the Rust codecs.
<a href="../../rust/crates/datamodel/generate_redaction_report.py">Review reasons and regenerate</a></footer>
</main><script>
const byId = id => document.getElementById(id);
const rows = [...document.querySelectorAll('details')];
const visible = () => rows.filter(row => !row.hidden);
function update() {
  const shown = visible();
  byId('count').textContent = shown.length + ' / ' + rows.length;
  byId('toggle').disabled = !shown.length;
  byId('toggle').textContent = shown.length && shown.every(row => row.open) ? 'Collapse all' : 'Expand all';
}
function filter() {
  const query = byId('search').value.toLowerCase().trim();
  for (const row of rows) {
    row.hidden = !row.textContent.toLowerCase().includes(query)
      || !row.dataset.roles.includes(byId('role').value)
      || !row.dataset.stream.includes(byId('stream').value)
      || !row.dataset.shape.includes(byId('shape').value);
  }
  update();
}
document.querySelector('.tools').addEventListener('input', filter);
byId('toggle').onclick = () => {
  const shown = visible();
  const expand = shown.some(row => !row.open);
  for (const row of shown) row.open = expand;
  update();
};
for (const row of rows) row.addEventListener('toggle', update);
let closed;
window.onbeforeprint = () => {
  closed = visible().filter(row => !row.open);
  for (const row of closed) row.open = true;
};
window.onafterprint = () => { for (const row of closed) row.open = false; };
function reveal() {
  const row = byId(location.hash.slice(1));
  if (row instanceof HTMLDetailsElement) row.open = true;
}
window.onhashchange = reveal;
filter();
reveal();
</script></body></html>
"""


if __name__ == "__main__":
    rows = list(Schema(json.load(sys.stdin)).manifest())
    if set(WHY) != {row["name"] for row in rows}:
        raise ValueError("Update the redaction report for the current roots")
    count = f'<output id="count">{len(rows)} / {len(rows)}</output></div>\n'
    core = sum(row["module"] == "core" for row in rows)
    head = HEAD.replace("@inventory", f"{core} core · {len(rows) - core} reported")
    page = head + count + "\n".join(map(entry, rows)) + TAIL
    (ROOT / "docs/future-work/entity-redaction-report.html").write_text(page)
