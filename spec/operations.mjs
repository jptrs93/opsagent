// Names, IDs and declaration paths come from Bunait. Keep the per-operation
// proof and acceptance rules explicit so a new operation cannot inherit a default.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const allocation = 'Assigned IDs';
const references = 'References';
const sealing = 'Guard seal';
const binding = 'Node binding';

export const changeRules = new Map([
  [allocation, 'assigned-ids'],
  [references, 'references-within-a-write'],
  [sealing, 'operation-specific-transformations'],
  [binding, 'operation-specific-transformations'],
]);

// Each row lists evidence, permitted transformations and the effect.
// An empty transformation list preserves the complete proposal.
const client = {
  PasskeyLogin: ['Login assertion', null, 'The leader looks up the active key by credential ID and verifies the [assertion](#user-login) against the challenge and public origin. Only the read session enters Reported.'],
  KeyLogin: ['Login challenge', null, 'The client signs the [login digest](#signing-inputs) and returns the username, public key and signature. The public key must match an active credential of that user. Ed25519 uses a 32-byte public key. ES256 uses a 65-byte uncompressed P-256 point and a fixed-width 64-byte signature. Only the read session enters Reported.'],
  RevokeSession: ['Connection', [], 'The owner in person changes an active UserSession to Revoked. The leader verifies any supplied proof. When the owner revokes the current session, the receipt contains only committed block metadata and the connection closes.'],
  RevokeAgentSession: ['Connection', [], 'The owner in person rejects a pending AgentSession or revokes an approved or active one. An agent may revoke its own active session. The leader verifies any supplied proof.'],
  RewrapRecovery: ['Root write proof', [allocation], 'The root submits new recovery copies for the current recipients.'],
  RetireRecoveryCopies: ['Root write proof', [], 'The root retires earlier recovery copies after checking the replacements.'],
  RecoverRootAdmin: ['Root write proof', [allocation], 'The root threshold authorises account reactivation if needed, revocation of the old keys in ascending ID order and creation of the replacement. [EndSessions](#operation-System.EndSessions) follows where required.'],
  AcceptInvite: ['Copy key', [allocation, references], 'The write creates the locked user, profile and initial credential. ConsumeUserInvite follows immediately.'],
  RedeemRecovery: ['Copy key', [allocation], 'The proposal updates the user to RecoveringLocked, consumes the recovery, revokes all live permanent keys in ascending ID order and creates the replacement. The previous key set can be empty. [EndSessions](#operation-System.EndSessions) follows where required.'],
  CreateInvite: ['Temporary user key', [allocation], 'The issuer creates a user invitation with its shared policy.'],
  CreateRecovery: ['Temporary user key', [allocation], 'The issuer creates a single-use recovery for the specified user.'],
  RequestAgentSession: ['Signed intent', null, 'The leader records a pending session and counts one use with ConsumeAgentInvite.'],
  CollectAgentSession: ['Agent key', [], 'Polling writes nothing. Activation updates the key immediately before ActivateAgentSession.'],
  EntityWrites: ['Author key', [allocation, binding], 'Placeholders are prohibited. File placement creates take their ID from the preceding resource create. A rename updates only the placement. An active user acting in person can rename their account by changing only the name in the complete next UserProfile version. Changes can trigger RevokePasskeys, AttachAssetContent, ObserveNode, PrepareCustody, scheduling and certificate reconciliation.'],
  ResetNixStore: ['TrustedLeader', null, 'The leader creates or advances the repository generation.'],
  EnrollmentRequest: ['Copy key', [allocation], 'The leader verifies the enrolment signature of the node signing key and its binding to the TLS key fingerprint. Creation of the pending node immediately precedes ConsumeNodeInvite.'],
  DeploymentMove: ['Author key', [allocation, references], 'Any grant or template edits require a permanent user key. The verifier checks the clone, referring edits and deletion. The leader reconciles affected deployments.'],
  PlainValueMove: ['Author key', [allocation, references], 'The verifier checks both file pairs, the unchanged name, the clone, deployment pins and deletion. The leader reconciles affected deployments.'],
  AssetMove: ['Author key', [allocation, references], 'The verifier checks both file pairs, the unchanged name, the clone, deployment pins and deletion. The leader reconciles affected deployments.'],
  SecretValue: ['Author key', [allocation, sealing], 'The author seals the value to the key of its scope. Creation includes a placement immediately after the secret. The leader applies the guard seal to the first secret and reconciles affected deployments. The author supplies any repins.'],
  RotateCustodialKeys: ['Author key', [allocation], 'The signed proposal creates one pending CustodialKey with ID zero and the next epoch of the chosen scope. The highest epoch must be established. A receipt confirms reservation. AcquireCustody establishes the public key and recovery copy separately.'],
  RotateGuardKey: ['Author key', [allocation], 'The signed proposal creates one GuardKey with ID zero, the next version and no commitment. A pending version precludes another reservation. The assigned ID equals the version. EstablishGuardKey commits the new key and recovery copy separately.'],
  SecretMove: ['Author key', [allocation, references, sealing], 'The clone requires fresh encrypted material and a new placement with the same name. The verifier checks pins and deletion. The leader reconciles affected deployments.'],
  UserApproval: ['User key', [allocation], 'The proof includes the admission digest even for rejection. Activation requires a permanent key. Only initial approval can add grants.', 'Admission'],
  EnableWrites: ['Permanent user key', [allocation], 'The user creates a temporary signing key independently of read access.'],
  RevokeUserSigningKey: ['Temporary user key', [], 'The owner in person changes an active temporary key to Revoked. Read sessions remain valid.'],
  RevokeUserKey: ['Permanent user key', [], 'The owner in person changes an active permanent key to Revoked. At least one active permanent credential must remain. Delegations from the revoked key become invalid immediately.'],
  RegisterUserKey: ['Permanent user key', [allocation], 'An existing permanent key endorses the new public credential.'],
  AdmitAdmin: ['Root write proof', [allocation, references], 'The write creates the administrator, profile, grant and permanent credential together.'],
  RegisterLinkKey: ['Temporary user key', [allocation], 'The issuer registers a copy key before sharing the link. Registration consumes no use.'],
  ApproveAgentKey: ['Temporary user key', [allocation], 'Approval of the requested key immediately precedes ApproveAgentSession.'],
  RevokeAgentSigningKey: ['User or agent key', [], 'The owner in person revokes a key awaiting collection or an active key. An agent can revoke its own active key by signing with it. Read access is independent.'],
  RevokeLink: ['Temporary user key', [], 'An authorised user in person changes an active UserInvite, NodeInvite, AgentSessionInvite or UserRecovery to Revoked. This invalidates every registered copy.'],
};

