// Names, IDs and declaration paths come from Bunait. Keep the per-operation
// proof and acceptance rules explicit so a new operation cannot inherit a default.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const allocation = 'Assigned IDs';
const references = 'References';
const sealing = 'Guard seal';
const preservation = 'Preserve seal';
const binding = 'Node binding';

export const changeRules = new Map([
  [allocation, 'assigned-ids'],
  [references, 'references-within-a-write'],
  [sealing, 'operation-specific-transformations'],
  [preservation, 'operation-specific-transformations'],
  [binding, 'operation-specific-transformations'],
]);

// Each row lists evidence, permitted transformations and the effect.
// An empty transformation list preserves the complete proposal.
const client = {
  PasskeyLogin: ['Login assertion', null, 'The leader issues a read session in Reported. The assertion stays outside the log.'],
  KeyLogin: ['Login challenge', null, 'The leader issues a read session in Reported after proof of key possession.'],
  RevokeSession: ['Connection', [], 'The leader revokes a read session and verifies any supplied write proof.'],
  RevokeAgentSession: ['Connection', [], 'The leader revokes an agent read session and verifies any supplied write proof.'],
  RewrapRecovery: ['Root write proof', [allocation], 'The root submits new recovery copies for the current recipients.'],
  RetireRecoveryCopies: ['Root write proof', [], 'The root retires earlier recovery copies after checking the replacements.'],
  RecoverRootAdmin: ['Root write proof', [allocation], 'The signers of the root sign the replacement key, revocations and any account reactivation. EndSessions follows where required.'],
  AcceptInvite: ['Copy key', [allocation, references], 'The write creates the locked user and initial credential. ConsumeUserInvite follows immediately.'],
  RedeemRecovery: ['Copy key', [allocation], 'The write locks the account, consumes the recovery and replaces the credentials. EndSessions follows where required.'],
  CreateInvite: ['Temporary user key', [allocation], 'The issuer creates a user invitation with its shared policy.'],
  CreateRecovery: ['Temporary user key', [allocation], 'The issuer creates a single-use recovery for the specified user.'],
  RequestAgentSession: ['Signed intent', null, 'The leader records a pending session and counts one use with ConsumeAgentInvite.'],
  CollectAgentSession: ['Agent key', [], 'Polling writes nothing. Activation updates the key immediately before ActivateAgentSession.'],
  EntityWrites: ['Author key', [allocation, binding], 'Placeholders are prohibited. Changes can trigger RevokePasskeys, AttachAssetContent, ObserveNode, PrepareCustody, scheduling and certificate reconciliation.'],
  ResetNixStore: ['TrustedLeader', null, 'The leader creates or advances the repository generation.'],
  EnrollmentRequest: ['Copy key', [allocation], 'The leader verifies the enrolment signature of the node signing key and the certificate request against the TLS key fingerprint. Creation of the pending node immediately precedes ConsumeNodeInvite.'],
  DeploymentMove: ['Author key', [allocation, references], 'Any grant or template edits require a permanent user key. The verifier checks the clone, referring edits and deletion. The leader reconciles affected deployments.'],
  PlainValueMove: ['Author key', [allocation, references], 'The verifier checks the clone, deployment pins and deletion. The leader reconciles affected deployments.'],
  AssetMove: ['Author key', [allocation, references], 'The verifier checks the clone, deployment pins and deletion. The leader reconciles affected deployments.'],
  SecretValue: ['Author key', [allocation, sealing], 'The author seals the value to the key of its scope. The leader applies the guard seal to the first secret and reconciles affected deployments. The author supplies any repins.'],
  RotateCustodialKeys: ['Author key', [allocation], 'The author reserves one pending epoch of a space, the ingress scope or the leader scope. AcquireCustody establishes its public key and recovery copy separately.'],
  RotateGuardKey: ['Author key', [allocation], 'The author reserves one pending guard key version. EstablishGuardKey states its commitment and initial recovery copy separately.'],
  SecretPlacement: ['Author key', [preservation], 'Each placement update preserves the preceding sealed value.'],
  SecretMove: ['Author key', [allocation, references, sealing], 'The clone requires fresh encrypted material. The verifier checks pins and deletion. The leader reconciles affected deployments.'],
  UserApproval: ['User key', [allocation], 'The proof includes the admission digest even for rejection. Activation requires a permanent key. Only initial approval can add grants.', 'Admission'],
  EnableWrites: ['Permanent user key', [allocation], 'The user creates a temporary signing key independently of read access.'],
  RevokeUserSigningKey: ['Temporary user key', [], 'The user revokes the named temporary key.'],
  RevokeUserKey: ['Permanent user key', [], 'Revocation of a permanent key invalidates its delegations without individual updates.'],
  RegisterUserKey: ['Permanent user key', [allocation], 'An existing permanent key endorses the new public credential.'],
  AdmitAdmin: ['Root write proof', [allocation, references], 'The write creates the administrator, grant and permanent credential together.'],
  RegisterLinkKey: ['Temporary user key', [allocation], 'The issuer registers a copy key before sharing the link. Registration consumes no use.'],
  ApproveAgentKey: ['Temporary user key', [allocation], 'Approval of the requested key immediately precedes ApproveAgentSession.'],
  RevokeAgentSigningKey: ['User or agent key', [], 'The owner or agent revokes the agent key independently of its read session.'],
  RevokeLink: ['Temporary user key', [], 'Revocation of the parent invitation or recovery invalidates all its copies.'],
};

