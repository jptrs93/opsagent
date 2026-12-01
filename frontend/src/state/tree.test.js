import assert from 'node:assert/strict';
import test from 'node:test';
import {applyMessage, createTree, observedClock, resetTree, written} from './tree.js';

const DEPLOYMENT = 1, INSTANCE = 2, NODE = 3, SECRET = 4, PLAIN_VALUE = 5, NETWORK_POLICY = 7, SPACE = 8, AUTHZ_GRANT_TEMPLATE = 12, AUTHZ_GRANT = 13,
    SYSTEM_CONFIG = 15, INSTANCE_STATUS = 16, NODE_STATUS = 17, AGENT_SESSION = 18, USER_SESSION = 19, NIX_STORE_RESET = 20, SPACE_DOMAIN_POLICY = 22, NODE_ACCESS_POLICY = 23, ACME_ISSUANCE_ATTEMPT = 27;
const fields = {[DEPLOYMENT]: 'deployment', [INSTANCE]: 'instance', [NODE]: 'node', [SECRET]: 'secret', [PLAIN_VALUE]: 'plainValue',
    [NETWORK_POLICY]: 'networkPolicy', [SPACE]: 'space', [AUTHZ_GRANT_TEMPLATE]: 'authzGrantTemplate', [AUTHZ_GRANT]: 'authzGrant', [SYSTEM_CONFIG]: 'systemConfig',
    [INSTANCE_STATUS]: 'instanceStatus', [NODE_STATUS]: 'nodeStatus', [AGENT_SESSION]: 'agentSession', [USER_SESSION]: 'userSession',
    [NIX_STORE_RESET]: 'nixStoreReset', [SPACE_DOMAIN_POLICY]: 'spaceDomainPolicy', [NODE_ACCESS_POLICY]: 'nodeAccessPolicy', [ACME_ISSUANCE_ATTEMPT]: 'acmeIssuanceAttempt'};

const coreEntity = (type, entity) => ({value: {[fields[type]]: entity}});
export const create = (type, id, entity, meta) => ({value: {create: {entityType: type, entityId: id, entity: coreEntity(type, entity), ...(meta ? {meta} : {})}}});
export const update = (type, id, entity, meta) => ({value: {update: {entityType: type, entityId: id, entity: coreEntity(type, entity), ...(meta ? {meta} : {})}}});
export const remove = (type, id) => ({value: {delete: {entityType: type, entityId: id}}});
export const clone = (type, id, sourceId, entity, meta) => ({value: {clone: {entityType: type, entityId: id, sourceId, entity: coreEntity(type, entity), ...(meta ? {meta} : {})}}});
export const event = (seq, mutations, actor = 0) => ({seq, time: seq * 1000, actor, mutations});
export const message = (events, extra = {}) => ({events, seq: events.at(-1)?.seq || 0, ...extra});
// A snapshot entry's meta carries the envelope of the entity's last write.
export const entry = (type, id, entity, meta = {}) => ({entityType: type, entityId: id, entity: coreEntity(type, entity), meta: {updatedTime: (meta.updatedSeq || 0) * 1000, ...meta}});
export const snapshot = (seq, entities) => ({snapshot: {seq, entities}, seq, synced: true});

export const deployment = () => ({name: 'api', spaceId: 1, spec: {workload: {value: {container: {version: 'v1'}}}}, scheduling: {running: true}});
export const deploymentMeta = (version = 1, extra = {}) => ({version, createdTime: 0, ...extra});
export const instance = (id, version = 1, state = 0, instanceOrdinal = 0, deploymentId = 7) => ({id, deployment: {deploymentId, version}, state, instanceOrdinal});
const deploymentEvents = (...versions) => versions.map((version, i) => event(i + 1, [(version === 1 ? create : update)(DEPLOYMENT, 7, deployment(), deploymentMeta(version))]));
const plainValue = value => ({fs: {key: 'c'}, spaceId: 1, value});

