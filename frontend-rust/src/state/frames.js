// Builds frames of the state trees as the primary states them: a path for
// each entity and a typed leaf. The tests and the fixtures use it to
// stand in for the server. The app never builds a frame.
import {
    coreCounts, reportedCounts, emptyRows, maps, sidecars, wrote, countFields as countKeys, descriptorKey, entityKey, readLeaf, presentationLeaf, reducers, fillDeleted,
    ACME_ISSUANCE_ATTEMPT, AGENT_SESSION, AGENT_SESSION_INVITE, ASSET, ASSET_DIRECTORY, CLUSTER_GRANT, CLUSTER_GRANT_TEMPLATE, SPACE_GRANT, SPACE_GRANT_TEMPLATE, SOURCE, DEPLOYMENT, INGRESS, INSTANCE,
    INSTANCE_STATUS, NETWORK_POLICY, NIX_STORE_GENERATION, NODE, NODE_ACCESS_POLICY, NODE_INVITE, NODE_OBSERVED_STATUS, NODE_PROFILE, NODE_REPORTED_STATUS, PLAIN_VALUE, SECRET, SPACE_SERVICE_ACCOUNT, CLUSTER_SERVICE_ACCOUNT, SPACE,
    SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT, DOMAIN_ALLOCATION, SYSTEM_CONFIG, USER, USER_PROFILE, USER_INVITE, USER_RECOVERY, USER_SESSION, VAULT_DIRECTORY,
} from './tree.js';

export const CORE = 1, REPORTED = 2;

// kind is the field of a leaf that states an entity type, and field the
// entity beside its metadata. A status is the leaf itself.
const kinds = {
    [SYSTEM_CONFIG]: ['systemConfig', 'systemConfig'], [NODE]: ['node', 'node'], [NETWORK_POLICY]: ['networkPolicy', 'networkPolicy'],
    [DOMAIN_ALLOCATION]: ['domainAllocation', 'domainAllocation'], [NODE_ACCESS_POLICY]: ['nodeAccessPolicy', 'nodeAccessPolicy'],
    [CLUSTER_GRANT_TEMPLATE]: ['clusterGrantTemplate', 'clusterGrantTemplate'], [CLUSTER_GRANT]: ['clusterGrant', 'clusterGrant'],
    [SPACE_GRANT_TEMPLATE]: ['spaceGrantTemplate','spaceGrantTemplate'], [SPACE_GRANT]: ['spaceGrant','spaceGrant'], [SOURCE]: ['source','source'],
    [ACME_ISSUANCE_ATTEMPT]: ['acmeAttempt', 'attempt'], [SPACE]: ['space', 'space'], [DEPLOYMENT]: ['deployment', 'deployment'],
    [INGRESS]: ['ingress', 'ingress'], [INSTANCE]: ['instance', 'instance'], [SECRET]: ['secret', 'secret'], [PLAIN_VALUE]: ['plainValue', 'plainValue'],
    [SECRET_PLACEMENT]: ['secretPlacement', 'secretPlacement'], [PLAIN_VALUE_PLACEMENT]: ['plainValuePlacement', 'plainValuePlacement'],
    [ASSET_PLACEMENT]: ['assetPlacement', 'assetPlacement'],
    [VAULT_DIRECTORY]: ['vaultDirectory', 'vaultDirectory'], [ASSET]: ['asset', 'asset'], [ASSET_DIRECTORY]: ['assetDirectory', 'assetDirectory'],
    [USER]: ['user', 'user'], [USER_PROFILE]: ['userProfile', 'userProfile'], [AGENT_SESSION]: ['agentSession', 'session'], [USER_SESSION]: ['userSession', 'session'],
    [USER_INVITE]: ['userInvite', 'invite'], [USER_RECOVERY]: ['userRecovery', 'recovery'], [NODE_INVITE]: ['nodeInvite', 'invite'],
    [NODE_PROFILE]: ['nodeProfile', 'nodeProfile'], [SPACE_SERVICE_ACCOUNT]: ['spaceServiceAccount', 'spaceServiceAccount'],
    [CLUSTER_SERVICE_ACCOUNT]: ['clusterServiceAccount', 'clusterServiceAccount'],
    [AGENT_SESSION_INVITE]: ['agentSessionInvite', 'invite'],
    [INSTANCE_STATUS]: ['instanceStatus'], [NODE_OBSERVED_STATUS]: ['nodeObservedStatus'], [NODE_REPORTED_STATUS]: ['nodeReportedStatus'],
};

const clusterLists = {[NODE]: 2, [DOMAIN_ALLOCATION]: 4, [NODE_ACCESS_POLICY]: 5, [CLUSTER_GRANT_TEMPLATE]: 6, [CLUSTER_GRANT]: 7,
    [USER_INVITE]: 10, [USER_RECOVERY]: 11, [NODE_INVITE]: 12, [NODE_PROFILE]: 13, [CLUSTER_SERVICE_ACCOUNT]: 18};