const cluster = {
  InstanceStatuses: ['Node key', [], 'The status key is the instance ID. Each consecutive version requires validation, including repeated updates in one write. Scheduling may follow.'],
  AcmeAttemptFailure: ['Principal key', [], 'The leader reports failure. The leader reconciles certificate demand.'],
  AcmeAttemptReport: ['Node key', [], 'The node reports progress. The leader reconciles certificate demand.'],
  AcmeAttemptCertificate: ['Node key', [allocation, references, sealing], 'The leader seals the certificate secret, resolves its pin on creation, checks the issuance attempt and reconciles demand.'],
  PublishConnectivity: ['Principal key', [allocation], 'A leader, standby or distributor creates or updates its own route record. Empty lists withdraw the routes.'],
  ReportInventory: ['Principal key', [allocation], 'A leader, standby or custodian reports its own complete inventory under its current signing key.'],
  NodeReport: ['Node key', [], 'The node supplies a complete update that preserves the operator profile. Scheduling may follow.'],
  NodeStatus: ['Node key', [], 'The node ID is the key of NodeReportedStatus in Reported.'],
  InstanceSession: ['Node key', [allocation], 'The assigned node binds a workload key and service account to the running instance.'],
  RewrapCustody: ['Principal key', [allocation], 'An entitled holder or the leader for leader scope creates one recovery copy for an established custodial key.'],
  AcquireCustody: ['Principal key', [allocation], 'The mint contribution binds the entitlement or leader group and the recovery destination. The leader contributes for leader scope. System.AcquireCustody establishes the key immediately afterwards.'],
};