test('events fold every collection, advance the seq, and ignore replays', () => {
    const tree = createTree();
    const msg = message([event(5, [create(DEPLOYMENT, 7, deployment(), deploymentMeta()), create(PLAIN_VALUE, 2, plainValue('one'), {valueVersion: 1})], 9)]);
    const changed = applyMessage(tree, msg);
    assert.equal(tree.seq, 5);
    assert.deepEqual([...changed], ['deployments', 'plainValues']);
    assert.deepEqual(tree.plainValues.get(2).map(e => [e.seq, e.author, e.valueVersion, e.value.value]), [[5, 9, 1, 'one']]);
    assert.equal(tree.deployments.get(7).get(1).meta.updatedTime, 5000);
    assert.equal(applyMessage(tree, msg).size, 0);
    assert.equal(applyMessage(tree, message([event(4, [remove(PLAIN_VALUE, 2)])])).size, 0);
    assert.equal(tree.plainValues.get(2).length, 1);
    applyMessage(tree, message([event(6, [update(PLAIN_VALUE, 2, plainValue('two'), {valueVersion: 2})])]));
    assert.deepEqual(tree.plainValues.get(2).map(e => e.valueVersion), [1, 2]);
});

test('a snapshot replaces the tree with every retained version, value history, tombstone, and document meta', () => {
    const tree = createTree();
    applyMessage(tree, message([event(3, [create(SPACE, 9, {id: 9, name: 'stale'})])]));
    const changed = applyMessage(tree, snapshot(50, [
        entry(DEPLOYMENT, 7, {...deployment(), name: 'v1'}, deploymentMeta(1, {createdTime: 1000, updatedSeq: 10, updatedActor: 2})),
        entry(DEPLOYMENT, 7, {...deployment(), name: 'v3'}, deploymentMeta(3, {createdTime: 1000, updatedSeq: 12, updatedActor: 2})),
        entry(DEPLOYMENT, 8, deployment(), deploymentMeta(2, {createdTime: 2000, deleted: true, updatedSeq: 20, updatedActor: 3})),
        entry(INSTANCE, 10, instance(10, 1), {updatedSeq: 11}),
        entry(INSTANCE, 11, instance(11, 2, 0, 0, 8), {updatedSeq: 19}),
        entry(PLAIN_VALUE, 2, plainValue('one'), {valueVersion: 1, createdTime: 5000, updatedSeq: 5, updatedActor: 9}),
        entry(PLAIN_VALUE, 2, plainValue('two'), {valueVersion: 2, createdTime: 5000, updatedSeq: 6, updatedActor: 9}),
        entry(USER_SESSION, 3, {id: 3, sessionId: 'u1'}, {createdTime: 7000, updatedSeq: 7, updatedActor: 1}),
    ]));
    assert.equal(changed.has('spaces'), true, 'a snapshot reports every collection as changed');
    assert.equal(tree.spaces.size, 0);
    assert.equal(tree.seq, 50);
    const versions = tree.deployments.get(7);
    assert.deepEqual([...versions.keys()], [1, 3]);
    const v3 = versions.get(3);
    assert.deepEqual([v3.meta.version, v3.meta.createdTime, v3.meta.updatedSeq, v3.meta.updatedTime, v3.meta.updatedActor, v3.meta.deleted, v3.deployment.name], [3, 1000, 12, 12000, 2, false, 'v3']);
    const deleted = tree.deployments.get(8);
    assert.deepEqual([...deleted.keys()], [2, 3]);
    assert.equal(deleted.get(2).meta.deleted, false, 'the retained version of a deleted deployment is live; its tombstone follows');
    assert.deepEqual([deleted.get(3).meta.deleted, deleted.get(3).meta.updatedSeq, deleted.get(3).meta.updatedActor, deleted.get(3).deployment.name], [true, 20, 3, 'api']);
    assert.deepEqual(tree.plainValues.get(2).map(e => [e.valueVersion, e.seq, e.eventTime, e.author, e.value.value]), [[1, 5, 5000, 9, 'one'], [2, 6, 6000, 9, 'two']]);
    assert.deepEqual(tree.userSessions.get(3), {id: 3, sessionId: 'u1', createdAt: new Date(7000), author: 1});
});

