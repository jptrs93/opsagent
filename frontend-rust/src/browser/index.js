import {deploymentForm, instanceForm} from './model.js';
// Browser entry point. All network operations and the canonical viewer
// belong to one Rust client for the lifetime of this tunnel.
import initialize, {connect, signed_out, has_session} from '../wasm/opendeploy_browser.js';
import {assertPasskey, enrollPasskey} from '../util/webauthn.js';

import {logQuery, logView, metricQuery, metricView, sourceQuery, sourceView, versionView} from './queries.js';

let initialized;
let opening;
let browser;

export function disconnect() {
    const current = browser;
    browser = null;
    opening = null;
    current?.close();
}

export async function initialSession() {
    initialized ??= initialize();
    await initialized;
    return has_session() ? api.resumeSession() : null;
}

export function signOut() {
    disconnect();
    signed_out();
}

async function open() {
    initialized ??= initialize();
    await initialized;
    const url = new URL('/tunnel', window.location.href);
    url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const client = await connect(url.href, () => {
        if (browser === client) disconnect();
    });
    browser = client;
    return client;
}

export async function tunnel() {
    if (!opening) opening = open().catch(error => {
        opening = null;
        throw error;
    });
    return opening;
}

export function editLeaf(kind, id) {
    return browser?.edit(kind, Number(id));
}

const idle = () => {};
export async function request(op, args, interact = idle) {
    const client = await tunnel();
    return client.request(op, args, interact, assertPasskey);
}

function deploymentHistory({entries, instances}) {
    return {instances: instances.map(instanceForm), entries: entries.map(({value}) => {
        const version = value.deploymentWrapper;
        return {value: version
            ? {version: {deployment: deploymentForm(version.value), metadata: version.metadata}}
            : {status: value.instanceStatusWrapper.value}};
    })};
}

const metrics = (q, nodes, latest) => request('metrics', metricQuery(q, nodes, latest)).then(metricView);

export const api = {
    resumeSession: () => request('resumeSession'),
    authMethods: async () => {
        const methods = await request('authMethods');
        return {...methods, passkeyLoginEnabled: methods.passkeyEnabled, requirePasskey: methods.passkeyRequired};
    },
    admitAdmin: args => request('admitAdmin', args, enrollPasskey),
    rootAdmins: async proof => ({items: await request('rootAdmins', proof)}),
    createRootAdmin: ({rootKey, ...args}) => request('createRootAdmin', {proof: {rootKey}, ...args}),
    recoverRootAdmin: ({rootKey, ...args}) => request('recoverRootAdmin', {proof: {rootKey}, ...args}),
    passwordLogin: args => request('passwordLogin', args),
    passkeyLogin: () => request('passkeyLogin', {}, assertPasskey),
    passkeyRegister: () => request('passkeyRegister', {}, enrollPasskey),
    account: () => request('account'),
    renameAccount: ({name}) => request('renameAccount', name),
    changePassword: args => request('changePassword', args),
    deletePasskey: ({id}) => request('deletePasskey', id),
    rotateRootKey: () => request('rotateRootKey'),
    revokeSession: ({sessionId}) => request('revokeSession', sessionId),
    revokeAgentSession: ({sessionId}) => request('revokeAgentSession', sessionId),
    copyNodeLink: args => request('copyNodeLink', args),
    copySignedLink: args => request('copySignedLink', args),
    linkInfo: link => link.token.startsWith('signed.') ? request('signedLinkInfo', link) : request('linkInfo', link),
    setCredentials: (recovery, {token, name, password, registerPasskey}) =>
        token.startsWith('signed.') ? request('redeemSignedLink', {recovery, token, name}, enrollPasskey) :
        request(recovery ? 'redeemRecovery' : 'acceptInvite', {link: {token}, name, credentials: {password, registerPasskey}}, enrollPasskey),
    createInvite: args => request('createInvite', {...args, label: args.label || undefined}),
    createRecovery: ({userId}) => request('createRecovery', userId),
    archiveStatus: () => request('archiveStatus'),
    clusterCaFingerprint: async () => {
        const bytes = await request('clusterCaFingerprint');
        return {ca: bytes, fingerprint: 'sha256:' + Array.from(bytes, x => x.toString(16).padStart(2, '0')).join('')};
    },
    resetNixStore: ({repo}) => request('resetNixStore', repo),
    revealSecret: pin => request('revealSecret', pin).then(value => ({value})),
    checkCertificate: ({hostname, ...secret}) => request('checkCertificate', {secret, hostname}),
    unlockSecrets: proof => request('unlockSecrets', proof),
    releases: async () => ({releases: (await request('releases', '')).map(({version, binaries}) => ({version: version.id, label: version.label, time: new Date(version.time), binaries}))}),
    deploymentHistory: ({deploymentId}) => request('deploymentHistory', deploymentId).then(deploymentHistory),
    recentlyDeleted: args => request('recentlyDeleted', args).then(page => ({...page, items: page.items.map(item => ({
        ...item, last: {deployment: deploymentForm(item.last.value), metadata: item.last.metadata},
    }))})),
    deploymentVersions: async args => versionView(args.deploymentId, await request('deploymentVersions', args)),
    validateRepository: async ({source}) => {
        const query = sourceQuery(source);
        return sourceView(query, await request('validateRepository', {source: query}));
    },
    runReport: async args => {
        const report = await request('runReport', args);
        return {...report, running: !report.stoppedAt};
    },
    queryLogs: args => request('deploymentLogs', logQuery(args)).then(logView),
    nodeMetrics: args => metrics(args, true, false),
    latestNodeMetrics: args => metrics(args, true, true),
    metrics: args => metrics(args, false, false),
    latestMetrics: () => request('overviewMetrics').then(metricView),
};
