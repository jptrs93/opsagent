import {editor} from '../browser/model.js';

export const DEPLOYMENT = 1, INSTANCE = 2, NODE = 3, SECRET = 4, PLAIN_VALUE = 5, ASSET = 6, NETWORK_POLICY = 7, SPACE = 8, USER = 9,
    VAULT_DIRECTORY = 10, ASSET_DIRECTORY = 11, AUTHZ_GRANT_TEMPLATE = 12, AUTHZ_GRANT = 13, SYSTEM_CONFIG = 14,
    INSTANCE_STATUS = 15, NODE_OBSERVED_STATUS = 16, NODE_REPORTED_STATUS = 31, AGENT_SESSION = 17, USER_SESSION = 18, SPACE_DOMAIN_POLICY = 21,
    NODE_ACCESS_POLICY = 22, ACME_ISSUANCE_ATTEMPT = 26, USER_INVITE = 27, USER_RECOVERY = 28, NODE_INVITE = 29, NODE_PROFILE = 30, SERVICE_ACCOUNT = 32, INSTANCE_SESSION = 33, AGENT_SESSION_INVITE = 35,
    CUSTODIAL_KEY = 37, CUSTODIAL_KEY_RECOVERY = 38, CUSTODIAN_PAIR = 40, CUSTODIAN_CONTRIBUTION = 41, INGRESS = 43,
    USER_KEY = 44, USER_SIGNING_KEY = 45, AGENT_SIGNING_KEY = 46, USER_INVITE_KEY = 47, USER_RECOVERY_KEY = 48, NODE_INVITE_KEY = 49, AGENT_SESSION_INVITE_KEY = 50,
    NIX_STORE_GENERATION = 19, GUARD_KEY = 51, GUARD_KEY_RECOVERY = 52, CONTROL_WRITE = 53, LOG_CHUNK = 23, DEPLOYMENT_METRICS_CHUNK = 24, NODE_METRICS_CHUNK = 25;

// The kind a leaf states, as the entity type it holds and the field of the
// entity beside its metadata. A status is the leaf itself. A leaf
// of a kind that is not listed is not folded: the id of an element, a
// hostname, a nix store reset. The descriptor of a list is kept as its
// count, and the count leaf of an entity type as its counts. The fields 32
// and 35 of the core counts are retired.
export const coreCounts = [null, DEPLOYMENT, INSTANCE, NODE, SECRET, PLAIN_VALUE, ASSET, NETWORK_POLICY, SPACE, USER,
    VAULT_DIRECTORY, ASSET_DIRECTORY, AUTHZ_GRANT_TEMPLATE, AUTHZ_GRANT, SYSTEM_CONFIG, AGENT_SESSION, USER_SESSION,
    NIX_STORE_GENERATION, GUARD_KEY, SPACE_DOMAIN_POLICY, NODE_ACCESS_POLICY, ACME_ISSUANCE_ATTEMPT, USER_INVITE,
    USER_RECOVERY, NODE_INVITE, NODE_PROFILE, SERVICE_ACCOUNT, INSTANCE_SESSION, GUARD_KEY_RECOVERY, AGENT_SESSION_INVITE,
    CUSTODIAL_KEY, CUSTODIAL_KEY_RECOVERY, null, CUSTODIAN_PAIR, CUSTODIAN_CONTRIBUTION, null, INGRESS,
    USER_KEY, USER_SIGNING_KEY, AGENT_SIGNING_KEY, USER_INVITE_KEY, USER_RECOVERY_KEY, NODE_INVITE_KEY, AGENT_SESSION_INVITE_KEY,
    CONTROL_WRITE];
export const reportedCounts = [null, INSTANCE_STATUS, NODE_OBSERVED_STATUS, NODE_REPORTED_STATUS, LOG_CHUNK,
    DEPLOYMENT_METRICS_CHUNK, NODE_METRICS_CHUNK];
