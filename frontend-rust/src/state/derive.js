import van from 'vanjs-core';
import {deriveDeploymentRows} from './deploymentMerge.js';
import {formatIpAddress} from '../lib/ipaddr.js';
import {stateStats} from '../lib/stateStats.js';
import {NODE_PROFILE, SERVICE_ACCOUNT, entityOf} from './tree.js';
import {machineDevices, machineSummary} from '../lib/nodeCapacity.js';
import {userRejected} from '../lib/userLinks.js';

// deploymentsS is the one-row-per-desired-deployment UI view. Each row merges
// the latest desired config with all non-final instances and keeps
// newest-instance aliases for consumers that only need one runtime.
export const ingressesS = van.state([]);
export const deploymentsS = van.state([]);
// usersMapS holds a Map<userId, {name, createdAt}> for resolving
// display names and account dates. Timestamps are unix millis, 0 when unknown.
export const usersMapS = van.state(new Map());
export const machinesS = van.state([]);
export const nodesS = van.state([]);
export const nodeStatusesS = van.state([]);
export const enrollmentsS = van.state([]);
// agentSessionsS and userSessionsS hold only the signed-in user's own sessions,
// newest first; the server filters the stream before sending them.
export const agentSessionsS = van.state([]);
export const userSessionsS = van.state([]);
// agentSessionInvitesS holds the agent links of the signed-in user, newest
// first.
export const agentSessionInvitesS = van.state([]);
// userInvitesS and userRecoveriesS hold the invites and the recovery links of
// the cluster, newest first. Only a cluster admin is sent them.
export const userInvitesS = van.state([]);
// nodeInvitesS holds the node invites, which a viewer of nodes is sent.
export const nodeInvitesS = van.state([]);
export const userRecoveriesS = van.state([]);
export const secretRefsS = van.state([]);
export const plainValueRefsS = van.state([]);
export const secretsStatusS = van.state(null);
export const backupStatusS = van.state(null);
export const secretMetasS = van.state([]);
export const plainValuesS = van.state([]);
// vaultDirectoriesS holds the shared secrets/plain values folder tree across all
// spaces; parentId 0 is a space's implicit root.
export const vaultDirectoriesS = van.state([]);
export const assetMetasS = van.state([]);
// assetDirectoriesS holds the asset folder tree across all spaces; parentId 0
// is a space's implicit root. Directories carry `key`, not `name`.
export const assetDirectoriesS = van.state([]);
export const systemConfigS = van.state(null);
export const authzTemplatesS = van.state([]);
export const authzGrantsS = van.state([]);
// Network policy rows derive the latest live event per policy.
export const networkPoliciesS = van.state([]);
// Space domain policy rows carry the block of their last write, the
// expectedBlockSeq of an update.
export const spaceDomainPoliciesS = van.state([]);
export const nodeAccessPoliciesS = van.state([]);
// nodeProfilesS holds the node profiles by id order. Only a viewer of the
// cluster settings is sent them.
export const nodeProfilesS = van.state([]);
// serviceAccountsS holds the service accounts the viewer sees, by name,
// each with the version of its last write.
export const serviceAccountsS = van.state([]);
export const acmeAttemptsS = van.state([]);
// ingressDiagnosticsS arrives as a full snapshot whenever the primary
// re-renders the cluster network map: per-deployment ingress warnings.
export const ingressDiagnosticsS = van.state([]);
export const SEEDED_SPACES = [{id: 0, name: '_system'}, {id: 1, name: 'global'}];

export const spacesS = van.state(SEEDED_SPACES);

export const blockSeqS = van.state(0);
// stateStatsS is what the State page reads: the head of the log and the
// count of each entity table. It is null for any viewer but a cluster admin.
export const stateStatsS = van.state(null);
const sortByName = items => [...items].sort((a, b) => (a.name || '').localeCompare(b.name || '') || Number(a.id) - Number(b.id));
const newestFirst = map => [...map.values()].sort((a, b) => new Date(b.createdAt) - new Date(a.createdAt));
const sortAssets = items =>[...items].sort((a, b) => (a.key || '').localeCompare(b.key || '') || Number(a.id) - Number(b.id));