test('observed statuses merge by clock, tolerate arriving before their parent, and drop stale replays', () => {
    const tree = createTree();
    const at = nanos => Object.defineProperty(new Date(1000), 'epochNanoseconds', {value: nanos});
    const status = nanos => ({instanceId: 11, updatedAt: at(nanos), preparer: {inputs: 1}});
    const newer = status(1000000002n), older = status(1000000001n);
    applyMessage(tree, message([
        event(7, [create(INSTANCE_STATUS, 11, newer), create(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(10), isConnected: true})]),
        event(8, [create(DEPLOYMENT, 7, deployment(), deploymentMeta()), create(INSTANCE, 11, instance(11)), create(NODE, 1, {})]),
    ]));
    assert.equal(tree.instanceStatuses.get(11), newer, 'a status ahead of its parent in the same message is kept');
    assert.equal(tree.nodeStatuses.get(1).isConnected, true);
    const changed = applyMessage(tree, message([event(9, [update(INSTANCE_STATUS, 11, older), update(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(9), isConnected: false})])]));
    assert.equal(changed.size, 0, 'older clocks do not replace newer observations');
    assert.equal(tree.instanceStatuses.get(11), newer);
    assert.equal(observedClock(newer.updatedAt) - observedClock(older.updatedAt), 1n);
    assert.equal(tree.seq, 9, 'the message seq advances even when nothing changed');
});

test('sidecars update without advancing the seq and survive a snapshot', () => {
    const tree = createTree();
    applyMessage(tree, message([event(8, [create(SPACE, 1, {id: 1, name: 'global'})])]));
    const status = {assetPending: 2};
    assert.deepEqual([...applyMessage(tree, {backupStatus: status})], ['backupStatus']);
    assert.equal(tree.backupStatus, status);
    assert.equal(tree.seq, 8);
    applyMessage(tree, snapshot(12, [entry(SPACE, 2, {id: 2, name: 'other'}, {updatedSeq: 12})]));
    assert.equal(tree.backupStatus, status);
    assert.deepEqual([...tree.spaces.keys()], [2]);
    assert.equal(tree.seq, 12);
    resetTree(tree, {preserveSidecars: false});
    assert.equal(tree.backupStatus, undefined);
});

test('a snapshot replaces every collection even when its sequence goes backwards', () => {
    const tree = createTree();
    applyMessage(tree, message([event(9, [create(DEPLOYMENT, 7, deployment(), deploymentMeta()), create(SPACE, 0, {id: 0, name: 'system'}), create(AUTHZ_GRANT, 1, {users: {exactUsers: {values: [7]}}}), create(NODE, 1, {}), create(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(5), isConnected: true})])]));
    applyMessage(tree, snapshot(2, [entry(SPACE, 1, {id: 1, name: 'global'}, {updatedSeq: 2})]));
    assert.equal(tree.deployments.size, 0);
    assert.equal(tree.nodeStatuses.size, 0);
    assert.deepEqual([...tree.spaces.keys()], [1]);
    assert.equal(tree.authzGrants.size, 0);
    assert.equal(tree.seq, 2);
});

test('pins survive desired updates and prune once a newer instance supersedes the final run', () => {
    const tree = createTree();
    applyMessage(tree, message([...deploymentEvents(1, 2, 3), event(4, [create(INSTANCE, 10, instance(10, 1, 2))])]));
    assert.deepEqual([...tree.deployments.get(7).keys()], [1, 3]);
    applyMessage(tree, message([event(5, [create(INSTANCE, 11, instance(11, 3))])]));
    assert.deepEqual([...tree.deployments.get(7).keys()], [3]);
    assert.deepEqual([...tree.instances.keys()], [11]);
});

test('a deployment delete keeps live pins as a tombstone until finalization, then drops the entity', () => {
    const tree = createTree();
    applyMessage(tree, message([...deploymentEvents(1), event(2, [create(INSTANCE, 10, instance(10))])]));
    applyMessage(tree, message([event(3, [remove(DEPLOYMENT, 7)])]));
    const versions = tree.deployments.get(7);
    assert.deepEqual([...versions.keys()], [1, 2]);
    assert.equal(versions.get(2).meta.deleted, true);
    assert.equal(versions.get(2).meta.updatedSeq, 3);
    applyMessage(tree, message([event(4, [update(INSTANCE, 10, instance(10, 1, 2))])]));
    assert.equal(tree.deployments.size, 0);
    assert.equal(tree.instances.size, 0);
    assert.equal(applyMessage(tree, message([event(5, [remove(DEPLOYMENT, 8)])])).size, 0, 'a delete of an unknown deployment is ignored');
});

