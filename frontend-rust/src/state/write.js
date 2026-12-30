import {record} from '../browser/model.js';
import {LINK_ACTIVE, LINK_REVOKED, USER_ACTIVE, USER_REJECTED} from '../lib/userLinks.js';
// The one write: a list of mutations, each the whole entity it leaves and
// the version it makes. A page builds its mutations from the entities the
// tree holds and sends them in one request.
import {nodeKeys, request} from '../browser/index.js';
import {RULE_UNCHANGED, WriteRefused, refusedBy} from '../lib/writeRefusal.js';
import {heldEntity} from './deployments.js';
import {ADMINISTRATOR, dirIdForWire} from '../lib/valueExplorer.js';
import {
    AGENT_SESSION, AGENT_SESSION_INVITE, ASSET, ASSET_DIRECTORY, CLUSTER_GRANT, CLUSTER_GRANT_TEMPLATE, SPACE_GRANT, SPACE_GRANT_TEMPLATE, SOURCE, DEPLOYMENT, INGRESS, NETWORK_POLICY, NODE, NODE_ACCESS_POLICY,
    NODE_INVITE, NODE_PROFILE, PLAIN_VALUE, SECRET, SPACE_SERVICE_ACCOUNT, CLUSTER_SERVICE_ACCOUNT, SPACE, DOMAIN_ALLOCATION, SYSTEM_CONFIG, USER, USER_PROFILE, USER_INVITE, USER_RECOVERY, USER_SESSION,
    SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT, placementOf, VAULT_DIRECTORY, changesOf, readLeaf,
} from './tree.js';

const CREATE = 1, UPDATE = 2, DELETE = 3, CLONE = 4;

// The field of the entity union that holds an entity of each type.
const fields = {
    [INGRESS]: 'ingress', [DEPLOYMENT]: 'deployment', [NODE]: 'node', [SECRET]: 'secret', [PLAIN_VALUE]: 'plainValue', [ASSET]: 'asset',
    [SECRET_PLACEMENT]: 'secretPlacement', [PLAIN_VALUE_PLACEMENT]: 'plainValuePlacement', [ASSET_PLACEMENT]: 'assetPlacement',
    [NETWORK_POLICY]: 'networkPolicy', [SPACE]: 'space', [VAULT_DIRECTORY]: 'vaultDirectory', [ASSET_DIRECTORY]: 'assetDirectory',
    [SPACE_GRANT_TEMPLATE]: 'spaceGrantTemplate', [SPACE_GRANT]: 'spaceGrant', [SOURCE]: 'source',
    [CLUSTER_GRANT_TEMPLATE]: 'clusterGrantTemplate', [CLUSTER_GRANT]: 'clusterGrant', [SYSTEM_CONFIG]: 'systemConfig',
    [DOMAIN_ALLOCATION]: 'domainAllocation', [NODE_ACCESS_POLICY]: 'nodeAccessPolicy',
    [USER]: 'user', [USER_PROFILE]: 'userProfile', [USER_INVITE]: 'userInvite', [USER_RECOVERY]: 'userRecovery', [NODE_INVITE]: 'nodeInvite',
    [NODE_PROFILE]: 'nodeProfile', [AGENT_SESSION]: 'agentSession', [USER_SESSION]: 'userSession',
    [SPACE_SERVICE_ACCOUNT]: 'spaceServiceAccount', [CLUSTER_SERVICE_ACCOUNT]: 'clusterServiceAccount', [AGENT_SESSION_INVITE]: 'agentSessionInvite',
};

// The Rust Viewer includes in-flight receipts in its edit base.
export const held = heldEntity;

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
    if (JSON.stringify(current.entity) === JSON.stringify(next)) return undefined;
    return mutation(type, UPDATE, id, current.version + 1, next);
}

export function remove(type, id, {blockSeq = 0} = {}) {
    const current = held(type, id);
    if (!current) throw notLoaded();
    if (blockSeq && Number(blockSeq) < current.blockSeq) throw stale();
    return mutation(type, DELETE, id, current.version + 1);
}

export const ENTITY_WRITES = 'entityWrites';
export const DEPLOYMENT_MOVE = 'deploymentMove';
export const PLAIN_VALUE_MOVE = 'plainValueMove';
export const ASSET_MOVE = 'assetMove';
export const SECRET_VALUE = 'secretValue';
export const SECRET_MOVE = 'secretMove';
export const REVOKE_LINK = 'revokeLink';
export const USER_APPROVAL = 'userApproval';

const bytesOf = value => new TextEncoder().encode(value);

// secretValue sends a write of a secret with its value beside it. The
// browser encrypts the value to the key of the scope of the secret, and the
// write states no value.
const secretValue = (value, ...mutations) => send(SECRET_VALUE, mutations, changes => ({value: bytesOf(value), changes}));

// The placement takes the resource ID allocated to the preceding create.
export function createPlaced(type, entity, {key, directoryId}) {
    const placement = placementOf[type];
    return [
        create(type, entity),
        create(placement.type, {[placement.id]: 0, spaceId: entity.spaceId, key, directoryId: dirIdForWire(directoryId)}),
    ];
}