const kinds = {
    systemConfig: [SYSTEM_CONFIG, 'systemConfig'], node: [NODE, 'node'], networkPolicy: [NETWORK_POLICY, 'networkPolicy'],
    spaceDomainPolicy: [SPACE_DOMAIN_POLICY, 'spaceDomainPolicy'], nodeAccessPolicy: [NODE_ACCESS_POLICY, 'nodeAccessPolicy'],
    grantTemplate: [AUTHZ_GRANT_TEMPLATE, 'grantTemplate'], grant: [AUTHZ_GRANT, 'grant'],
    acmeAttempt: [ACME_ISSUANCE_ATTEMPT, 'attempt'], space: [SPACE, 'space'], deployment: [DEPLOYMENT, 'deployment'],
    ingress: [INGRESS, 'ingress'], instance: [INSTANCE, 'instance'], secret: [SECRET, 'secret'], plainValue: [PLAIN_VALUE, 'plainValue'],
    vaultDirectory: [VAULT_DIRECTORY, 'vaultDirectory'], asset: [ASSET, 'asset'], assetDirectory: [ASSET_DIRECTORY, 'assetDirectory'],
    user: [USER, 'user'], agentSession: [AGENT_SESSION, 'session'], userSession: [USER_SESSION, 'session'],
    userInvite: [USER_INVITE, 'invite'], userRecovery: [USER_RECOVERY, 'recovery'], nodeInvite: [NODE_INVITE, 'invite'],
    nodeProfile: [NODE_PROFILE, 'nodeProfile'], serviceAccount: [SERVICE_ACCOUNT, 'serviceAccount'],
    agentSessionInvite: [AGENT_SESSION_INVITE, 'invite'],
    instanceStatus: [INSTANCE_STATUS], nodeObservedStatus: [NODE_OBSERVED_STATUS], nodeReportedStatus: [NODE_REPORTED_STATUS],
};
const versioned = new Set([DEPLOYMENT, SECRET, PLAIN_VALUE, ASSET]);
const observed = new Set([INSTANCE_STATUS, NODE_OBSERVED_STATUS, NODE_REPORTED_STATUS]);

const documents = {
    [SPACE]: 'spaces', [USER]: 'users', [VAULT_DIRECTORY]: 'vaultDirectories', [ASSET_DIRECTORY]: 'assetDirectories',
    [AUTHZ_GRANT_TEMPLATE]: 'authzGrantTemplates',
    [AGENT_SESSION]: 'agentSessions', [USER_SESSION]: 'userSessions', [AGENT_SESSION_INVITE]: 'agentSessionInvites',
    [USER_INVITE]: 'userInvites', [USER_RECOVERY]: 'userRecoveries', [NODE_INVITE]: 'nodeInvites',
    [NODE_PROFILE]: 'nodeProfiles', [SERVICE_ACCOUNT]: 'serviceAccounts',
};
const histories = {[SECRET]: ['secrets', 'secretId'], [PLAIN_VALUE]: ['plainValues', 'plainValueId'], [ASSET]: ['assets', 'assetId']};
export const sidecars = ['secretsStatus', 'backupStatus', 'ingressDiagnostics', 'nodeAccess'];
export const maps = ['ingresses', 'deployments', 'instances', 'instanceStatuses', 'nodes', 'nodeObservedStatuses', 'nodeReportedStatuses', 'secrets', 'plainValues', 'assets',
    'networkPolicies', 'spaceDomainPolicies', 'nodeAccessPolicies', 'authzGrants', 'acmeAttempts', 'descriptors', 'counts', ...Object.values(documents)];

// The fields of a leaf that are the count leaf of an entity type: one of
// them, by the type.
export const countFields = ['counts', 'deploymentCounts', 'instanceCounts', 'nodeCounts', 'valueCounts', 'instanceStatusCounts', 'nodeStatusCounts', 'reconcilingCounts'];
export const wrote = (tree, type, blockSeq) => {
    if (blockSeq > (tree.wrote.get(type) || 0)) tree.wrote.set(type, blockSeq);
};

// Temporary rows read by a single render. They only include the collections
// the Rust viewer has asked the UI to refresh.
export const emptyRows = () => ({
    blockSeq: 0,
    entities: new Map(),
    wrote: new Map(),
    head: {blockSeq: 0, time: 0, writeSeq: 0, logBytes: 0},
    ...Object.fromEntries(maps.map(name => [name, new Map()])),
    systemConfig: undefined,
    ...Object.fromEntries(sidecars.map(name => [name, undefined])),
});

const AUTHOR_USER = 1, AUTHOR_SERVICE_ACCOUNT = 7, AUTHOR_AGENT = 9;