test('deletes remove histories, events, and documents', () => {
    const tree = createTree();
    applyMessage(tree, message([event(1, [create(SECRET, 2, {}, {valueVersion: 1}), create(NETWORK_POLICY, 3, {action: 1}), create(SPACE_DOMAIN_POLICY, 5, {id: 5, name: 'p'}), create(SPACE, 4, {id: 4}), create(NODE, 1, {}), create(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(5), isConnected: true})])]));
    applyMessage(tree, message([event(2, [remove(SECRET, 2), remove(NETWORK_POLICY, 3), remove(SPACE_DOMAIN_POLICY, 5), remove(SPACE, 4), remove(NODE, 1)])]));
    assert.equal(tree.secrets.size + tree.networkPolicies.size + tree.spaceDomainPolicies.size + tree.spaces.size + tree.nodes.size + tree.nodeStatuses.size + tree.nodeStatusClocks.size, 0);
});

test('space domain policies keep the latest entity under the seq of its last write', () => {
    const tree = createTree();
    const policy = disabled => ({id: 5, name: 'prod-only', disabled, rule: {effect: {value: {deny: {}}}}});
    assert.deepEqual([...applyMessage(tree, message([event(4, [create(SPACE_DOMAIN_POLICY, 5, policy(false))])]))], ['spaceDomainPolicies']);
    applyMessage(tree, message([event(6, [update(SPACE_DOMAIN_POLICY, 5, policy(true))])]));
    assert.deepEqual(tree.spaceDomainPolicies.get(5), {spaceDomainPolicyId: 5, seq: 6, value: policy(true)});
    const reconnected = createTree();
    applyMessage(reconnected, snapshot(9, [entry(SPACE_DOMAIN_POLICY, 5, policy(true), {updatedSeq: 6})]));
    assert.deepEqual(reconnected.spaceDomainPolicies, tree.spaceDomainPolicies);
});

test('node access policies keep the latest entity under the seq of its last write', () => {
    const tree = createTree();
    const policy = disabled => ({id: 2, name: 'all_spaces_everywhere', disabled, builtin: 2, nodes: {allNodesExcluding: {values: []}}});
    assert.deepEqual([...applyMessage(tree, message([event(4, [create(NODE_ACCESS_POLICY, 2, policy(false))])]))], ['nodeAccessPolicies']);
    applyMessage(tree, message([event(6, [update(NODE_ACCESS_POLICY, 2, policy(true))])]));
    assert.deepEqual(tree.nodeAccessPolicies.get(2), {nodeAccessPolicyId: 2, seq: 6, value: policy(true)});
    const reconnected = createTree();
    applyMessage(reconnected, snapshot(9, [entry(NODE_ACCESS_POLICY, 2, policy(true), {updatedSeq: 6})]));
    assert.deepEqual(reconnected.nodeAccessPolicies, tree.nodeAccessPolicies);
    applyMessage(tree, message([event(7, [remove(NODE_ACCESS_POLICY, 2)])]));
    assert.equal(tree.nodeAccessPolicies.size, 0);
});

test('the node access sidecar replaces the held one and survives a snapshot', () => {
    const tree = createTree();
    const first = {items: [{nodeId: 1, runDeploymentSpaces: [1, 2]}]};
    assert.deepEqual([...applyMessage(tree, {nodeAccess: first})], ['nodeAccess']);
    assert.equal(tree.nodeAccess, first);
    applyMessage(tree, snapshot(3, []));
    assert.equal(tree.nodeAccess, first);
    const next = {items: [{nodeId: 1, runDeploymentSpaces: [1]}]};
    const changed = applyMessage(tree, {...snapshot(4, []), nodeAccess: next});
    assert.equal(tree.nodeAccess, next);
    assert.equal(changed.has('nodeAccess'), true);
});