const cluster = {
  InstanceStatuses: ['Node key', [], 'The status key is the instance ID. Each consecutive version requires validation, including repeated updates in one write. Scheduling may follow.'],
  AcmeAttemptFailure: ['Node key', [], 'The node reports failure. The leader reconciles certificate demand.'],
  AcmeAttemptReport: ['Node key', [], 'The node reports progress. The leader reconciles certificate demand.'],
  AcmeAttemptCertificate: ['Node key', [allocation, references, sealing], 'The leader seals the certificate secret, resolves its pin on creation, checks the issuance attempt and reconciles demand.'],
  NodeReport: ['Node key', [], 'The node supplies a complete update that preserves the operator profile. Scheduling may follow.'],
  NodeStatus: ['Node key', [], 'The node ID is the key of NodeReportedStatus in Reported.'],
  InstanceSession: ['Node key', [allocation], 'The assigned node binds a workload key and service account to the running instance.'],
  RewrapCustody: ['Node key', [allocation], 'An entitled holder or the leader for leader scope creates one recovery copy for an established custodial key.'],
  AcquireCustody: ['Node key', [allocation], 'The mint contribution binds the entitlement or leader group and the recovery destination. The leader contributes for leader scope. System.AcquireCustody establishes the key immediately afterwards.'],
};

// These exchanges do not record events under their own operation IDs.
const exchanges = {
  'Client.CreateSignedLink': 'The exchange carries CreateInvite or CreateRecovery.',
  'Client.SubmitSignedLink': 'The exchange carries AcceptInvite or RedeemRecovery.',
  'Client.CheckSignedLink': 'The leader checks possession of the copy key before returning the redemption context.',
  'Client.RootRecovery': 'One signer of the root reads the control sequence, the head, the public key inventory, the recovery coverage and the pending work of the key reconciler. The response holds no recovery copy.',
  'Client.RotateClusterCa': 'The signers of the root sign a control decision replacing only the cluster CA fingerprint. The System.ApplyControl write that records it replaces the four internal TLS secrets.',
  'Client.ControlStatus': 'A session with cluster.view can read control status and outstanding reconciliation work.',
  'Client.SubmitControl': 'Anyone can relay a signed decision. The leader verifies it under the preceding control state and records it through System.ApplyControl.',
  'Client.RecoveryCopies': 'One current root signer answers a one-use challenge to obtain encrypted recovery copies.',
  'Client.RestoreCustody': 'A root signer authenticates the recovery request. The recovery client verifies the live entitlement and seals to the requesting principal’s one-time key. Under TDH2a System.AcquireCustody records the pair of the join.',
  'Client.RootAdmins': 'The leader verifies the challenge response of one signer of the root before listing administrators.',
  'Client.Logout': 'The leader clears the tunnel binding. Explicit revocation uses a separate operation.',
  'Client.UploadAsset': 'RegisterAssetContent records an unclaimed upload. Attachment requires a subsequent asset write.',
  'Client.RevealSecret': 'The leader verifies the signed release request. The request stays outside the log.',
  'Cluster.RuntimeInputs': 'Each requested secret requires a separately verified release request.',
  'Cluster.ChunksSync': 'ReconcileChunks updates the chunk inventory when needed.',
  'Cluster.ChunksUploaded': 'ArchiveChunks records confirmed uploads.',
  'Cluster.Connect': 'Connection changes can trigger ObserveNode and reconciliation.',
  'Cluster.RenewCertificate': 'The leader issues a certificate for the member’s own TLS key under the existing CA.',
  'Cluster.AcquirePrimaryMaterial': 'A standby sends a signed key request and the leader answers with a signed key transfer. Nothing enters Core.',
  'Cluster.TransferCustody': 'The exchange routes a transfer from an existing holder.',
  'Cluster.Contribute': 'The exchange requests a contribution to a release.',
};