// Agents name their owner in the author field. Historical writes can
// instead identify the agent through a read session on a user event.
export const authorOf = (authorship) => {
    const kind = Number(authorship?.authorKind || 0), id = Number(authorship?.author || 0);
    const agent = kind === AUTHOR_AGENT || (kind === AUTHOR_USER && authorship?.session?.value?.agentSession != null);
    const author = {user: kind === AUTHOR_USER || agent ? id : 0, agent};
    if (kind === AUTHOR_SERVICE_ACCOUNT) author.serviceAccount = id;
    return author;
};

// metaOf is what the pages read about the last write of an entity: its block,
// which the next write names as expectedBlockSeq, its time and its author,
// beside the time the entity was created.
export const metaOf = (metadata) => ({
    createdTime: Number(metadata?.createdTime || 0),
    updatedTime: Number(metadata?.acceptance?.time || 0),
    blockSeq: Number(metadata?.acceptance?.blockSeq || 0),
    author: authorOf(metadata?.authorship),
});

// A version of a deployment as a DeploymentRecord {deployment, meta}. The
// version that deletes a deployment holds no document; previous is the
// document of the version before it.
export const deploymentRecordOf = (wrapper, previous) => ({
    deployment: wrapper?.deployment || previous,
    meta: {...metaOf(wrapper?.metadata), version: Number(wrapper?.metadata?.authorship?.version || 0), deleted: !wrapper?.deployment},
});

// descriptorKey names a path of a tree (1 core, 2 reported) in descriptors.
export const descriptorKey = (tree, path) => [tree, ...path].join('/');

// The entity a change states. A path names its entity by position: a version
// of a deployment or a value is [spaces, space, list, id, versions, version],
// a status is [..., instance or node, versions, version], a space is
// [spaces, id, space], the system config has one place, and every other
// entity is the last element of its path.
const aliases = {
    authzGrantTemplate: 'grantTemplate', authzGrant: 'grant', acmeIssuanceAttempt: 'acmeAttempt',
    optionalDeployment: 'deployment', assetView: 'asset', listDescriptor: 'list',
    coreEntityCounts: 'counts', reportedEntityCounts: 'counts', reconcilingEntityCounts: 'reconcilingCounts',
};

// A Rust wrapper always carries {metadata, value}. Components use a
// semantic property name and show an asset with its content metadata.
export function presentationLeaf(leaf) {
    const [name, wrapper] = Object.entries(leaf.value)[0];
    const field = name.replace(/Wrapper$/, '');
    const kind = aliases[field] || field;
    if (field === name) return {[kind]: wrapper};
    const entity = wrapper.value;
    const document = kind === 'asset' ? {...entity.asset, sha256: entity.sha256, sizeBytes: entity.sizeBytes} : entity;
    const metadata = wrapper.metadata;
    return {[kind]: {[kinds[kind]?.[1]]: editor(kind, document), metadata: {...metadata, createdTime: metadata.acceptance.time}}};
}

export function readLeaf(change, value = presentationLeaf(change.leaf)) {
    const kind = Object.keys(kinds).find(name => value[name] != null);
    if (!kind) return undefined;
    const [type, field] = kinds[kind];
    const path = change.path || [];
    const body = value[kind];
    const metadata = field ? body.metadata : undefined;
    // written counts the writes of the entity: the version a write of it
    // states the one after.
    const leaf = {type, id: Number(path.at(-1)), version: 0, entity: field ? body[field] : body, meta: metaOf(metadata), written: Number(metadata?.authorship?.version || 0)};
    if (type === SYSTEM_CONFIG) leaf.id = 1;
    if (type === SPACE) leaf.id = Number(path[1]);
    if (versioned.has(type)) {
        leaf.id = Number(path.at(-3));
        leaf.version = Number(path.at(-1));
        leaf.meta[type === DEPLOYMENT ? 'version' : 'valueVersion'] = leaf.version;
    }
    if (observed.has(type)) {
        leaf.id = Number(path.at(-3));
        leaf.version = Number(path.at(-1));
        leaf.written = leaf.version;
    }
    return leaf;
}

export const latestDeployment = versions => {
    let latest;
    for (const record of versions?.values() || []) if (!latest || record.meta.version > latest.meta.version) latest = record;
    return latest;
};

