import {deploymentForm, instanceForm} from './model.js';
// Browser entry point. All network operations and the canonical viewer
// belong to one Rust client for the lifetime of this tunnel.
import initialize, {connect, signed_out, has_session, generate_signing_phrase, node_fingerprint} from '../wasm/opendeploy_browser.js';
import {backupPhrase, signingPrompt} from '../components/credentialSteps.js';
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

export const nodeKeys = {
    fingerprint: signingKey => node_fingerprint(signingKey),
    signed: node => browser.enrollment_signed(node),
};

const idle = () => {};
export async function request(op, args, interact = idle) {
    const client = await tunnel();
    return client.request(op, args, interact, signingPrompt);
}

// The primary closes a tunnel with no session that sends nothing for a
// minute. A flow that asks nothing of it while its passkey prompt is open
// sends a request now and then.
const attended = interact => async options => {
    const timer = setInterval(() => request('authMethods').catch(idle), 30_000);
    try {
        return await interact(options);
    } finally {
        clearInterval(timer);
    }
};

function deploymentHistory({entries, instances}) {
    return {instances: instances.map(instanceForm), entries: entries.map(({value}) => {
        const version = value.deploymentWrapper;
        return {value: version
            ? {version: {deployment: deploymentForm(version.value), metadata: version.metadata}}
            : {status: value.instanceStatusWrapper.value}};
    })};
}

const metrics = (q, nodes, latest) => request('metrics', metricQuery(q, nodes, latest)).then(metricView);

// Confirm the backup before opening any registration exchange. Only Rust
// derives a private key and constructs the public credential.
async function enroll(op, {kind, ...args}) {
    if (kind === "phrase") Object.assign(args, await backupPhrase(generate_signing_phrase()));
    else if (kind !== "passkey") throw new Error("Choose a signing method.");
    try {
        return await request(op, args, attended(enrollPasskey));
    } finally {
        delete args.phrase;
    }
}

export const api = {
    resumeSession: () => request('resumeSession'),
    authMethods: async () => {
        const methods = await request('authMethods');
        return {...methods, passkeyLoginEnabled: methods.passkeyEnabled};
    },
    admitAdmin: args => enroll('admitAdmin', args),
    rootAdmins: args => request('rootAdmins', args),
    recoverRootAdmin: args => enroll('recoverRootAdmin', args),
    keyLogin: args => request('keyLogin', args),
    passkeyLogin: () => request('passkeyLogin', {}, assertPasskey),
    registerKey: args => enroll('registerKey', args),
    account: () => request('account'),
    revokeUserKey: id => request('revokeUserKey', id),
    controlStatus: () => request('controlStatus'),
    verifyControl: args => request('verifyControl', args),
    controlFileStatus: args => request('controlFileStatus', args),
    signControl: args => request('signControl', args),
    submitControl: args => request('submitControl', args),
    checkRecovery: args => request('checkRecovery', args),
    rotateRecipient: args => request('rotateRecipient', args),
    rewrapRecovery: args => request('rewrapRecovery', args),
    rotateCustodialKeys: scope => request('rotateCustodialKeys', scope),
    revokeSession: ({sessionId}) => request('revokeSession', sessionId),
    signingKeys: () => request('signingKeys'),
    revokeSigningKey: ({id, agent}) => request('revokeSigningKey', {id, agent}),
    copyAgentLink: id => request('copyAgentLink', id),
    approveAgentSession: ({sessionId}) => request('approveAgentSession', sessionId),
    revokeAgentSession: ({sessionId}) => request('revokeAgentSession', sessionId),
    copyNodeLink: args => request('copyNodeLink', args),
    copySignedLink: args => request('copySignedLink', args),
    linkInfo: args => request('signedLinkInfo', args),
    setCredentials: args => enroll('redeemSignedLink', args),
    createInvite: args => request('createInvite', {...args, label: args.label || undefined}),
    createRecovery: ({userId}) => request('createRecovery', userId),
    archiveStatus: () => request('archiveStatus'),
    resetNixStore: ({repo}) => request('resetNixStore', repo),
    revealSecret: pin => request('revealSecret', pin).then(value => ({value})),
    checkCertificate: ({hostname, ...secret}) => request('checkCertificate', {secret, hostname}),
    releases: async () => ({releases: (await request('releases', '')).map(({version, binaries}) => ({version: version.id, label: version.label, time: new Date(version.time), binaries}))}),
    deploymentHistory: ({deploymentId}) => request('deploymentHistory', deploymentId).then(deploymentHistory),
    recentlyDeleted: args => request('recentlyDeleted', args).then(page => ({...page, items: page.items.map(item => ({
        ...item, last: {deployment: deploymentForm(item.last.value), metadata: item.last.metadata},
    }))})),
    deploymentVersions: async args => versionView(args.deploymentId, await request('deploymentVersions', args)),
    validateRepository: async ({source, spaceId, definition}) => {
        if (!definition) throw new Error("Select a source available to this space.");
        const query = sourceQuery(source);
        return sourceView(query, await request('validateRepository', {spaceId, definition, source: query}));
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