// These exchanges do not record events under their own operation IDs.
const exchanges = {
  'Client.CreateSignedLink': 'The exchange carries CreateInvite or CreateRecovery. The write records the inner operation ID.',
  'Client.SubmitSignedLink': 'The exchange carries AcceptInvite or RedeemRecovery.',
  'Client.CheckSignedLink': 'The leader checks possession of the copy key before returning the redemption context.',
  'Client.RootRecovery': 'One current root signer answers a [single-use challenge](#signing-inputs) bound to the cluster and exchange. The signer verifies the control sequence from its pin. The response includes the head and seal signature, custody suite, established custodial keys, guard key records, coverage and pending reconciliation work. It contains no recovery copies.',
  'Client.ReadControl': 'Fetch a page of signed control history and public routes. The reader verifies the [control extension](#control-sequence-delivery) before trusting a new key.',
  'Client.ControlStatus': 'A session with `cluster.view` receives the control sequence number, head, materialised state, recovery coverage and pending work. Compare the state and head with the verified sequence. Recovery coverage and pending work are leader reports.',
  'Client.SubmitControl': 'Anyone may relay an ordinary signed decision. The serving leader verifies it under the preceding control state and records it through System.ApplyControl. A change of leader requires [handover](#leadership-and-handover). Leader signing key replacement has its own procedure.',
  'Client.RecoveryCopies': 'One current root signer answers a one-use challenge to obtain encrypted recovery copies.',
  'Client.RestoreCustody': 'A root signer authenticates the recovery request. The recovery client verifies the live entitlement and seals to the requesting principal’s one-time key. Under TDH2a System.AcquireCustody records the pair of the join.',
  'Client.RootAdmins': 'The leader verifies the challenge response of one signer of the root before listing administrators.',
  'Client.Logout': 'The leader clears the connection binding and ends the subscription. The session remains valid for [resumption](#operation-Client.ResumeSession).',
  'Client.UploadAsset': 'RegisterAssetContent records an unclaimed upload. Attachment requires a subsequent asset write.',
  'Client.RevealSecret': 'The leader verifies the signed release request. The request stays outside the log.',
  'Cluster.RuntimeInputs': 'Each requested secret requires a separately verified release request.',
  'Cluster.ChunksSync': 'ReconcileChunks updates the chunk inventory when needed.',
  'Cluster.ChunksUploaded': 'ArchiveChunks records confirmed uploads.',
  'Cluster.Connect': 'Exchange the protocol version and [advance control](#control-sequence-delivery) before relying on the authenticated peer as leader.',
  'Cluster.Distribute': 'An appointed distributor serves a [worker projection](#delegated-projections) at an agreed control head.',
  'Cluster.Subscribe': 'The leader selects a [history mode](#history-modes) from committed roles and operational cursors. The member checks the evidence before applying its view.',
  'Cluster.AcquirePrimaryMaterial': 'A standby sends a signed key request and the leader answers with a signed key transfer. Nothing enters Core.',
  'Cluster.TransferCustody': 'The exchange routes a transfer from an existing holder.',
  'Cluster.Contribute': 'The exchange requests a contribution to a release.',
  'Client.EnrollmentStatus': 'A member proves possession of its TLS key. The leader checks current membership and returns the identity, routes and signed control history. Collection consumes no invitation and creates no write.',
  'Client.Head': 'Read the current committed position.',
  'Client.ResumeSession': 'Bind a valid session to an unauthenticated connection.',
  'Client.Subscribe': 'Receive the current head followed by matching commit positions strictly above it in order. Omit the series to follow every commit. Logout ends the stream.',
  'Client.DeploymentHistory': 'Read the history of a visible deployment.',
  'Client.AuthMethods': 'Read the public sign-in policy.',
  'Client.Account': 'Read the account and signing context of the bound user.',
  'Client.StateSnapshot': 'Read the complete visible state at one committed head.',
  'Client.SubscribeState': 'Sidecars precede the initial snapshot. Apply subsequent changes, sidecars and heartbeats in order. Accept updates already in flight until Stopped.',
  'Client.RecentlyDeleted': 'List recently deleted deployments in reverse order of deletion.',
  'Client.DeploymentVersions': 'List available source versions for a deployment.',
  'Client.ValidateRepository': 'Check the selected origin and availability in the consuming space. Return findings without credentials.',
  'Client.Releases': 'List available software releases for a version.',
  'Client.ArchiveStatus': 'Read the status of the log and metric archives for each node.',
  'Client.DeploymentLogs': 'Read authorised deployment logs.',
  'Client.RunReport': 'Read the report of a deployment run.',
  'Client.PrepareOutput': 'Receive preparation output in order. A partial result can still end in failure.',
  'Client.Metrics': 'Read authorised metrics.',
  'Client.DownloadAsset': 'Receive the pinned asset version in order. Only Finished completes the download.',
  'Client.CheckCertificate': 'Check a certificate. For a custodial certificate the authorised client checks the key locally.',
  'Client.CustodialKey': 'Read the public write key for a scope. A pending latest epoch yields Unavailable.',
  'Cluster.SourceCredential': 'An assigned worker requests a [source credential](#source-definitions) for an exact pin through [secret release](#secret-releases).',
  'Cluster.Asset': 'Deliver the asset version the node may read.',
  'Cluster.ChunksUploadWork': 'Assign eligible uploads, excluding work already in progress.',
  'Cluster.NetworkStatus': 'Report network reconciliation progress.',
  'Cluster.QueryLogs': 'The leader requests logs from the node.',
  'Cluster.QueryMetrics': 'The leader requests metrics from the node.',
  'Cluster.PrepareOutput': 'The leader requests preparation output from the node.',
  'Cluster.IngressKey': 'Read the established ingress key. A pending latest epoch yields Unavailable.',
};

