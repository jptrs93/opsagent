// Builds frames of the state trees as the primary states them: a path for
// each entity and an encoded leaf. The tests and the fixtures use it to
// stand in for the server. The app never builds a frame.
import {encodeStateLeaf} from '../capi/model.js';
import {
    ACME_ISSUANCE_ATTEMPT, AGENT_SESSION, ASSET, ASSET_DIRECTORY, AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, DEPLOYMENT, INSTANCE,
    INSTANCE_STATUS, NETWORK_POLICY, NODE, NODE_ACCESS_POLICY, NODE_STATUS, PLAIN_VALUE, SECRET, SPACE, SPACE_DOMAIN_POLICY,
    SYSTEM_CONFIG, USER, USER_INVITE, USER_RECOVERY, USER_SESSION, VAULT_DIRECTORY,
} from './tree.js';

export const CORE = 1, REPORTED = 2, SESSION = 3;

// kind is the field of a leaf that states an entity type, and field the
// entity beside its metadata. A status is the leaf itself.
const kinds = {
    [SYSTEM_CONFIG]: ['systemConfig', 'systemConfig'], [NODE]: ['node', 'node'], [NETWORK_POLICY]: ['networkPolicy', 'networkPolicy'],
    [SPACE_DOMAIN_POLICY]: ['spaceDomainPolicy', 'spaceDomainPolicy'], [NODE_ACCESS_POLICY]: ['nodeAccessPolicy', 'nodeAccessPolicy'],
    [AUTHZ_GRANT_TEMPLATE]: ['grantTemplate', 'grantTemplate'], [AUTHZ_GRANT]: ['grant', 'grant'],
    [ACME_ISSUANCE_ATTEMPT]: ['acmeAttempt', 'attempt'], [SPACE]: ['space', 'space'], [DEPLOYMENT]: ['deployment', 'deployment'],
    [INSTANCE]: ['instance', 'instance'], [SECRET]: ['secret', 'secret'], [PLAIN_VALUE]: ['plainValue', 'plainValue'],
    [VAULT_DIRECTORY]: ['vaultDirectory', 'vaultDirectory'], [ASSET]: ['asset', 'asset'], [ASSET_DIRECTORY]: ['assetDirectory', 'assetDirectory'],
    [USER]: ['user', 'user'], [AGENT_SESSION]: ['agentSession', 'session'], [USER_SESSION]: ['userSession', 'session'],
    [USER_INVITE]: ['userInvite', 'invite'], [USER_RECOVERY]: ['userRecovery', 'recovery'],
    [INSTANCE_STATUS]: ['instanceStatus'], [NODE_STATUS]: ['nodeStatus'],
};

const clusterLists = {[NODE]: 2, [NETWORK_POLICY]: 3, [SPACE_DOMAIN_POLICY]: 4, [NODE_ACCESS_POLICY]: 5, [AUTHZ_GRANT_TEMPLATE]: 6, [AUTHZ_GRANT]: 7,
    [USER_INVITE]: 12, [USER_RECOVERY]: 13};
const valueLists = {[SECRET]: 3, [PLAIN_VALUE]: 4, [ASSET]: 6};
const directoryLists = {[VAULT_DIRECTORY]: 5, [ASSET_DIRECTORY]: 7};

// elementOf is the path of everything a deployment or a value holds.
export const elementOf = (type, id, {space = 1} = {}) => ({tree: CORE, path: [2, space, type === DEPLOYMENT ? 2 : valueLists[type], id]});

// pathOf is where the leaf of an entity sits. where names what the id does
// not: the space of a space-owned entity, the version of a deployment or a
// value, the deployment of an instance or a status, the user of a session,
// the group of an ACME attempt.
export function pathOf(type, id, where = {}) {
    const {space = 1, version = 1, deployment = 0, user = 0, group = 1} = where;
    if (type === SYSTEM_CONFIG) return {tree: CORE, path: [1, 1]};
    if (clusterLists[type]) return {tree: CORE, path: [1, clusterLists[type], id]};
    if (type === ACME_ISSUANCE_ATTEMPT) return {tree: CORE, path: [1, 11, group, 2, id]};
    if (type === SPACE) return {tree: CORE, path: [2, id, 1]};
    if (type === DEPLOYMENT) return {tree: CORE, path: [2, space, 2, id, 3, version]};
    if (type === INSTANCE) return {tree: CORE, path: [2, space, 2, deployment, 4, id]};
    if (valueLists[type]) return {tree: CORE, path: [2, space, valueLists[type], id, 2, version]};
    if (directoryLists[type]) return {tree: CORE, path: [2, space, directoryLists[type], id]};
    if (type === USER) return {tree: CORE, path: [3, id]};
    if (type === INSTANCE_STATUS) return {tree: REPORTED, path: [1, space, 2, deployment, 2, id]};
    if (type === NODE_STATUS) return {tree: REPORTED, path: [2, id]};
    if (type === AGENT_SESSION) return {tree: SESSION, path: [1, user, 2, id]};
    if (type === USER_SESSION) return {tree: SESSION, path: [1, user, 3, id]};
    throw new Error(`no path for entity type ${type}`);
}

// metadataOf states the write of an entity. author is the id of a user, and
// 0 for a write of the primary; agentSession is the agent session of that
// user the write came through. version is the place of a deployment or a
// value in its path and is left out for everything else.
export const metadataOf = ({blockSeq = 0, time = blockSeq * 1000, author = 0, agentSession = 0, createdTime = 0, version = 0} = {}) => ({
    acceptance: {blockSeq, writeSeq: blockSeq, time},
    authorship: author
        ? {authorKind: 1, author, version, time, session: {value: agentSession ? {agentSession} : {userSession: 1}}}
        : {authorKind: 2, author: 1, version, time},
    createdTime,
});

// put states an entity. write is the block, time, author and creation time of
// its write. An undefined entity under DEPLOYMENT is the version that
// deletes the deployment.
export function put(type, id, entity, write = {}, where = {}) {
    const [kind, field] = kinds[type];
    const version = type === DEPLOYMENT || valueLists[type] ? where.version ?? 1 : 0;
    const body = field ? {metadata: metadataOf({...write, version}), ...(entity === undefined ? {} : {[field]: entity})} : entity;
    return {...pathOf(type, id, where), removed: false, leaf: encodeStateLeaf({value: {[kind]: body}})};
}

// idLeaf states the id of an element, which the tree folds nothing from.
export const idLeaf = (type, id, where = {}) => ({...elementOf(type, id, where), path: [...elementOf(type, id, where).path, 1], removed: false, leaf: encodeStateLeaf({value: {id}})});

export const gone = (type, id, where = {}) => ({...pathOf(type, id, where), removed: true, leaf: new Uint8Array()});
export const goneElement = (type, id, where = {}) => ({...elementOf(type, id, where), removed: true, leaf: new Uint8Array()});
export const gonePath = (tree, path) => ({tree, path, removed: true, leaf: new Uint8Array()});

export const frame = (blockSeq, changes, extra = {}) => ({blockSeq, frame: {blockSeq, snapshot: false, changes}, ...extra});
export const snapshot = (blockSeq, changes, extra = {}) => ({blockSeq, frame: {blockSeq, snapshot: true, changes}, ...extra});
// receipt is the answer of a write endpoint: the frame alone.
export const receipt = (blockSeq, changes) => ({blockSeq, snapshot: false, changes});