// A status with nothing observed stands for no status.
const emptyPayload = value => {
    if (value instanceof Date) return value.getTime() === 0;
    if (Array.isArray(value)) return value.length === 0;
    if (value && typeof value === 'object') return Object.entries(value).every(([key, item]) => key === 'exitCode' ? item == null : emptyPayload(item));
    return !value;
};
const instanceCleared = status => emptyPayload(status.preparer) && emptyPayload(status.runner);
const nodeCleared = status => !status.isConnected && emptyPayload(status.lastConnectedAt) && !status.remoteAddress;

const entries = (name, row) => ({
    put(tree, leaf) { tree[name].set(leaf.id, row(leaf)); return name; },
    remove(tree, place) { tree[name].delete(place.id); return name; },
});
// A frame holds the latest status of an instance or a node as the version it
// is, and removes the version before. The removal of a version that is not
// the one held changes nothing.
const statuses = (name, cleared) => ({
    put(tree, leaf) {
        if (cleared(leaf.entity)) tree[name].delete(leaf.id);
        else tree[name].set(leaf.id, leaf.entity);
        return name;
    },
    remove(tree, place) {
        if (!tree.entities.has(entityKey(place.type, place.id))) tree[name].delete(place.id);
        return name;
    },
});

export const reducers = {
    [DEPLOYMENT]: {
        put(tree, leaf) {
            const versions = tree.deployments.get(leaf.id) || new Map();
            versions.set(leaf.version, {deployment: leaf.entity, meta: {...leaf.meta, deleted: !leaf.entity}});
            tree.deployments.set(leaf.id, versions);
            return 'deployments';
        },
        remove(tree, place) {
            const versions = tree.deployments.get(place.id);
            versions?.delete(place.version);
            if (versions && !versions.size) tree.deployments.delete(place.id);
            return 'deployments';
        },
    },
    [INGRESS]: entries('ingresses', leaf => ({...leaf.entity, blockSeq: leaf.meta.blockSeq, version: leaf.written})),
    [INSTANCE]: entries('instances', leaf => ({instanceId: leaf.id, blockSeq: leaf.meta.blockSeq, value: leaf.entity})),
    [NODE]: entries('nodes', leaf => ({nodeId: leaf.id, blockSeq: leaf.meta.blockSeq, version: leaf.written, eventTime: leaf.meta.updatedTime, createdTime: leaf.meta.createdTime, value: leaf.entity})),
    [NETWORK_POLICY]: entries('networkPolicies', leaf => ({networkPolicyId: leaf.id, blockSeq: leaf.meta.blockSeq, eventTime: leaf.meta.updatedTime, author: leaf.meta.author, value: leaf.entity})),
    [SPACE_DOMAIN_POLICY]: entries('spaceDomainPolicies', leaf => ({spaceDomainPolicyId: leaf.id, blockSeq: leaf.meta.blockSeq, value: leaf.entity})),
    [NODE_ACCESS_POLICY]: entries('nodeAccessPolicies', leaf => ({nodeAccessPolicyId: leaf.id, blockSeq: leaf.meta.blockSeq, value: leaf.entity})),
    [ACME_ISSUANCE_ATTEMPT]: entries('acmeAttempts', leaf => ({attemptId: leaf.id, blockSeq: leaf.meta.blockSeq, eventTime: leaf.meta.updatedTime, value: leaf.entity})),
    [AUTHZ_GRANT]: entries('authzGrants', leaf => ({authzGrantId: leaf.id, blockSeq: leaf.meta.blockSeq, author: leaf.meta.author, createdTime: leaf.meta.createdTime, value: leaf.entity})),
    [SYSTEM_CONFIG]: {
        put(tree, leaf) { tree.systemConfig = {blockSeq: leaf.meta.blockSeq, ...leaf.entity}; return 'systemConfig'; },
        remove(tree) { tree.systemConfig = undefined; return 'systemConfig'; },
    },
    [INSTANCE_STATUS]: statuses('instanceStatuses', instanceCleared),
    [NODE_OBSERVED_STATUS]: statuses('nodeObservedStatuses', nodeCleared),
    [NODE_REPORTED_STATUS]: statuses('nodeReportedStatuses', () => false),
};
// A value is the list of its versions, oldest first. The newest one carries
// the last write of the value, which a rename makes without a new version.
for (const [type, [name, idField]] of Object.entries(histories)) {
    reducers[type] = {
        put(tree, leaf) {
            const entry = {[idField]: leaf.id, blockSeq: leaf.meta.blockSeq, eventTime: leaf.meta.updatedTime, author: leaf.meta.author, valueVersion: leaf.version, value: leaf.entity};
            const others = (tree[name].get(leaf.id) || []).filter(held => held.valueVersion !== leaf.version);
            tree[name].set(leaf.id, [...others, entry].sort((a, b) => a.valueVersion - b.valueVersion));
            return name;
        },
        remove(tree, place) {
            const left = (tree[name].get(place.id) || []).filter(held => held.valueVersion !== place.version);
            if (left.length) tree[name].set(place.id, left);
            else tree[name].delete(place.id);
            return name;
        },
    };
}
for (const [type, name] of Object.entries(documents)) {
    reducers[type] = entries(name, leaf => {
        const entry = {...leaf.entity, createdAt: new Date(leaf.meta.createdTime), author: leaf.meta.author};
        if (leaf.type === AGENT_SESSION) entry.updatedAt = new Date(leaf.meta.updatedTime);
        return entry;
    });
}