const valueLists = {[SECRET]: 3, [PLAIN_VALUE]: 4, [ASSET]: 6};
const placementLists = {[SECRET_PLACEMENT]: 3, [PLAIN_VALUE_PLACEMENT]: 4, [ASSET_PLACEMENT]: 6};
const directoryLists = {[VAULT_DIRECTORY]: 5, [ASSET_DIRECTORY]: 7};

// elementOf is the path of everything a deployment or a value holds.
export const elementOf = (type, id, {space = 1} = {}) => ({tree: CORE, path: [2, space, type === DEPLOYMENT ? 2 : valueLists[type], id]});

// pathOf is where the leaf of an entity sits. where names what the id does
// not: the space of a space-owned entity, the version of a deployment or a
// value, the deployment of an instance or a status, the version a status is,
// the user of a session or of an agent session invite, the group of an ACME
// attempt.
export function pathOf(type, id, where = {}) {
    const {space = 1, version = 1, deployment = 0, user = 0, group = 1} = where;
    if (type === SYSTEM_CONFIG) return {tree: CORE, path: [1, 1]};
    if (clusterLists[type]) return {tree: CORE, path: [1, clusterLists[type], id]};
    if (type === ACME_ISSUANCE_ATTEMPT) return {tree: CORE, path: [1, 9, group, 2, id]};
    if (type === NETWORK_POLICY) return {tree: CORE, path: [2, space, 10, id]};
    if (type === SPACE_SERVICE_ACCOUNT) return {tree: CORE, path: [2, space, 11, id]};
    if (type === SPACE_GRANT_TEMPLATE) return {tree: CORE, path: where.space ? [2, space, 12, id] : [1, 16, id]};
    if (type === SPACE_GRANT) return {tree: CORE, path: [2, space, 13, id]};
    if (type === SOURCE) return {tree: CORE, path: where.space ? [2, space, 14, id, 1, version] : [1, 17, id, 1, version]};
    if (type === INGRESS) return {tree: CORE, path: [2, space, 9, id]};
    if (type === SPACE) return {tree: CORE, path: [2, id, 1]};
    if (type === DEPLOYMENT) return {tree: CORE, path: [2, space, 2, id, 2, version]};
    if (type === INSTANCE) return {tree: CORE, path: [2, space, 2, deployment, 3, id]};
    if (type === SECRET && !space) return {tree: CORE, path: [1, 15, id, 2, version]};
    if (type === SECRET_PLACEMENT && !space) return {tree: CORE, path: [1, 15, id, 3]};
    if (placementLists[type]) return {tree: CORE, path: [2, space, placementLists[type], id, 3]};
    if (valueLists[type]) return {tree: CORE, path: [2, space, valueLists[type], id, 2, version]};
    if (directoryLists[type]) return {tree: CORE, path: [2, space, directoryLists[type], id]};
    if (type === USER_PROFILE) return {tree: CORE, path: [6, id]};
    if (type === USER) return {tree: CORE, path: [3, id]};
    if (type === INSTANCE_STATUS) return {tree: REPORTED, path: [1, space, 2, deployment, 2, id, 2, version]};
    if (type === NODE_OBSERVED_STATUS) return {tree: REPORTED, path: [2, id, 2, version]};
    if (type === NODE_REPORTED_STATUS) return {tree: REPORTED, path: [3, id, 2, version]};
    if (type === AGENT_SESSION) return {tree: CORE, path: [4, user, 2, id]};
    if (type === USER_SESSION) return {tree: CORE, path: [4, user, 3, id]};
    if (type === AGENT_SESSION_INVITE) return {tree: CORE, path: [4, user, 4, id]};
    throw new Error(`no path for entity type ${type}`);
}

// metadataOf states the write of an entity. author is the id of a user, and
// 0 for a write of the primary. An agent names the user it acts for.
// version is the place of a deployment or a
// value in its path and is left out for everything else.
export const metadataOf = ({blockSeq = 0, time = blockSeq * 1000, author = 0, agent = false, createdTime = 0, version = 0} = {}) => ({
    acceptance: {blockSeq, writeSeq: blockSeq, time},
    authorship: author
        ? {authorKind: agent ? 9 : 1, author, version, time}
        : {authorKind: 2, author: 1, version, time},
    createdTime,
});

// put states an entity. write is the block, time, author and creation time of
// its write, and in written the count of the writes of the entity when that
// is not its place in the path. An undefined entity under DEPLOYMENT is the
// version that deletes the deployment.
export function put(type, id, entity, write = {}, where = {}) {
    const [kind, field] = kinds[type];
    const version = type === DEPLOYMENT || valueLists[type] ? where.version ?? 1 : 0;
    const body = field ? {metadata: metadataOf({...write, version: write.written ?? version}), ...(entity === undefined ? {} : {[field]: entity})} : entity;
    return {...pathOf(type, id, where), removed: false, leaf: ({value: {[kind]: body}})};
}