test('entity types the browser does not fold are skipped', () => {
    const tree = createTree();
    const changed = applyMessage(tree, message([event(3, [create(NIX_STORE_RESET, 1, {id: 1}), remove(NIX_STORE_RESET, 1)])]));
    assert.equal(changed.size, 0);
    assert.equal(tree.seq, 3);
    assert.doesNotThrow(() => applyMessage(tree, snapshot(4, [entry(NIX_STORE_RESET, 1, {id: 1}, {updatedSeq: 4})])));
});

test('late observed statuses for pruned instances do not create orphan state', () => {
    const tree = createTree();
    applyMessage(tree, message([...deploymentEvents(1), event(2, [create(INSTANCE, 10, instance(10, 1, 2))])]));
    applyMessage(tree, message([event(3, [create(INSTANCE, 11, instance(11))])]));
    applyMessage(tree, message([event(4, [create(INSTANCE_STATUS, 10, {instanceId: 10, updatedAt: new Date(100), runner: {status: 2}})])]));
    assert.equal(tree.instanceStatuses.has(10), false);
    assert.equal(tree.instanceStatusClocks.has(10), false);
});

test('sessions and system config are latest-only documents', () => {
    const tree = createTree();
    applyMessage(tree, message([event(10, [create(AGENT_SESSION, 1, {id: 1, sessionId: 'mine', status: 1}), create(USER_SESSION, 2, {id: 2, sessionId: 'u1'}), create(SYSTEM_CONFIG, 1, {id: 1, settings: {a: 1}})])]));
    applyMessage(tree, message([event(11, [update(AGENT_SESSION, 1, {id: 1, sessionId: 'mine', status: 2}), create(USER_SESSION, 3, {id: 3, sessionId: 'u2'}), update(SYSTEM_CONFIG, 1, {id: 1, settings: {a: 2}})])]));
    assert.equal(tree.agentSessions.get(1).status, 2);
    assert.equal(tree.userSessions.size, 2);
    assert.deepEqual(tree.systemConfig, {seq: 11, id: 1, settings: {a: 2}});
});

test('observed tombstones clear live and reconnected views and retain their clock', () => {
    const parents = [event(40, [create(DEPLOYMENT, 7, deployment(), deploymentMeta()), create(INSTANCE, 11, instance(11)), create(NODE, 1, {})])];
    const initial = [create(INSTANCE_STATUS, 11, {instanceId: 11, updatedAt: new Date(10), runner: {status: 1}}), create(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(10), isConnected: true})];
    const clearedInstance = {instanceId: 11, updatedAt: new Date(20), preparer: {}, runner: {lastRestartAt: new Date(0), networkDiagnostics: []}};
    const clearedNode = {nodeId: 1, updatedAt: new Date(20), lastConnectedAt: new Date(0), isConnected: false};
    const cleared = [update(INSTANCE_STATUS, 11, clearedInstance), update(NODE_STATUS, 1, clearedNode)];
    const live = createTree(), reconnect = createTree();
    applyMessage(live, message([...parents, event(41, initial)]));
    applyMessage(live, message([event(42, cleared)]));
    applyMessage(reconnect, snapshot(42, [
        entry(DEPLOYMENT, 7, deployment(), deploymentMeta(1, {updatedSeq: 40})), entry(INSTANCE, 11, instance(11), {updatedSeq: 40}), entry(NODE, 1, {}, {updatedSeq: 40}),
        entry(INSTANCE_STATUS, 11, clearedInstance, {updatedSeq: 42}), entry(NODE_STATUS, 1, clearedNode, {updatedSeq: 42}),
    ]));
    for (const tree of [live, reconnect]) {
        assert.equal(tree.instanceStatuses.size, 0);
        assert.equal(tree.nodeStatuses.size, 0);
        applyMessage(tree, message([event(43, initial)]));
        assert.equal(tree.instanceStatuses.size, 0, 'delayed instance status must stay cleared');
        assert.equal(tree.nodeStatuses.size, 0, 'delayed node status must stay cleared');
        applyMessage(tree, message([event(44, [update(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(21), isConnected: true})])]));
        assert.equal(tree.nodeStatuses.get(1).isConnected, true);
        assert.equal(tree.seq, 44);
    }
    assert.deepEqual(live, reconnect);
});

