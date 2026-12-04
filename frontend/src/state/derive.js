import van from 'vanjs-core';
import {deriveDeploymentRows} from './deploymentMerge.js';
import {formatIpAddress} from '../lib/ipaddr.js';
import {stateStats} from '../lib/stateStats.js';

// deploymentsS is the one-row-per-desired-deployment UI view. Each row merges
// the latest desired config with all non-final instances and keeps
// newest-instance aliases for consumers that only need one runtime.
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
// userInvitesS and userRecoveriesS hold the invites and the recovery links of
// the cluster, newest first. Only a cluster admin is sent them.
export const userInvitesS = van.state([]);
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

const memberStatus = status => status >= 4 && status <= 7;
const runSpacesByNode = tree => new Map((tree.nodeAccess?.items || []).map(item => [Number(item.nodeId), (item.runDeploymentSpaces || []).map(Number)]));
export const nodeViewModel = (event, runSpaces) => ({
    id: event.nodeId, blockSeq: event.blockSeq,
    name: event.value.operator?.name || '', identifier: event.value.reported?.identifier || '',
    roles: event.value.operator?.roles || [], allowedSpaces: runSpaces?.get(event.nodeId) || [],
    enrolledAt: new Date(event.value.operator?.enrolledTime || 0),
    status: event.value.status, enrollmentRequestedAt: event.value.enrollmentRequestedAt,
    draining: event.value.status === 6, evicted: event.value.status === 8, eventTime: event.eventTime || 0,
    addresses: event.value.reported?.underlayAddress ? [formatIpAddress(event.value.reported.underlayAddress)] : [],
    hostAddresses: (event.value.reported?.hostAddresses || []).map(formatIpAddress), hostAddressesUnknown: event.value.reported?.hostAddressesUnknown === true,
    wgPublicKey: event.value.reported?.wgPublicKey || '',
});

export const authzGrantViewModel = event => ({
    ...event.value, id: event.authzGrantId, blockSeq: event.blockSeq, author: event.author, createdAt: event.createdTime,
});

export function deriveEnrollments(tree) {
    return [...tree.nodes.values()].filter(event => event.value.status !== 8 && (event.value.enrollmentRequestedAt || !memberStatus(event.value.status))).map(event => {
        const observed = tree.nodeStatuses.get(event.nodeId) || {};
        return {
            id: event.nodeId, blockSeq: event.blockSeq,
            createdAt: new Date(event.value.enrollmentRequestedAt || event.createdTime),
            requestingMachineId: event.value.reported?.identifier || '', requestingIpAddress: observed.remoteAddress || '',
            underlayAddress: event.value.reported?.underlayAddress ? formatIpAddress(event.value.reported.underlayAddress) : '',
            hostAddresses: (event.value.reported?.hostAddresses || []).map(formatIpAddress),
            opendeployVersion: observed.opendeployVersion || '', isConnected: observed.isConnected === true,
            status: event.value.enrollmentRequestedAt ? 1 : event.value.status,
        };
    }).sort((a, b) => b.createdAt - a.createdAt || b.id - a.id);
}

// Called once after an entire transaction has reduced. VanJS batches these
// assignments into one render; unaffected collection states retain identity.
export function publishDerived(tree, changed) {
    const any = (...names) => names.some(name => changed.has(name));
    blockSeqS.val = tree.blockSeq;
    if (any('deployments', 'instances', 'instanceStatuses')) deploymentsS.val = deriveDeploymentRows(tree);
    if (any('nodes', 'nodeStatuses', 'nodeAccess')) {
        const events = [...tree.nodes.values()];
        const runSpaces = runSpacesByNode(tree);
        const withAccess = event => nodeViewModel(event, runSpaces);
        nodesS.val = sortByName(events.filter(e => memberStatus(e.value.status)).map(withAccess));
        nodeStatusesS.val = [...tree.nodeStatuses.values()];
        enrollmentsS.val = deriveEnrollments(tree);
        machinesS.val = [...nodesS.val, ...sortByName(events.filter(e => e.value.status === 8).map(withAccess))].map(node => {
            const status = node.evicted ? {} : tree.nodeStatuses.get(node.id) || {};
            return {...node, isPrimary: node.roles.includes(0), connected: status.isConnected === true, connectedAt: status.lastConnectedAt,
                runtimeVersions: status.runtimeVersions || '', opendeployVersion: status.opendeployVersion || ''};
        });
    }
    if (any('users')) usersMapS.val = new Map([...tree.users].map(([id, user]) => [id, {...user, createdAt: Number(user.createdAt || 0)}]));
    if (any('agentSessions')) agentSessionsS.val = newestFirst(tree.agentSessions);
    if (any('userSessions')) userSessionsS.val = newestFirst(tree.userSessions);
    if (any('userInvites')) userInvitesS.val = newestFirst(tree.userInvites);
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
    if (any('counts') || any('backupStatus') || tree.head.blockSeq !== (stateStatsS.rawVal?.head.blockSeq || 0)) stateStatsS.val = stateStats(tree);
    for (const [field, state] of [['secretsStatus', secretsStatusS], ['backupStatus', backupStatusS], ['systemConfig', systemConfigS]]) {
        if (any(field)) state.val = tree[field] || null;
    }
}