const system = {
  BootstrapAccess: ['Genesis', 'Genesis installs the first guard key and its recovery copy.'],
  ScheduleInstances: ['Leader', 'The leader records instance placement and lifecycle decisions.'],
  ObserveNode: ['Leader', 'The leader records observations and clears affected state on restoration or eviction.'],
  ReconcileCertificates: ['Leader', 'The leader reconciles issuance attempts with demand and progress.'],
  ConsumeNodeInvite: ['Leader', 'The leader counts one use immediately after EnrollmentRequest.'],
  ConsumeUserInvite: ['Leader', 'The leader counts one use immediately after AcceptInvite.'],
  ConsumeAgentInvite: ['Leader', 'The leader counts the pending request in the same block, even if approval is later refused.'],
  EndSessions: ['Leader', 'Immediately after [recovery](#signed-recovery), reject pending agent sessions and revoke approved or active ones, then revoke active unexpired user sessions, then revoke active agent invitations with time and uses left. Order each type by ascending ID. Only status changes. Author time equals block time. The write has no nonce or separate proof. A full verifier checks the complete set. A mixed write includes all mutations in the Core frame. Session changes alone are Reported only.'],
  BootstrapCluster: ['Genesis', 'Genesis installs the default space, templates, user visibility grant and placement policy. It allocates no domain.'],
  ReconcileChunks: ['Leader', 'The leader reconciles local log and metric chunk inventories.'],
  ArchiveChunks: ['Leader', 'The leader records confirmed archive locations.'],
  RegisterAssetContent: ['Leader', 'The leader registers an unclaimed upload after storage and authorisation.'],
  AttachAssetContent: ['Leader', 'The leader records adoption in the same block as the asset write.'],
  ProvisionSettings: ['Genesis', 'Genesis installs the initial cluster settings.'],
  PrepareCustody: ['Leader', 'The leader reserves the first key epoch of a new space and, at genesis, of the ingress scope and the leader scope. It deletes the pending keys of a deleted space and retires a TDH2a pair whose leader share it lost. ApplyControl makes the reservations and retirements of a control decision.'],
  AcquireCustody: ['Leader', 'The leader establishes the key and its recovery copy after minting. Under TDH2a it creates the pair of the holder, for a mint and for a later join.'],
  Prune: ['Reserved', 'A dedicated block contains one leader-signed write with no mutations. Author time equals block time. Both histories include it at the same global position.'],
  SetManagedRetention: ['Reserved', 'The leader signs a change limited to managed retention settings.'],
  ApplyControl: ['Control signatures', 'One event creates or updates ControlWrite and commits the required operational changes. Genesis is pinned by cluster ID. Each successor is authorised under the preceding control state. The event comes first in its block. An update of LeaderAssignment requires a block of its own.'],
  RevokePasskeys: ['Leader', 'The leader revokes all live passkeys immediately after an origin change, if any exist.'],
  ApproveAgentSession: ['Leader', 'The leader binds the pending session to the newly approved key.'],
  ActivateAgentSession: ['Leader', 'The leader activates the agent read session immediately after key activation.'],
  RewrapGuardKey: ['Leader', 'The leader adds a missing recovery copy for an established guard version and the current guard recipient.'],
  EstablishGuardKey: ['Leader', 'In a separate write without nonce or proposal proof, the leader records the commitment of a pending guard version, then creates one GuardKeyRecovery for the guard recipient and version in force at commit.'],
};