// A value pin addresses the write that changed the value facet, never a later
// rename or space move carrying that value forward.
export const valueVersions = history => history.filter((event, i) => i === 0 || event.valueVersion !== history[i - 1].valueVersion)
    .map(event => ({version: event.valueVersion, createdAt: new Date(event.eventTime), author: event.author,
        value: event.value.value, sha256: event.value.sha256, sizeBytes: event.value.sizeBytes, blockSeq: event.blockSeq})).reverse();

const valueViewModel = (history, idField) => {
    const event = history.at(-1);
    if (!event) return undefined;
    return {
        id: event[idField], version: event.valueVersion, blockSeq: event.blockSeq, fs: event.value.fs,
        spaceId: event.value.spaceId,
        name: event.value.fs?.key || '', key: event.value.fs?.key || '',
        vaultDirectoryId: Number(event.value.fs?.directoryId || 0), directoryId: Number(event.value.fs?.directoryId || 0),
    };
};
export const secretViewModel = history => ({...valueViewModel(history, 'secretId'), versions: valueVersions(history)});
export const plainValueViewModel = history => ({...valueViewModel(history, 'plainValueId'), valueVersions: valueVersions(history)});
export const assetViewModel = history => ({...valueViewModel(history, 'assetId'), contentVersions: valueVersions(history)});

export const expandValueVersionRefs = metas => (metas || []).flatMap(meta => (meta.valueVersions || meta.versions || []).map(ref => ({
    stableId: meta.id, name: meta.name, spaceId: meta.spaceId, directoryId: Number(meta.vaultDirectoryId || 0),
    version: ref.version, value: ref.value, createdAt: ref.createdAt, author: ref.author,
})));

const memberStatus = status => status === 3 || status === 4;
const base64 = bytes => btoa(String.fromCharCode(...bytes));
const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
export const nodeViewModel = (event, access, reported, keys) => ({
    id: event.nodeId, blockSeq: event.blockSeq,
    name: event.value.operator?.name || '', fingerprint: keys.fingerprint(event.value.signingKey),
    tlsKey: event.value.reported?.tlsKeyFingerprint ? hex(event.value.reported.tlsKeyFingerprint) : '',
    signingKey: hex(event.value.signingKey.publicKey), principalId: Number(event.value.principalId || 0),
    isLeader: !!access?.leader, isStandby: !!access?.standby,
    allowedSpaces: (access?.runDeploymentSpaces || []).map(Number),
    enrolledAt: new Date(event.value.operator?.enrolledTime || 0),
    status: event.value.status, invite: Number(event.value.invite || 0),
    draining: event.value.status === 4, evicted: event.value.status === 5, eventTime: event.eventTime || 0,
    addresses: event.value.reported?.underlayAddress ? [formatIpAddress(event.value.reported.underlayAddress)] : [],
    hostAddresses: (event.value.reported?.hostAddresses || []).map(formatIpAddress),
    wgPublicKey: event.value.reported?.wgPublicKey ? base64(event.value.reported.wgPublicKey) : '',
    capacity: event.value.reported?.capacity,
    capacitySummary: machineSummary(event.value.reported), gpus: machineDevices(event.value.reported),
    architecture: Number(event.value.reported?.architecture || 0),
    ...softwareView(event.value, Number(event.version || 0), reported),
    ...profileView(event.value.profile),
});

// A node references a shared profile at a version, or holds a profile of
// its own inline.
const profileView = profile => {
    const reference = profile?.value?.reference;
    return {
        profileId: reference ? Number(reference.profileId) : 0, profileVersion: reference ? Number(reference.version) : 0,
        inlineProfile: !!profile?.value?.inline,
    };
};

