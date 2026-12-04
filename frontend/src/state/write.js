// The one write: a list of mutations, each the whole entity it leaves and
// the version it makes. A page builds its mutations from the entities the
// tree holds and sends them in one request.
import {capi} from '../capi/index.js';
import {encodeCoreEntity} from '../capi/model.js';
import {heldEntity} from './deployments.js';
import {
    ASSET, ASSET_DIRECTORY, AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, DEPLOYMENT, NETWORK_POLICY, NODE, NODE_ACCESS_POLICY, PLAIN_VALUE,
    SECRET, SPACE, SPACE_DOMAIN_POLICY, SYSTEM_CONFIG, VAULT_DIRECTORY, changesOf, readLeaf,
} from './tree.js';

const CREATE = 1, UPDATE = 2, DELETE = 3, CLONE = 5;

// The field of the entity union that holds an entity of each type.
const fields = {
    [DEPLOYMENT]: 'deployment', [NODE]: 'node', [SECRET]: 'secret', [PLAIN_VALUE]: 'plainValue', [ASSET]: 'asset',
    [NETWORK_POLICY]: 'networkPolicy', [SPACE]: 'space', [VAULT_DIRECTORY]: 'vaultDirectory', [ASSET_DIRECTORY]: 'assetDirectory',
    [AUTHZ_GRANT_TEMPLATE]: 'authzGrantTemplate', [AUTHZ_GRANT]: 'authzGrant', [SYSTEM_CONFIG]: 'systemConfig',
    [SPACE_DOMAIN_POLICY]: 'spaceDomainPolicy', [NODE_ACCESS_POLICY]: 'nodeAccessPolicy',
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

// write sends the mutations as one write of the group of entity writes and
// returns its receipt. It returns undefined, and sends nothing, when no
// mutation is left: every update it was given changed nothing.
export const write = (...mutations) => writeGroup(ENTITY_WRITES, ...mutations);

// writeGroup sends the mutations as one write of an operation group.
export async function writeGroup(group, ...mutations) {
    const stated = mutations.flat().filter(Boolean);
    if (!stated.length) return undefined;
    let frame;
    try {
        frame = await capi.postV1Write({operationGroupId: group, mutations: stated});
    } catch (e) {
        if (stated.length === 1 && e.apiErr?.internalErr === 'write_unchanged') return undefined;
        throw e;
    }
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
