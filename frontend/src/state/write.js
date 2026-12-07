// The one write: a list of mutations, each the whole entity it leaves and
// the version it makes. A page builds its mutations from the entities the
// tree holds and sends them in one request.
import {capi} from '../capi/index.js';
import {encodeCoreEntity} from '../capi/model.js';
import {RULE_UNCHANGED, WriteRefused, refusedBy} from '../lib/writeRefusal.js';
import {heldEntity} from './deployments.js';
import {
    AGENT_SESSION, AGENT_SESSION_INVITE, ASSET, ASSET_DIRECTORY, AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, DEPLOYMENT, NETWORK_POLICY, NODE, NODE_ACCESS_POLICY,
    NODE_INVITE, NODE_PROFILE, PLAIN_VALUE, SECRET, SERVICE_ACCOUNT, SPACE, SPACE_DOMAIN_POLICY, SYSTEM_CONFIG, USER, USER_INVITE, USER_RECOVERY, USER_SESSION,
    VAULT_DIRECTORY, changesOf, readLeaf,
} from './tree.js';

const CREATE = 1, UPDATE = 2, DELETE = 3, CLONE = 5;

// The field of the entity union that holds an entity of each type.
const fields = {
    [DEPLOYMENT]: 'deployment', [NODE]: 'node', [SECRET]: 'secret', [PLAIN_VALUE]: 'plainValue', [ASSET]: 'asset',
    [NETWORK_POLICY]: 'networkPolicy', [SPACE]: 'space', [VAULT_DIRECTORY]: 'vaultDirectory', [ASSET_DIRECTORY]: 'assetDirectory',
    [AUTHZ_GRANT_TEMPLATE]: 'authzGrantTemplate', [AUTHZ_GRANT]: 'authzGrant', [SYSTEM_CONFIG]: 'systemConfig',
    [SPACE_DOMAIN_POLICY]: 'spaceDomainPolicy', [NODE_ACCESS_POLICY]: 'nodeAccessPolicy',
    [USER]: 'user', [USER_INVITE]: 'userInvite', [USER_RECOVERY]: 'userRecovery', [NODE_INVITE]: 'nodeInvite',
    [NODE_PROFILE]: 'nodeProfile', [AGENT_SESSION]: 'agentSession', [USER_SESSION]: 'userSession',
    [SERVICE_ACCOUNT]: 'serviceAccount', [AGENT_SESSION_INVITE]: 'agentSessionInvite',
};

// A receipt states an entity sooner than the stream brings it to the tree.
// The entities of the receipts are kept, so a second write of an entity
// states the version after the one the first write made.
const receipts = new Map();
const key = (type, id) => `${type}/${Number(id)}`;

// held is an entity as the newest of the tree and the receipts holds it:
// {entity, version, blockSeq, at}, or undefined for an entity the viewer is
// not sent. at is the newest value version of a value and the version of a
// deployment.
export function held(type, id) {
    const fromTree = heldEntity(type, id), fromReceipt = receipts.get(key(type, id));
    if (fromReceipt && fromReceipt.version > (fromTree?.version || 0)) return fromReceipt;
    if (fromReceipt) receipts.delete(key(type, id));
    return fromTree;
}

const mutation = (type, kind, id, version, entity, sourceId = 0) => ({
    header: {entityType: type, kind, entityId: Number(id), version, sourceId: Number(sourceId)},
    body: {payload: entity ? {value: {[fields[type]]: entity}} : undefined},
});

// create states a new entity. Its id is 0: the write gives it one.
export const create = (type, entity) => mutation(type, CREATE, 0, 1, entity);

// clone states a new entity made from the entity sourceId, in a write of a
// move. The mutations of the same write name it by PLACEHOLDER.
export const clone = (type, sourceId, entity) => mutation(type, CLONE, 0, 1, entity, sourceId);

// PLACEHOLDER is the id that stands for the entity the first mutation of a
// write creates, until the write gives it one.
export const PLACEHOLDER = 2 ** 52;

const notLoaded = () => new Error('The entity is not loaded. Reload the page and try again.');
const stale = () => new Error('It changed since this page read it. Review the current state and try again.');
const sameBytes = (a, b) => a.length === b.length && a.every((byte, i) => byte === b[i]);
const encoded = (type, entity) => encodeCoreEntity({value: {[fields[type]]: entity}});

// update states the entity as change leaves it. change receives a copy of
// the entity the tree holds, and changes it or returns another. An update
// that changes nothing is no mutation: update returns undefined. blockSeq is
// a block the page had read the entity at when the user began the change.
// An entity written after that block is refused here.
export function update(type, id, change, {blockSeq = 0} = {}) {
    const current = held(type, id);
    if (!current?.entity) throw notLoaded();
    if (blockSeq && Number(blockSeq) < current.blockSeq) throw stale();
    const copy = structuredClone(current.entity);
    const next = change(copy) || copy;
    if (sameBytes(encoded(type, current.entity), encoded(type, next))) return undefined;
    return mutation(type, UPDATE, id, current.version + 1, next);
}

export function remove(type, id, {blockSeq = 0} = {}) {
    const current = held(type, id);
    if (!current) throw notLoaded();
    if (blockSeq && Number(blockSeq) < current.blockSeq) throw stale();
    return mutation(type, DELETE, id, current.version + 1);
}

// The operation groups of a write, by the number of OperationGroup.
export const ENTITY_WRITES = 1;
export const DEPLOYMENT_MOVE = 2;
export const PLAIN_VALUE_MOVE = 3;
export const ASSET_MOVE = 4;
export const SECRET_VALUE = 10;
export const SECRET_PLACEMENT = 11;
export const VIEWED_UPDATES = 13;
export const USER_APPROVAL = 14;

const bytesOf = value => new TextEncoder().encode(value);

