import {decodeStateLeaf} from '../capi/model.js';

export const DEPLOYMENT = 1, INSTANCE = 2, NODE = 3, SECRET = 4, PLAIN_VALUE = 5, ASSET = 6, NETWORK_POLICY = 7, SPACE = 8, USER = 9,
    VAULT_DIRECTORY = 10, ASSET_DIRECTORY = 11, AUTHZ_GRANT_TEMPLATE = 12, AUTHZ_GRANT = 13, SYSTEM_CONFIG = 15,
    INSTANCE_STATUS = 16, NODE_OBSERVED_STATUS = 17, NODE_REPORTED_STATUS = 32, AGENT_SESSION = 18, USER_SESSION = 19, SPACE_DOMAIN_POLICY = 22,
    NODE_ACCESS_POLICY = 23, ACME_ISSUANCE_ATTEMPT = 27, USER_INVITE = 28, USER_RECOVERY = 29, NODE_INVITE = 30, NODE_PROFILE = 31, SERVICE_ACCOUNT = 33, INSTANCE_SESSION = 34, AGENT_SESSION_INVITE = 36,
    NIX_STORE_RESET = 20, SECRET_KEYSLOT = 21, ROOT_KEY = 35, LOG_CHUNK = 24, DEPLOYMENT_METRICS_CHUNK = 25, NODE_METRICS_CHUNK = 26;