test('heartbeats advance the seq replays are judged against', () => {
    const tree = createTree();
    applyMessage(tree, message([event(3, [create(SPACE, 1, {id: 1})])]));
    applyMessage(tree, {seq: 9, heartbeat: true});
    assert.equal(tree.seq, 9);
    assert.equal(applyMessage(tree, message([event(8, [create(SPACE, 2, {id: 2})])])).size, 0, 'an event at or below the seq is a replay');
});

test('grant events merge by identity and deletes survive replay and reconnect', () => {
    const tree = createTree();
    const grant = () => ({id: 10, users: {exactUsers: {values: [7]}}, grant: {value: {template: {templateId: 1, args: []}}}});
    applyMessage(tree, message([event(1, [create(AUTHZ_GRANT, 10, grant(), {createdTime: 10})], 4)]));
    applyMessage(tree, message([event(2, [create(AUTHZ_GRANT, 11, grant(), {createdTime: 11})], 4)]));
    assert.deepEqual([...tree.authzGrants.keys()], [10, 11]);
    applyMessage(tree, message([event(3, [remove(AUTHZ_GRANT, 10)])]));
    assert.deepEqual([...tree.authzGrants.keys()], [11]);
    assert.equal(applyMessage(tree, message([event(2, [create(AUTHZ_GRANT, 10, grant(), {createdTime: 10})])])).size, 0);
    const reconnected = createTree();
    applyMessage(reconnected, snapshot(2, [entry(AUTHZ_GRANT, 11, grant(), {createdTime: 11, updatedSeq: 2, updatedActor: 4})]));
    applyMessage(reconnected, {seq: 3, heartbeat: true});
    assert.deepEqual(tree.authzGrants, reconnected.authzGrants);
    assert.deepEqual(tree.authzGrants.get(11), {authzGrantId: 11, seq: 2, author: 4, createdTime: 11, value: grant()});
});

test('grant templates fold as latest-only documents under their own collection', () => {
    const tree = createTree();
    const template = {id: 4, name: 'viewer', builtin: false, spec: {arguments: [], rules: []}};
    const changed = applyMessage(tree, message([event(1, [create(AUTHZ_GRANT_TEMPLATE, 4, template, {createdTime: 100, updatedActor: 2})], 2)]));
    assert.deepEqual([...changed], ['authzGrantTemplates']);
    assert.deepEqual(tree.authzGrantTemplates.get(4), {...template, createdAt: new Date(100), author: 2});
    const reconnected = createTree();
    applyMessage(reconnected, snapshot(1, [entry(AUTHZ_GRANT_TEMPLATE, 4, template, {createdTime: 100, updatedSeq: 1, updatedActor: 2})]));
    assert.deepEqual(reconnected.authzGrantTemplates, tree.authzGrantTemplates);
    applyMessage(tree, message([event(2, [remove(AUTHZ_GRANT_TEMPLATE, 4)])]));
    assert.equal(tree.authzGrantTemplates.size, 0);
});

test('written reads the entity a write response addressed', () => {
    const response = event(9, [create(PLAIN_VALUE, 2, plainValue('one'), {valueVersion: 1, createdTime: 9000}), update(INSTANCE, 3, instance(3))], 4);
    assert.deepEqual(written(response, PLAIN_VALUE), {id: 2, seq: 9, time: 9000, actor: 4, created: true,
        entity: plainValue('one'), meta: {valueVersion: 1, createdTime: 9000}});
    assert.equal(written(response, INSTANCE).created, false);
    assert.equal(written(response, DEPLOYMENT), undefined);
    assert.equal(written(undefined, PLAIN_VALUE), undefined);
});