// softwareView is what a node is to run and how the node stands against
// it. reported is the latest status the node stated of its reconciliation,
// which names the version of the node it is of: settled says that it is of
// the version the tree holds, and every failure is read from a settled
// status alone. A failure is the cause the node states of a part, and null
// for a part that did not fail. The node states externalTime while it runs
// an install made on the machine, and held says that it keeps that install
// over the release the cluster states, whose time is not later.
export const softwareView = (node, version, reported) => {
    const settled = !!reported && Number(reported.nodeVersion) === version;
    const failure = part => (settled && Number(reported.failures?.[part] || 0)) || null;
    const containers = node.capabilities?.containers;
    const externalTime = node.reported?.release?.externalTime;
    return {
        agentVersion: node.reported?.release?.version || '', netVersion: reported?.proxy?.version || '',
        agentWanted: node.release?.version || '', proxyWanted: containers?.proxy?.version || '',
        release: node.release, proxy: containers?.proxy, containers: !!containers,
        externalTime, held: externalTime != null && !!node.release && Number(node.release.time) <= Number(externalTime),
        settled,
        agentFailure: failure('release'), proxyFailure: failure('proxy'),
        sshFailure: failure('profileSsh'), sudoFailure: failure('profileSudo'), dependenciesFailure: failure('dependencies'),
        missingAccounts: settled ? reported.missingAccounts || [] : [],
        runtimeVersions: reported?.runtimeVersions || {},
        nvidiaDriverVersion: reported?.nvidiaDriverVersion || '',
        nvidiaToolkitVersion: reported?.nvidiaContainerToolkitVersion || '',
    };
};

export const authzGrantViewModel = event => ({
    ...event.value, id: event.authzGrantId, blockSeq: event.blockSeq, author: event.author, createdAt: event.createdTime,
});

// A node is not a member until a user accepts its request for enrolment.
// The rows are the nodes that are not members and not evicted: a request
// that is open (status 1), and one that a user rejected.
export function deriveEnrollments(tree, keys) {
    return [...tree.nodes.values()].filter(event => event.value.status !== 5 && !memberStatus(event.value.status)).map(event => {
        const observed = tree.nodeObservedStatuses.get(event.nodeId) || {};
        return {
            id: event.nodeId, blockSeq: event.blockSeq,
            createdAt: new Date(event.createdTime), invite: Number(event.value.invite || 0),
            fingerprint: keys.fingerprint(event.value.signingKey), signed: keys.signed(event.value),
            requestingIpAddress: observed.remoteAddress || '',
            underlayAddress: event.value.reported?.underlayAddress ? formatIpAddress(event.value.reported.underlayAddress) : '',
            hostAddresses: (event.value.reported?.hostAddresses || []).map(formatIpAddress),
            agentVersion: event.value.reported?.release?.version || '', isConnected: observed.isConnected === true,
            status: event.value.status,
        };
    }).sort((a, b) => b.createdAt - a.createdAt || b.id - a.id);
}