const otherExchanges = {
  Client: 'Head ResumeSession Subscribe DeploymentHistory AuthMethods Account StateSnapshot SubscribeState RecentlyDeleted DeploymentVersions ValidateRepository Releases ArchiveStatus DeploymentLogs RunReport PrepareOutput Metrics DownloadAsset CheckCertificate EnrollmentStatus CustodialKey',
  Cluster: 'GithubCredentials Asset ChunksUploadWork NetworkStatus QueryLogs QueryMetrics PrepareOutput IngressKey',
};

const system = {
  BootstrapAccess: ['Genesis', 'Genesis installs the first guard key and its recovery copy.'],
  ScheduleInstances: ['Leader', 'The leader records instance placement and lifecycle decisions.'],
  ObserveNode: ['Leader', 'The leader records observations and clears affected state on restoration or eviction.'],
  ReconcileCertificates: ['Leader', 'The leader reconciles issuance attempts with demand and progress.'],
  ConsumeNodeInvite: ['Leader', 'The leader counts one use immediately after EnrollmentRequest.'],
  ConsumeUserInvite: ['Leader', 'The leader counts one use immediately after AcceptInvite.'],
  ConsumeAgentInvite: ['Leader', 'The leader counts the pending request in the same block, even if approval is later refused.'],
  EndSessions: ['Leader', 'Recovery closes affected read sessions and revokes open agent invitations. The write is mixed when both change.'],
  BootstrapCluster: ['Genesis', 'Genesis installs initial cluster state and built-in policies.'],
  RenewPrimaryCertificate: ['Leader', 'The leader updates its certificate under the existing CA.'],
  ReconcileChunks: ['Leader', 'The leader reconciles local log and metric chunk inventories.'],
  ArchiveChunks: ['Leader', 'The leader records confirmed archive locations.'],
  RegisterAssetContent: ['Leader', 'The leader registers an unclaimed upload after storage and authorisation.'],
  AttachAssetContent: ['Leader', 'The leader records adoption in the same block as the asset write.'],
  ProvisionSettings: ['Genesis', 'Genesis installs the initial cluster settings.'],
  PrepareCustody: ['Leader', 'The leader reserves the first key epoch of a new space and, at genesis, of the ingress scope and the leader scope. It deletes the pending keys of a deleted space and retires a TDH2a pair whose leader share it lost. ApplyControl makes the reservations and retirements of a control decision.'],
  AcquireCustody: ['Leader', 'The leader establishes the key and its recovery copy after minting. Under TDH2a it creates the pair of the holder, for a mint and for a later join.'],
  Prune: ['Reserved', 'A dedicated block contains one leader-signed write with no mutations. Both histories include it.'],
  SetManagedRetention: ['Reserved', 'The leader signs a change limited to managed retention settings.'],
  ApplyControl: ['Control signatures', 'One event creates or updates ControlWrite and commits the required operational changes. Genesis is pinned by cluster ID. Each successor is authorised under the preceding control state. The event comes first in its block. An update of LeaderAssignment requires a block of its own.'],
  RevokePasskeys: ['Leader', 'The leader revokes all live passkeys immediately after an origin change, if any exist.'],
  ApproveAgentSession: ['Leader', 'The leader binds the pending session to the newly approved key.'],
  ActivateAgentSession: ['Leader', 'The leader activates the agent read session immediately after key activation.'],
  RewrapGuardKey: ['Leader', 'The leader adds a missing recovery copy for an established guard version and the current guard recipient.'],
  EstablishGuardKey: ['Leader', 'The leader states the commitment of a pending guard key version and creates its initial recovery copy in the same write.'],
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
    for (const name of otherExchanges[group].split(' ')) {
      add(group + '.' + name, '', null, '', 'Exchange');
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