test('a clone folds as a create', () => {
    const tree = createTree();
    applyMessage(tree, message([event(1, [create(PLAIN_VALUE, 2, plainValue('one'), {valueVersion: 1}), create(DEPLOYMENT, 7, deployment(), deploymentMeta())])]));
    const changed = applyMessage(tree, message([event(2, [
        clone(PLAIN_VALUE, 3, 2, plainValue('one'), {valueVersion: 1}), remove(PLAIN_VALUE, 2),
        clone(DEPLOYMENT, 8, 7, deployment(), deploymentMeta()), remove(DEPLOYMENT, 7),
    ], 9)]));
    assert.deepEqual([...changed], ['plainValues', 'deployments']);
    assert.deepEqual([...tree.plainValues.keys()], [3]);
    assert.deepEqual(tree.plainValues.get(3).map(e => [e.plainValueId, e.seq, e.author, e.eventType, e.valueVersion, e.value.value]), [[3, 2, 9, 1, 1, 'one']]);
    assert.deepEqual([...tree.deployments.keys()], [8]);
    assert.deepEqual([tree.deployments.get(8).get(1).meta.version, tree.deployments.get(8).get(1).meta.deleted], [1, false]);
    const created = createTree();
    applyMessage(created, message([event(2, [create(PLAIN_VALUE, 3, plainValue('one'), {valueVersion: 1}), create(DEPLOYMENT, 8, deployment(), deploymentMeta())], 9)]));
    assert.deepEqual(tree.plainValues, created.plainValues);
    assert.deepEqual(tree.deployments, created.deployments);
});

test('a mutation of an unknown kind is an error and is not skipped', () => {
    const tree = createTree();
    for (const unknown of [{value: {}}, {}, {value: {merge: {entityType: PLAIN_VALUE, entityId: 2}}}]) {
        assert.throws(() => applyMessage(tree, message([event(1, [unknown])])), /unknown mutation kind/);
        assert.throws(() => written(event(1, [unknown]), PLAIN_VALUE), /unknown mutation kind/);
    }
    assert.equal(tree.seq, 0);
    assert.throws(() => applyMessage(tree, message([event(1, [create(PLAIN_VALUE, 2, plainValue('one'), {valueVersion: 1}), {value: {}}])])), /unknown mutation kind/);
    applyMessage(tree, snapshot(1, [entry(PLAIN_VALUE, 2, plainValue('one'), {updatedSeq: 1, valueVersion: 1})]));
    assert.deepEqual([tree.seq, tree.plainValues.get(2).length], [1, 1]);
});

test('written reads a clone as a create and passes over a delete', () => {
    const response = event(9, [remove(PLAIN_VALUE, 2), clone(PLAIN_VALUE, 3, 2, plainValue('one'), {valueVersion: 1})], 4);
    assert.deepEqual(written(response, PLAIN_VALUE), {id: 3, seq: 9, time: 9000, actor: 4, created: true,
        entity: plainValue('one'), meta: {valueVersion: 1}});
    assert.equal(written(event(9, [remove(PLAIN_VALUE, 2)]), PLAIN_VALUE), undefined);
});

test('an ACME attempt is kept by id with the envelope of its last write, and leaves on its delete', () => {
    const tree = createTree();
    const attempt = state => ({id: 4, hostname: 'app.test', attempt: 1, method: 1, initiator: 2, answeringNodes: [2], state});
    assert.deepEqual([...applyMessage(tree, message([event(3, [create(ACME_ISSUANCE_ATTEMPT, 4, attempt(1))])]))], ['acmeAttempts']);
    applyMessage(tree, message([event(5, [update(ACME_ISSUANCE_ATTEMPT, 4, attempt(5))])]));
    assert.deepEqual(tree.acmeAttempts.get(4), {attemptId: 4, seq: 5, eventTime: 5000, value: attempt(5)});
    const reconnected = createTree();
    applyMessage(reconnected, snapshot(9, [entry(ACME_ISSUANCE_ATTEMPT, 4, attempt(5), {updatedSeq: 5})]));
    assert.deepEqual(reconnected.acmeAttempts.get(4), tree.acmeAttempts.get(4));
    applyMessage(tree, message([event(6, [remove(ACME_ISSUANCE_ATTEMPT, 4)])]));
    assert.equal(tree.acmeAttempts.size, 0);
});