// A decision states these IDs in its changes. No write header carries them.
const control = {
  EntityWrites: ['Control signatures', 'Every control decision states this operation. It permits any valid combination of control mutations. The founding decision is pinned by cluster ID and carries no signature. System.ApplyControl records the decision.'],
};

export function operationRegistry(model) {
  const rules = new Map();
  function add(name, evidence, changes, effects, kind, extra) {
    if (rules.has(name)) throw new Error('Duplicate operation rule ' + name);
    const filters = [kind];
    if (extra) filters.push(extra);
    if (changes) filters.push(...(changes.length ? changes : ['Unchanged']));
    rules.set(name, { evidence, changes, effects, kind, filters });
  }
  for (const [group, table] of Object.entries({ Client: client, Cluster: cluster })) {
    for (const [name, [proof, changes, effects, extra]] of Object.entries(table)) {
      add(group + '.' + name, proof, changes, effects, changes ? 'Proposal' : 'Leader-generated', extra);
    }
  }
  for (const [name, effects] of Object.entries(exchanges)) add(name, '', null, effects, 'Exchange');
  for (const [name, [proof, effects]] of Object.entries(system)) add('System.' + name, proof, null, effects, 'System');
  for (const [name, [proof, effects]] of Object.entries(control)) add('Control.' + name, proof, null, effects, 'Control decision');

  const rows = [];
  const wire = 'wire/operation_ids.dm';
  const registry = readFileSync(join(model, wire), 'utf8');
  const partitions = new Map([...registry.match(/enum OperationPartition \{([^}]+)\}/)[1]
    .matchAll(/^\s*(\w+)@(\d+)\b/gm)].map(([, name, id]) => [name, Number(id)]));
  const ids = new Set();
  function declare(group, name, number, path) {
    const key = group + '.' + name;
    const rule = rules.get(key);
    if (!rule) throw new Error('Missing operation rule or duplicate declaration ' + key);
    rules.delete(key);
    if (number < 1 || number > 65535) throw new Error('Invalid operation number for ' + key);
    const id = partitions.get(group) * 65536 + Number(number);
    if (!Number.isInteger(id) || ids.has(id)) throw new Error('Invalid or duplicate operation ID ' + id);
    ids.add(id);
    rows.push({ group, name, number, id, path, ...rule });
  }
  for (const group of ['Client', 'Cluster']) {
    const dir = 'protocols/' + group.toLowerCase();
    for (const file of readdirSync(join(model, dir)).filter(f => f.endsWith('.dm'))) {
      const path = dir + '/' + file;
      const text = readFileSync(join(model, path), 'utf8');
      for (const [, name, number] of text.matchAll(/^\s*operation\s+(\w+)@(\d+)\b/gm)) {
        declare(group, name, number, path);
      }
    }
  }
  for (const [, kind, body] of registry.matchAll(/enum (Link|System)Operation \{([^}]+)\}/g)) {
    for (const [, name, number] of body.matchAll(/^\s*(\w+)@(\d+)\b/gm)) {
      declare(kind === 'Link' ? 'Client' : 'System', name, number, wire);
    }
  }
  const decisions = 'control/write.dm';
  const [, body] = readFileSync(join(model, decisions), 'utf8').match(/enum ControlOperation \{([^}]+)\}/);
  for (const [, name, number] of body.matchAll(/^\s*(\w+)@(\d+)\b/gm)) declare('Control', name, number, decisions);
  if (rules.size) throw new Error('Unknown operation rules ' + [...rules.keys()].join(', '));
  return rows.sort((a, b) => a.id - b.id);
}