// descriptor states how many elements the list beside a path holds.
export const descriptor = (tree, path, count) => ({tree, path, removed: false, leaf: ({value: {list: {count}}})});

// The field of a leaf that is the count leaf of an entity type. A type that
// is not listed states `counts`: a total and what was pruned.
const reconcilingCounts = [SPACE_GRANT, SPACE_GRANT_TEMPLATE, SOURCE, SYSTEM_CONFIG, NETWORK_POLICY, DOMAIN_ALLOCATION, NODE_ACCESS_POLICY, SPACE, NIX_STORE_GENERATION, CLUSTER_GRANT, CLUSTER_GRANT_TEMPLATE];
const countFields = {
    [DEPLOYMENT]: 'deploymentCounts', [INSTANCE]: 'instanceCounts', [NODE]: 'nodeCounts',
    [SECRET]: 'valueCounts', [PLAIN_VALUE]: 'valueCounts', [ASSET]: 'valueCounts',
    [INSTANCE_STATUS]: 'instanceStatusCounts', [NODE_OBSERVED_STATUS]: 'nodeStatusCounts', [NODE_REPORTED_STATUS]: 'nodeStatusCounts',
    ...Object.fromEntries(reconcilingCounts.map(type => [type, 'reconcilingCounts'])),
};

// counts states the count leaf of an entity type, which is at the root of
// the tree of its stream, with the fields its type counts.
export const counts = (tree, type, fields = {}) =>
    ({tree, path: [tree === CORE ? 5 : 4, (tree === CORE ? coreCounts : reportedCounts).indexOf(type)], removed: false, leaf: ({value: {[countFields[type] || 'counts']: {pruned: 0, ...(type === DEPLOYMENT ? {versionsPruned: 0} : {}), ...fields}}})});

// status states the statuses of an instance or a node as a frame of the
// whole part does: the id of the element, the descriptor of its versions,
// and the latest status as the version it is. The change that makes a later
// version also removes the one before: gone() with that version.
export function status(type, id, entity, where = {}) {
    const version = where.version ?? 1;
    const at = pathOf(type, id, {...where, version});
    const element = at.path.slice(0, -2);
    return [
        {tree: REPORTED, path: [...element, 1], removed: false, leaf: ({value: {id}})},
        descriptor(REPORTED, [...element, 2], version),
        put(type, id, entity, {}, {...where, version}),
    ];
}

// idLeaf states the id of an element, which the tree folds nothing from.
export const idLeaf = (type, id, where = {}) => ({...elementOf(type, id, where), path: [...elementOf(type, id, where).path, 1], removed: false, leaf: ({value: {id}})});

export const gone = (type, id, where = {}) => ({...pathOf(type, id, where), removed: true, leaf: new Uint8Array()});
export const goneElement = (type, id, where = {}) => ({...elementOf(type, id, where), removed: true, leaf: new Uint8Array()});
export const gonePath = (tree, path) => ({tree, path, removed: true, leaf: new Uint8Array()});

// Fixtures assume one write per block unless given the final write sequence.
export const blockMeta = (blockSeq, {time = blockSeq * 1000, writeSeq = blockSeq} = {}) => ({
    blockSeq, epoch: 1, time,
    seal: {writeSeq, core: {hash: new Uint8Array(32)}, reported: {hash: new Uint8Array(32)}},
});

// blockFrame is the changes as a block frame states them: a frame for each
// tree, in the order given. The builders above name the tree of a change,
// and a block frame states it by the frame the change is in.
export const blockFrame = (blockSeq, changes, at) => {
    const of = tree => ({changes: changes.filter(change => change.tree === tree).map(({tree: _, ...change}) => change)});
    return {block: blockMeta(blockSeq, at), core: of(CORE), reported: of(REPORTED)};
};

export const frame = (blockSeq, changes, extra = {}) => ({blockSeq, block: blockFrame(blockSeq, changes), ...extra});
// receipt is the answer of a write endpoint: the block frame alone.
export const receipt = blockFrame;


// Replay synthetic view fixtures in Node tests, where the browser transport
// and WASM module are absent. Production delegates prefix removals, indexes
// and incremental state entirely to client::viewer::Viewer.
const newNode = () => ({children: new Map(), place: undefined, descriptor: undefined, counts: undefined});

export const createTree = () => ({...emptyRows(), held: newNode()});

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
    const value = presentationLeaf(change.leaf);
    if (value.list != null) {
        const key = descriptorKey(root, (change.path || []).map(Number));
        nodeAt(tree, root, change, true).descriptor = key;
        tree.descriptors.set(key, Number(value.list.count || 0));
        changed.add('descriptors');
        return;
    }
    const counted = countKeys.map(field => value[field]).find(counts => counts != null);
    if (counted) {
        const type = (root === CORE ? coreCounts : reportedCounts)[change.path.at(-1)];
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
            writeSeq: Number(meta.seal?.writeSeq || 0),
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