// The kind a leaf states, as the entity type it holds and the field of the
// entity beside its metadata. A status is the leaf itself. A leaf
// of a kind that is not listed is not folded: the id of an element, a
// hostname, a nix store reset. The descriptor of a list is kept as its
// count, and the count leaf of an entity type as its counts.
const kinds = {
    systemConfig: [SYSTEM_CONFIG, 'systemConfig'], node: [NODE, 'node'], networkPolicy: [NETWORK_POLICY, 'networkPolicy'],
    spaceDomainPolicy: [SPACE_DOMAIN_POLICY, 'spaceDomainPolicy'], nodeAccessPolicy: [NODE_ACCESS_POLICY, 'nodeAccessPolicy'],
    grantTemplate: [AUTHZ_GRANT_TEMPLATE, 'grantTemplate'], grant: [AUTHZ_GRANT, 'grant'],
    acmeAttempt: [ACME_ISSUANCE_ATTEMPT, 'attempt'], space: [SPACE, 'space'], deployment: [DEPLOYMENT, 'deployment'],
    instance: [INSTANCE, 'instance'], secret: [SECRET, 'secret'], plainValue: [PLAIN_VALUE, 'plainValue'],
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
const sidecars = ['secretsStatus', 'backupStatus', 'ingressDiagnostics', 'nodeAccess'];
const maps = ['deployments', 'instances', 'instanceStatuses', 'nodes', 'nodeObservedStatuses', 'nodeReportedStatuses', 'secrets', 'plainValues', 'assets',
    'networkPolicies', 'spaceDomainPolicies', 'nodeAccessPolicies', 'authzGrants', 'acmeAttempts', 'descriptors', 'counts', ...Object.values(documents)];

const newNode = () => ({children: new Map(), place: undefined, descriptor: undefined, counts: undefined});

// The fields of a leaf that are the count leaf of an entity type: one of
// them, by the type.
const countFields = ['counts', 'deploymentCounts', 'instanceCounts', 'nodeCounts', 'valueCounts', 'instanceStatusCounts', 'nodeStatusCounts', 'reconcilingCounts'];
const wrote = (tree, type, blockSeq) => {
    if (blockSeq > (tree.wrote.get(type) || 0)) tree.wrote.set(type, blockSeq);
};

// held is the paths of the leaves the tree was built from, so a removed path
// takes every entity under it. The collections beside it are what the pages
// read. entities holds every entity whole with the version and the block
// of its last write. A write of the entity states the version after.
// descriptors holds the count each descriptor of a list states, by
// descriptorKey. counts holds the count leaf of each entity type, which a
// cluster admin alone is sent: {tree, entities, versions}, each a map of
// prune class to count. wrote holds the last block that changed something of
// an entity type, as far as the frames say. head is the last block frame:
// its block, its time, the write_seq of each stream and the size of the write
// log, which a cluster admin alone is sent.
export const createTree = () => ({
    blockSeq: 0,
    held: newNode(),
    entities: new Map(),
    wrote: new Map(),
    head: {blockSeq: 0, time: 0, core: 0, reported: 0, logBytes: 0},
    ...Object.fromEntries(maps.map(name => [name, new Map()])),
    systemConfig: undefined,
    ...Object.fromEntries(sidecars.map(name => [name, undefined])),
});

const AUTHOR_USER = 1, AUTHOR_SERVICE_ACCOUNT = 7;

// authorOf is who made a write, as the pages read it: the user, and whether
// the write came through an agent session of that user. A write of a service
// account names the account in place of a user, and a write of a node or of
// the root key names neither.
export const authorOf = (authorship) => {
    const kind = Number(authorship?.authorKind || 0), id = Number(authorship?.author || 0);
    const author = {user: kind === AUTHOR_USER ? id : 0, agent: authorship?.session?.value?.agentSession != null};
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
export function readLeaf(change, value = decodeStateLeaf(change.leaf).value || {}) {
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
        leaf.id = Number(path[3]);
        leaf.version = Number(path[5]);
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

const reducers = {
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
    reducers[type] = entries(name, leaf => ({...leaf.entity, createdAt: new Date(leaf.meta.createdTime), author: leaf.meta.author}));
}

// The trees of a block frame: each has a frame of its own.
const CORE = 1, REPORTED = 2;

// changesOf is every change of a block frame, core then reported.
export const changesOf = block => [...(block?.core?.changes || []), ...(block?.reported?.changes || [])];

const nodeAt = (tree, root, change, create) => {
    let node = tree.held;
    for (const key of [root, ...(change.path || []).map(Number)]) {
        let next = node.children.get(key);
        if (!next) {
            if (!create) return undefined;
            next = newNode();
            node.children.set(key, next);
        }
        node = next;
    }
    return node;
};

const entityKey = (type, id) => `${type}/${id}`;

// entityOf is an entity as the tree holds it, {entity, version, blockSeq},
// or undefined. A deleted deployment has a version and no entity.
export const entityOf = (tree, type, id) => tree.entities.get(entityKey(type, Number(id)));

const drop = (tree, node, changed, deployments, blockSeq) => {
    if (node.descriptor) {
        tree.descriptors.delete(node.descriptor);
        changed.add('descriptors');
    }
    if (node.counts) {
        tree.counts.delete(node.counts);
        changed.add('counts');
    }
    if (node.place) {
        wrote(tree, node.place.type, blockSeq);
        const key = entityKey(node.place.type, node.place.id);
        if (tree.entities.get(key)?.at === node.place.version) tree.entities.delete(key);
        changed.add(reducers[node.place.type].remove(tree, node.place));
        if (node.place.type === DEPLOYMENT) deployments.add(node.place.id);
    }
    for (const child of node.children.values()) drop(tree, child, changed, deployments, blockSeq);
};

// blockSeq is the block of a frame that is not the first of a connection:
// what it changes was written by that block. The first frame states what is
// held, so the block of a leaf there is the block of its metadata.
const applyChange = (tree, root, change, changed, deployments, blockSeq) => {
    if (change.removed) {
        const node = nodeAt(tree, root, change, false);
        if (!node) return;
        drop(tree, node, changed, deployments, blockSeq);
        const path = [root, ...(change.path || []).map(Number)];
        let parent = tree.held;
        for (const key of path.slice(0, -1)) parent = parent.children.get(key);
        parent.children.delete(path.at(-1));
        return;
    }
    const value = decodeStateLeaf(change.leaf).value || {};
    if (value.list != null) {
        const key = descriptorKey(root, (change.path || []).map(Number));
        nodeAt(tree, root, change, true).descriptor = key;
        tree.descriptors.set(key, Number(value.list.count || 0));
        changed.add('descriptors');
        return;
    }
    const counted = countFields.map(field => value[field]).find(counts => counts != null);
    if (counted) {
        const type = Number(change.path.at(-1));
        nodeAt(tree, root, change, true).counts = type;
        tree.counts.set(type, {tree: root, ...Object.fromEntries(Object.entries(counted).map(([field, n]) => [field, Number(n || 0)]))});
        wrote(tree, type, blockSeq);
        changed.add('counts');
        return;
    }
    const leaf = readLeaf(change, value);
    if (!leaf || !reducers[leaf.type]) return;
    wrote(tree, leaf.type, blockSeq || leaf.meta.blockSeq);
    nodeAt(tree, root, change, true).place = {type: leaf.type, id: leaf.id, version: leaf.version};
    const key = entityKey(leaf.type, leaf.id);
    if (leaf.written >= (tree.entities.get(key)?.version || 0)) {
        tree.entities.set(key, {entity: leaf.entity, version: leaf.written, blockSeq: leaf.meta.blockSeq, at: leaf.version});
    }
    changed.add(reducers[leaf.type].put(tree, leaf));
    if (leaf.type === DEPLOYMENT) deployments.add(leaf.id);
};

// The version that deletes a deployment holds no document. The pages read a
// deleted deployment as its last document, so it is taken from the version
// before, once every change of a message is in.
const fillDeleted = (tree, ids) => {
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

export function resetTree(tree, {preserveSidecars = true} = {}) {
    const kept = preserveSidecars ? Object.fromEntries(sidecars.map(name => [name, tree[name]])) : {};
    Object.assign(tree, createTree(), kept);
    return new Set([...maps, 'systemConfig', ...sidecars]);
}

// applyMessage folds one message of the event stream and returns the names
// of the collections it changed. The first block frame of a connection
// holds the whole part of the viewer and replaces the tree: the caller
// states it as opening. Any other block frame is the changes of one block to
// each tree, in order.
export function applyMessage(tree, message, opening = false) {
    const changed = new Set();
    const block = message.block;
    if (block) {
        if (opening) for (const name of resetTree(tree)) changed.add(name);
        const deployments = new Set();
        const meta = block.block || {};
        const at = opening ? 0 : Number(meta.blockSeq || 0);
        for (const change of block.core?.changes || []) applyChange(tree, CORE, change, changed, deployments, at);
        for (const change of block.reported?.changes || []) applyChange(tree, REPORTED, change, changed, deployments, at);
        fillDeleted(tree, deployments);
        tree.head = {
            blockSeq: Number(meta.blockSeq || 0), time: Number(meta.time || 0),
            core: Number(meta.seal?.core?.writeSeq || 0), reported: Number(meta.seal?.reported?.writeSeq || 0),
            logBytes: Number(block.logSizeBytes || 0),
        };
    }
    for (const name of sidecars) {
        if (message[name] == null) continue;
        tree[name] = message[name];
        changed.add(name);
    }
    const blockSeq = Number(message.blockSeq || 0);
    if (blockSeq > tree.blockSeq) tree.blockSeq = blockSeq;
    return changed;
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