export const removePlaced = (type, id) => [remove(placementOf[type].type, id), remove(type, id)];

export function createSecret({spaceId, directoryId, key, value, purpose = ADMINISTRATOR}) {
    const secret = spaceId ? {id: 0, spaceId} : {id: 0, purpose};
    return secretValue(value, ...createPlaced(SECRET, secret, {key: key.trim(), directoryId}));
}

// setSecret sends the next value of a secret, with the mutations of the
// deployments that move to the value version the write makes: the one after
// held(SECRET, id).at. The mutation of the secret states it as it is.
export function setSecret(id, value, ...deployments) {
    const current = held(SECRET, id);
    if (!current?.entity) throw notLoaded();
    return secretValue(value, mutation(SECRET, UPDATE, id, current.version + 1, structuredClone(current.entity)), ...deployments);
}

// revokeLink revokes a user invite, a user recovery, a node invite or an
// agent session invite. Revocation disables every copy of that link.
export const revokeLink = (type, id) => writeGroup(REVOKE_LINK, update(type, id, entity => {
    if (entity.status !== LINK_ACTIVE) throw stale();
    entity.status = LINK_REVOKED;
}));

// approveUser makes a locked user active and gives it a grant for each
// source, in one write.
export const approveUser = (id, sources) => writeGroup(USER_APPROVAL,
    update(USER, id, entity => { entity.status = USER_ACTIVE; }),
    ...sources.map(({suggestion: {value}}) => {
        const subjects = {value:{exactUsers:{users:[Number(id)]}}};
        const common = {id:0, disabled:false, subjects};
        if (value.suggestedSpaceGrant) return create(SPACE_GRANT, {...common,...value.suggestedSpaceGrant});
        if (value.clusterGrantTerms) return create(CLUSTER_GRANT, {...common,builtin:1,terms:value.clusterGrantTerms});
        throw new Error("Unknown grant type");
    }));

// rejectUser makes a user who followed an invite and was not approved
// rejected. The user stays in the state, signs in no more, and its name is
// free for another user.
export const rejectUser = id => writeGroup(USER_APPROVAL, update(USER, id, entity => { entity.status = USER_REJECTED; }));

const NODE_MEMBER_ACTIVE = 3, NODE_ENROLLMENT_CANCELLED = 2;

// Approval enrolls the worker with its existing binaries. Upgrading to a
// verified release is a separate operation.
export const acceptEnrollment = (id, name) => write(update(NODE, id, entity => {
    if (!nodeKeys.signed(entity)) throw new Error('The request of this node is not signed by its own key. Reject it.');
    entity.status = NODE_MEMBER_ACTIVE;
    entity.operator.name = name;
    entity.operator.enrolledTime = new Date();
}));

// moveNodeRelease states the release a member is to run and, for a node
// that runs containers, its proxy release. A part that is left out is not
// stated: the node keeps the release it runs, and runs the proxy of that
// release.
export const moveNodeRelease = (id, {release, proxy}) => write(update(NODE, id, entity => {
    if (release) entity.release = release;
    else delete entity.release;
    const containers = entity.capabilities?.containers;
    if (!containers) return;
    if (proxy) containers.proxy = proxy;
    else delete containers.proxy;
}));

// setNodeProfile makes a node reference the shared profile at its current
// version, or state no profile.
export const setNodeProfile = (id, profile) => write(update(NODE, id, entity => {
    if (profile) entity.profile = {value: {reference: {profileId: Number(profile.id), version: Number(profile.version)}}};
    else delete entity.profile;
}));

// updateNodeProfile changes a shared profile. A node references a profile
// at a version, so the same write moves every node that references the
// profile to the new version. nodes is the ids of the nodes the state holds.
export const updateNodeProfile = (id, nodes, change) => {
    const profile = update(NODE_PROFILE, id, change);
    if (!profile) return;
    const follow = nodes.map(node => update(NODE, node, entity => {
        const reference = entity.profile?.value?.reference;
        if (reference && Number(reference.profileId) === Number(id)) reference.version = profile.header.version;
    }));
    return write(profile, ...follow);
};

// rejectEnrollment closes the request for enrolment of a node.
export const rejectEnrollment = id => write(update(NODE, id, entity => { entity.status = NODE_ENROLLMENT_CANCELLED; }));

// write sends the mutations as one write of the group of entity writes and
// returns its receipt. It returns undefined, and sends nothing, when no
// mutation is left: every update it was given changed nothing.
export const write = (...mutations) => writeGroup(ENTITY_WRITES, ...mutations);

export const writeGroup = (operation, ...mutations) => send(operation, mutations, changes => changes);

async function send(operation, mutations, input) {
    const stated = mutations.flat().filter(Boolean);
    if (!stated.length) return;
    try {
        const changes = stated.map(({header, body}) => {
            const field = fields[header.entityType];
            return body.payload ? {header, body: {payload: {value: {[field]: record(field, body.payload.value[field])}}}} : {header, body};
        });
        return await request(operation, input(changes));
    } catch (error) {
        if (!error.refusal) throw error;
        const refused = new WriteRefused(error.refusal);
        if (stated.length === 1 && refusedBy(refused, RULE_UNCHANGED)) return;
        throw refused;
    }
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