// createSecret sends the create of a secret with the value it states, which
// the primary seals. A secret states its value in a write of its own group.
export const createSecret = ({spaceId, directoryId, key, value}) => writeGroup(SECRET_VALUE,
    create(SECRET, {id: 0, spaceId: Number(spaceId), fs: {key: key.trim(), directoryId}, value: bytesOf(value)}));

// setSecret sends the next value of a secret, with the mutations of the
// deployments that move to the value version the write makes: the one after
// held(SECRET, id).at.
export const setSecret = (id, value, ...deployments) => writeGroup(SECRET_VALUE,
    update(SECRET, id, entity => { entity.value = bytesOf(value); }), ...deployments);

// placeSecret sends the key and the directory of a secret as change leaves
// them. The secret keeps its value: the tree holds a secret with no value,
// and the write states none.
export const placeSecret = (id, change) => writeGroup(SECRET_PLACEMENT, update(SECRET, id, entity => { change(entity.fs); }));

// The time a write states, in whole seconds: the tables of the sessions
// hold seconds.
const now = () => new Date(Math.floor(Date.now() / 1000) * 1000);

// revokeLink revokes a user invite, a user recovery, a node invite or an
// agent session invite. The tree holds each of them without the hash of its
// token, and the write states none: the primary keeps the one it holds.
export const revokeLink = (type, id) => writeGroup(VIEWED_UPDATES, update(type, id, entity => { entity.revokedAt = now(); }));

const SESSION_APPROVED = 2, USER_ACTIVE = 1, USER_REJECTED = 4;

// approveAgentSession approves the request of an agent for a session of the
// user who is signed in.
export const approveAgentSession = id => writeGroup(VIEWED_UPDATES, update(AGENT_SESSION, id, entity => {
    entity.status = SESSION_APPROVED;
    entity.approvedAt = now();
}));

// approveUser makes a locked user active and gives it a grant for each
// source, in one write.
export const approveUser = (id, sources) => writeGroup(USER_APPROVAL,
    update(USER, id, entity => { entity.status = USER_ACTIVE; }),
    ...sources.map(source => create(AUTHZ_GRANT, {id: 0, name: '', disabled: false, builtin: 0, users: {exactUsers: {values: [Number(id)]}}, grant: source})));

// rejectUser makes a user who followed an invite and was not approved
// rejected. The user stays in the state, signs in no more, and its name is
// free for another user.
export const rejectUser = id => writeGroup(USER_APPROVAL, update(USER, id, entity => { entity.status = USER_REJECTED; }));

const NODE_MEMBER_NORMAL = 4, NODE_ENROLLMENT_CANCELLED = 2;

// acceptEnrollment answers the request for enrolment of a node: the node as
// a member under name, enrolled now, to run the release of the agent it
// runs, as agent and as proxy, with the hash its request states. A request
// another user answered since the tree held it is refused as stale.
export const acceptEnrollment = (id, name) => write(update(NODE, id, entity => {
    const running = entity.reported?.agent || {};
    const release = () => ({version: running.version || '', sha256: running.sha256});
    entity.status = NODE_MEMBER_NORMAL;
    entity.operator.name = name;
    entity.operator.enrolledTime = now();
    entity.software = {agent: release(), net: release()};
}));

// moveNodeSoftware states the software a member is to run, as next gives it
// from the node the tree holds. A release of another version than the node
// held states its hash.
export const moveNodeSoftware = (id, next) => write(update(NODE, id, entity => { entity.software = next(entity); }));

// rejectEnrollment closes the request for enrolment of a node.
export const rejectEnrollment = id => write(update(NODE, id, entity => { entity.status = NODE_ENROLLMENT_CANCELLED; }));

// write sends the mutations as one write of the group of entity writes and
// returns its receipt. It returns undefined, and sends nothing, when no
// mutation is left: every update it was given changed nothing.
export const write = (...mutations) => writeGroup(ENTITY_WRITES, ...mutations);

// writeGroup sends the mutations as one write of an operation group. The
// primary answers a write that it made and a write that it refused with the
// status 200: another status is a request that did not reach the write, or
// a failure. A write the primary refuses throws a WriteRefused, which holds
// the refusal.
// A write of one update that changes nothing returns undefined.
export async function writeGroup(group, ...mutations) {
    const stated = mutations.flat().filter(Boolean);
    if (!stated.length) return undefined;
    const {result} = await capi.postV1Write({operationGroupId: group, mutations: stated});
    if (result.refused) {
        const refused = new WriteRefused(result.refused);
        if (stated.length === 1 && refusedBy(refused, RULE_UNCHANGED)) return undefined;
        throw refused;
    }
    const frame = result.receipt;
    received(frame);
    for (const m of stated) {
        if (m.header.kind === DELETE) receipts.delete(key(m.header.entityType, m.header.entityId));
    }
    return frame;
}

// received keeps the entities a frame states: the receipt of a write, or the
// answer of an endpoint that writes. It returns the frame.
export function received(frame) {
    for (const change of changesOf(frame)) {
        if (change.removed) continue;
        const leaf = readLeaf(change);
        if (!leaf || !fields[leaf.type]) continue;
        const k = key(leaf.type, leaf.id);
        if (leaf.written >= (receipts.get(k)?.version || 0)) receipts.set(k, {entity: leaf.entity, version: leaf.written, blockSeq: leaf.meta.blockSeq, at: leaf.version});
    }
    return frame;
}

// created is the id a write gave the entity of a type it created.
export function created(frame, type) {
    let id = 0;
    for (const change of changesOf(frame)) {
        if (change.removed) continue;
        const leaf = readLeaf(change);
        if (leaf && leaf.type === type) id = Math.max(id, leaf.id);
    }
    return id;
}