// Called once after an entire transaction has reduced. VanJS batches these
// assignments into one render; unaffected collection states retain identity.
export function publishDerived(tree, changed, keys) {
    const any = (...names) => names.some(name => changed.has(name));
    blockSeqS.val = tree.blockSeq;
    if (any('ingresses')) ingressesS.val = [...tree.ingresses.values()].sort((a,b) => a.hostname.localeCompare(b.hostname));
    if (any('deployments', 'instances', 'instanceStatuses')) deploymentsS.val = deriveDeploymentRows(tree);
    if (any('nodes', 'nodeObservedStatuses', 'nodeReportedStatuses', 'nodeAccess')) {
        const events = [...tree.nodes.values()];
        const access = new Map((tree.nodeAccess?.items || []).map(item => [Number(item.nodeId), item]));
        const withAccess = event => nodeViewModel(event, access.get(event.nodeId), tree.nodeReportedStatuses.get(event.nodeId), keys);
        nodesS.val = sortByName(events.filter(e => memberStatus(e.value.status)).map(withAccess));
        nodeStatusesS.val = [...tree.nodeObservedStatuses.values()];
        enrollmentsS.val = deriveEnrollments(tree, keys);
        machinesS.val = [...nodesS.val, ...sortByName(events.filter(e => e.value.status === 5).map(withAccess))].map(node => {
            const status = node.evicted ? {} : tree.nodeObservedStatuses.get(node.id) || {};
            return {...node, connected: status.isConnected === true, connectedAt: status.lastConnectedAt};
        });
    }
    if (any('users')) usersMapS.val = new Map([...tree.users].filter(([, user]) => !userRejected(user)).map(([id, user]) => [id, {...user, createdAt: Number(user.createdAt || 0)}]));
    if (any('agentSessions')) agentSessionsS.val = newestFirst(tree.agentSessions);
    if (any('userSessions')) userSessionsS.val = newestFirst(tree.userSessions);
    if (any('agentSessionInvites')) agentSessionInvitesS.val = newestFirst(tree.agentSessionInvites);
    if (any('userInvites')) userInvitesS.val = newestFirst(tree.userInvites);
    if (any('nodeInvites')) nodeInvitesS.val = newestFirst(tree.nodeInvites);
    if (any('nodeProfiles')) nodeProfilesS.val = [...tree.nodeProfiles.values()]
        .map(profile => ({...profile, version: entityOf(tree, NODE_PROFILE, profile.id)?.version || 0}))
        .sort((a, b) => Number(a.id) - Number(b.id));
    if (any('serviceAccounts')) serviceAccountsS.val = sortByName([...tree.serviceAccounts.values()]
        .map(account => ({...account, id: Number(account.id), version: entityOf(tree, SERVICE_ACCOUNT, account.id)?.version || 0})));
    if (any('userRecoveries')) userRecoveriesS.val = newestFirst(tree.userRecoveries);
    if (any('secrets')) {secretMetasS.val = sortByName([...tree.secrets.values()].map(secretViewModel)); secretRefsS.val = expandValueVersionRefs(secretMetasS.val);}
    if (any('plainValues')) {plainValuesS.val = sortByName([...tree.plainValues.values()].map(plainValueViewModel)); plainValueRefsS.val = expandValueVersionRefs(plainValuesS.val);}
    if (any('assets')) assetMetasS.val = sortAssets([...tree.assets.values()].map(assetViewModel));
    if (any('spaces')) spacesS.val = [...tree.spaces.values()].sort((a, b) => a.id - b.id);
    if (any('vaultDirectories')) vaultDirectoriesS.val = sortByName([...tree.vaultDirectories.values()]);
    if (any('assetDirectories')) assetDirectoriesS.val = sortAssets([...tree.assetDirectories.values()]);
    if (any('networkPolicies')) networkPoliciesS.val = [...tree.networkPolicies.values()].map(e => ({...e.value, id: e.networkPolicyId, blockSeq: e.blockSeq})).sort((a, b) => a.id - b.id);
    if (any('nodeAccessPolicies')) nodeAccessPoliciesS.val = [...tree.nodeAccessPolicies.values()].map(e => ({...e.value, id: e.nodeAccessPolicyId, blockSeq: e.blockSeq})).sort((a, b) => a.id - b.id);
    if (any('spaceDomainPolicies')) spaceDomainPoliciesS.val = [...tree.spaceDomainPolicies.values()].map(e => ({...e.value, id: e.spaceDomainPolicyId, blockSeq: e.blockSeq})).sort((a, b) => a.id - b.id);
    if (any('acmeAttempts')) acmeAttemptsS.val = [...tree.acmeAttempts.values()].map(e => ({...e.value, id: e.attemptId, blockSeq: e.blockSeq, eventTime: e.eventTime})).sort((a, b) => a.id - b.id);
    if (any('authzGrants')) authzGrantsS.val = [...tree.authzGrants.values()].map(authzGrantViewModel).sort((a, b) => a.id - b.id);
    if (any('authzGrantTemplates')) authzTemplatesS.val = [...tree.authzGrantTemplates.values()].sort((a, b) => a.id - b.id);
    if (any('ingressDiagnostics')) ingressDiagnosticsS.val = tree.ingressDiagnostics?.items || [];
    if (any('counts') || (tree.head.blockSeq && tree.head.blockSeq !== stateStatsS.rawVal?.head.blockSeq)) stateStatsS.val = stateStats(tree);
    for (const [field, state] of [['secretsStatus', secretsStatusS], ['backupStatus', backupStatusS], ['systemConfig', systemConfigS]]) {
        if (any(field)) state.val = tree[field] || null;
    }
}