// The trees of a block frame: each has a frame of its own.
const CORE = 1, REPORTED = 2;

// changesOf is every change of a block frame, core then reported.
export const changesOf = block => [...(block?.core?.changes || []), ...(block?.reported?.changes || [])];

export const entityKey = (type, id) => `${type}/${id}`;

// entityOf is an entity as the tree holds it, {entity, version, blockSeq},
// or undefined. A deleted deployment has a version and no entity.
export const entityOf = (tree, type, id) => tree.entities.get(entityKey(type, Number(id)));

// The version that deletes a deployment holds no document. The pages read a
// deleted deployment as its last document, so it is taken from the version
// before, once every change of a message is in.
export const fillDeleted = (tree, ids) => {
    for (const id of ids) {
        const versions = tree.deployments.get(id);
        if (!versions) continue;
        let previous;
        for (const version of [...versions.keys()].sort((a, b) => a - b)) {
            const record = versions.get(version);
            if (record.meta.deleted) record.deployment = previous;
            else previous = record.deployment;
        }
    }
};

// Rust sends a complete replacement of each affected collection. Format
// these immutable rows only for the components being notified. There is no
// retained browser-side trie, write queue or delta to replay here.
export function presentation(snapshot) {
    const tree = emptyRows();
    const changed = new Set(snapshot?.changed ?? [...maps, 'systemConfig', ...sidecars]);
    if (!snapshot) return {tree, changed};
    tree.blockSeq = snapshot.blockSeq || 0;
    const {block} = snapshot;
    if (block) {
        const meta = block.block;
        tree.head = {
            blockSeq: meta.blockSeq, time: meta.time,
            writeSeq: meta.seal.writeSeq, logBytes: block.logSizeBytes,
        };
        for (const [root, frame] of [[CORE, block.core], [REPORTED, block.reported]]) {
            for (const change of frame.changes) {
                const value = presentationLeaf(change.leaf);
                const counts = countFields.map(field => value[field]).find(c => c != null);
                if (counts) {
                    tree.counts.set((root === CORE ? coreCounts : reportedCounts)[change.path.at(-1)], {tree: root, ...counts});
                    continue;
                }
                const leaf = readLeaf(change, value);
                reducers[leaf.type].put(tree, leaf);
                wrote(tree, leaf.type, leaf.meta.blockSeq);
                if (leaf.type === SERVICE_ACCOUNT || leaf.type === NODE_PROFILE) {
                    tree.entities.set(entityKey(leaf.type, leaf.id), {version: leaf.written});
                }
            }
        }
        fillDeleted(tree, tree.deployments.keys());
    }
    for (const name of sidecars) tree[name] = snapshot[name];
    return {tree, changed};
}

// written is the entity of a type that a write endpoint answered with: its
// newest version in the frame. The stream brings the same leaves to the
// tree; a receipt is read for the id and the version of what was written.
export function written(frame, type) {
    let newest;
    for (const change of changesOf(frame)) {
        if (change.removed) continue;
        const leaf = readLeaf(change);
        if (!leaf || leaf.type !== type || !leaf.entity) continue;
        if (!newest || leaf.version >= newest.version) newest = leaf;
    }
    if (!newest) return undefined;
    return {id: newest.id, blockSeq: Number(frame.block?.blockSeq || 0), time: newest.meta.updatedTime, author: newest.meta.author, entity: newest.entity, meta: newest.meta};
}
