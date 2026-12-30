import assert from 'node:assert/strict';
import test from 'node:test';
import {authorOf, deploymentRecordOf, descriptorKey, entityOf, readLeaf, written} from './tree.js';
import {applyMessage, createTree, resetTree, CORE, REPORTED, blockMeta, counts, frame, gone, goneElement, gonePath, idLeaf, metadataOf, put, receipt, status} from './frames.js';

import {SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT, DEPLOYMENT, INSTANCE, NODE, SECRET, PLAIN_VALUE, ASSET, NETWORK_POLICY, SPACE, USER, VAULT_DIRECTORY, CLUSTER_GRANT_TEMPLATE, CLUSTER_GRANT, SYSTEM_CONFIG, INSTANCE_STATUS, NODE_OBSERVED_STATUS, AGENT_SESSION, USER_SESSION, DOMAIN_ALLOCATION, NODE_ACCESS_POLICY, ACME_ISSUANCE_ATTEMPT, USER_INVITE, USER_RECOVERY, NODE_INVITE, AGENT_SESSION_INVITE} from './tree.js';

const deployment = (name = 'api') => ({id: 7, name, spaceId: 1});
const instance = (id, version = 1, state = 0, instanceOrdinal = 0, deploymentId = 7) => ({id, deployment: {deploymentId, version}, state, instanceOrdinal});
const plainValue = value => ({id: 2, spaceId: 1, value});
const version = (v, write = {}, id = 7, name) => put(DEPLOYMENT, id, deployment(name), write, {version: v});
const deleted = (v, write = {}, id = 7) => put(DEPLOYMENT, id, undefined, write, {version: v});
const inst = (id, write, ...rest) => put(INSTANCE, id, instance(id, ...rest), write, {deployment: rest[3] || 7});
const value = (v, text, write = {}, id = 2) => put(PLAIN_VALUE, id, {...plainValue(text), id}, write, {version: v});
const by = (user, agent = false) => ({user, agent});
const open = (tree, message) => applyMessage(tree, message, true);

test('a frame folds every collection it names and advances the block', () => {
    const tree = createTree();
    const changed = applyMessage(tree, frame(5, [version(1, {blockSeq: 5, author: 9}), value(1, 'one', {blockSeq: 5, author: 9})]));
    assert.equal(tree.blockSeq, 5);
    assert.deepEqual([...changed], ['deployments', 'plainValues']);
    assert.deepEqual(tree.plainValues.get(2).map(e => [e.plainValueId, e.blockSeq, e.author, e.valueVersion, e.value.value]), [[2, 5, by(9), 1, 'one']]);
    assert.deepEqual(tree.deployments.get(7).get(1).meta, {createdTime: 0, updatedTime: 5000, blockSeq: 5, author: by(9), version: 1, deleted: false});
    applyMessage(tree, frame(6, [value(2, 'two', {blockSeq: 6})]));
    assert.deepEqual(tree.plainValues.get(2).map(e => e.valueVersion), [1, 2]);
    assert.equal(tree.blockSeq, 6);
});

test('the tree holds every entity whole with the version and the block of its last write', () => {
    const tree = createTree();
    applyMessage(tree, frame(5, [
        put(SPACE, 3, {id: 3, name: 'a'}, {blockSeq: 5, written: 2}),
        value(2, 'two', {blockSeq: 5, written: 3}), value(1, 'one', {blockSeq: 4}),
        version(1, {blockSeq: 3}), deleted(2, {blockSeq: 5}),
    ]));
    assert.deepEqual(entityOf(tree, SPACE, 3), {entity: {id: 3, name: 'a'}, version: 2, blockSeq: 5, at: 0});
    const held = entityOf(tree, PLAIN_VALUE, 2);
    assert.deepEqual([held.entity.value, held.version, held.blockSeq, held.at], ['two', 3, 5, 2]);
    assert.deepEqual(entityOf(tree, DEPLOYMENT, 7), {entity: undefined, version: 2, blockSeq: 5, at: 2});
    applyMessage(tree, frame(6, [gone(PLAIN_VALUE, 2, {version: 1}), gone(SPACE, 3)]));
    assert.equal(entityOf(tree, PLAIN_VALUE, 2).version, 3);
    assert.equal(entityOf(tree, SPACE, 3), undefined);
    open(tree, frame(7, []));
    assert.equal(entityOf(tree, PLAIN_VALUE, 2), undefined);
});

test('a snapshot replaces the tree with every held version, value version, delete, and document', () => {
    const tree = createTree();
    applyMessage(tree, frame(3, [put(SPACE, 9, {id: 9, name: 'stale'})]));
    const changed = open(tree, frame(50, [
        version(1, {blockSeq: 10, author: 2, createdTime: 1000}, 7, 'v1'),
        version(3, {blockSeq: 12, author: 2, createdTime: 1000}, 7, 'v3'),
        version(2, {blockSeq: 15, createdTime: 2000}, 8, 'gone'),
        deleted(3, {blockSeq: 20, author: 3, createdTime: 2000}, 8),
        inst(10, {blockSeq: 11}, 1),
        inst(11, {blockSeq: 19}, 2, 0, 0, 8),
        value(1, 'one', {blockSeq: 5, author: 9, createdTime: 5000}),
        value(2, 'two', {blockSeq: 6, author: 9, createdTime: 5000}),
        put(USER_SESSION, 3, {id: 3, sessionId: 'u1'}, {blockSeq: 7, author: 1, createdTime: 7000}, {user: 4}),
    ]));
    assert.equal(changed.has('spaces'), true, 'a snapshot reports every collection as changed');
    assert.equal(tree.spaces.size, 0);
    assert.equal(tree.blockSeq, 50);
    const versions = tree.deployments.get(7);
    assert.deepEqual([...versions.keys()], [1, 3]);
    const v3 = versions.get(3);
    assert.deepEqual([v3.meta.version, v3.meta.createdTime, v3.meta.blockSeq, v3.meta.updatedTime, v3.meta.author, v3.meta.deleted, v3.deployment.name], [3, 1000, 12, 12000, by(2), false, 'v3']);
    const removed = tree.deployments.get(8);
    assert.deepEqual([...removed.keys()], [2, 3]);
    assert.equal(removed.get(2).meta.deleted, false, 'a version a deleted deployment still holds is a version like any other');
    assert.deepEqual([removed.get(3).meta.deleted, removed.get(3).meta.blockSeq, removed.get(3).meta.author, removed.get(3).deployment.name], [true, 20, by(3), 'gone']);
    assert.deepEqual(tree.plainValues.get(2).map(e => [e.valueVersion, e.blockSeq, e.eventTime, e.author, e.value.value]), [[1, 5, 5000, by(9), 'one'], [2, 6, 6000, by(9), 'two']]);
    assert.deepEqual([tree.userSessions.get(3).sessionId, tree.userSessions.get(3).createdAt, tree.userSessions.get(3).author], ['u1', new Date(7000), by(1)]);
    assert.deepEqual([...tree.instances.keys()], [10, 11]);
});

test('the version that deletes a deployment reads as the last document, in any order of arrival', () => {
    const tree = createTree();
    applyMessage(tree, frame(4, [deleted(2, {blockSeq: 4, author: 3}), version(1, {blockSeq: 2})]));
    const versions = tree.deployments.get(7);
    assert.deepEqual([versions.get(2).meta.deleted, versions.get(2).meta.version, versions.get(2).deployment.name], [true, 2, 'api']);
    assert.deepEqual(deploymentRecordOf({metadata: metadataOf({blockSeq: 4, version: 2})}, deployment('last')),
        {deployment: deployment('last'), meta: {createdTime: 0, updatedTime: 4000, blockSeq: 4, author: by(0), version: 2, deleted: true}});
});

test('a removed path takes every entity under it', () => {
    const tree = createTree();
    applyMessage(tree, frame(1, [
        version(1, {blockSeq: 1}), version(2, {blockSeq: 1}), idLeaf(DEPLOYMENT, 7), inst(10, {blockSeq: 1}),
        value(1, 'one', {blockSeq: 1}), value(2, 'two', {blockSeq: 1}), value(1, 'other', {blockSeq: 1}, 3),
        put(SECRET, 4, {id: 4, spaceId: 1}, {blockSeq: 1}),
        put(SECRET_PLACEMENT, 4, {secretId: 4, spaceId: 1, key: 's'}, {blockSeq: 1, written: 1}),
        put(INSTANCE_STATUS, 10, {instanceId: 10, updatedAt: new Date(5), runner: {status: 2}}, {}, {deployment: 7}),
    ]));
    assert.deepEqual([...applyMessage(tree, frame(2, [gone(DEPLOYMENT, 7, {version: 1}), gone(PLAIN_VALUE, 2, {version: 1})]))], ['deployments', 'plainValues']);
    assert.deepEqual([...tree.deployments.get(7).keys()], [2]);
    assert.deepEqual(tree.plainValues.get(2).map(e => e.valueVersion), [2]);

    applyMessage(tree, frame(3, [goneElement(DEPLOYMENT, 7)]));
    assert.equal(tree.deployments.size, 0, 'the element of a deployment holds its versions');
    assert.equal(tree.instances.size, 0, 'and its instances');
    assert.equal(tree.instanceStatuses.size, 1, 'a status is in the reported tree and leaves with its own path');
    applyMessage(tree, frame(4, [gonePath(REPORTED, [1, 1])]));
    assert.equal(tree.instanceStatuses.size, 0);

    applyMessage(tree, frame(5, [gonePath(CORE, [2, 1, 4])]));
    assert.equal(tree.plainValues.size, 0, 'the list of a kind in a space holds every value of it');
    assert.equal(tree.secrets.size, 1);
    applyMessage(tree, frame(6, [gonePath(CORE, [2, 1])]));
    assert.equal(tree.secrets.size, 0, 'a space holds everything in it');
    assert.equal(tree.secretPlacements.size, 0);
    assert.equal(applyMessage(tree, frame(7, [gonePath(CORE, [2, 9]), gone(NODE, 4)])).size, 0, 'a removed path nothing is held under changes nothing');
    assert.equal(tree.blockSeq, 7);
});

test('a placement advances independently and preserves every content version and author', () => {
    const tree = createTree();
    const place = (key, version) => put(PLAIN_VALUE_PLACEMENT, 2, {plainValueId: 2, spaceId: 1, key}, {blockSeq: version, written: version, author: 5});
    applyMessage(tree, frame(2, [value(2, 'two', {blockSeq: 2}), value(1, 'one', {blockSeq: 1}), place('old', 1)]));
    const before = tree.plainValues.get(2);
    applyMessage(tree, frame(3, [place('renamed', 2)]));
    assert.equal(tree.plainValues.get(2), before);
    assert.equal(tree.plainValuePlacements.get(2).key, 'renamed');
    assert.deepEqual(tree.plainValues.get(2).map(e => [e.valueVersion, e.blockSeq, e.author, e.value.value]), [[1, 1, by(0), 'one'], [2, 2, by(0), 'two']]);
    assert.equal(entityOf(tree, PLAIN_VALUE_PLACEMENT, 2).version, 2);
});

test('placement leaves take the resource ID from their parent path', () => {
    const system = put(SECRET_PLACEMENT, 20, {secretId: 20, key: 'backup'}, {written: 2}, {space: 0});
    const asset = put(ASSET_PLACEMENT, 29, {assetId: 29, key: 'config', spaceId: 7}, {written: 3}, {space: 7});
    assert.deepEqual(system.path, [1, 15, 20, 3]);
    assert.deepEqual(asset.path, [2, 7, 6, 29, 3]);
    assert.equal(written(receipt(6, [system]), SECRET_PLACEMENT).id, 20);
    assert.equal(written(receipt(7, [asset]), ASSET_PLACEMENT).id, 29);
});

test('observed statuses are the leaf as it is, and one with nothing observed clears the entry', () => {
    const tree = createTree();
    const status = (updatedAt, extra) => put(INSTANCE_STATUS, 11, {instanceId: 11, updatedAt: new Date(updatedAt), ...extra}, {}, {deployment: 7});
    const node = (updatedAt, extra) => put(NODE_OBSERVED_STATUS, 1, {nodeId: 1, updatedAt: new Date(updatedAt), ...extra});
    applyMessage(tree, frame(7, [status(10, {runner: {status: 2}}), node(10, {isConnected: true})]));
    assert.equal(tree.instanceStatuses.get(11).runner.status, 2);
    assert.equal(tree.nodeObservedStatuses.get(1).isConnected, true);
    applyMessage(tree, frame(8, [status(20, {preparer: {}, runner: {}}), node(20, {isConnected: false})]));
    assert.equal(tree.instanceStatuses.size, 0);
    assert.equal(tree.nodeObservedStatuses.size, 0);
    applyMessage(tree, frame(9, [node(21, {isConnected: true})]));
    assert.equal(tree.nodeObservedStatuses.get(1).isConnected, true);
    applyMessage(tree, frame(10, [gone(NODE_OBSERVED_STATUS, 1)]));
    assert.equal(tree.nodeObservedStatuses.size, 0);
});

test('a status is a version: the next one replaces it, and the descriptor of the versions is kept', () => {
    const tree = createTree();
    const where = version => ({space: 3, deployment: 7, version});
    const running = restarts => ({instanceId: 11, updatedAt: new Date(restarts), runner: {status: 2, numberOfRestarts: restarts}});
    const counts = () => [tree.descriptors.get(descriptorKey(REPORTED, [1, 3, 2, 7, 2, 11, 2])), tree.descriptors.get(descriptorKey(REPORTED, [2, 1, 2]))];
    assert.deepEqual([...applyMessage(tree, frame(7, [
        ...status(INSTANCE_STATUS, 11, running(1), where(4)), ...status(NODE_OBSERVED_STATUS, 1, {nodeId: 1, isConnected: true}, {version: 2}),
    ]))].sort(), ['descriptors', 'instanceStatuses', 'nodeObservedStatuses']);
    assert.deepEqual(counts(), [4, 2]);
    assert.equal(entityOf(tree, INSTANCE_STATUS, 11).version, 4);

    const [, described, next] = status(INSTANCE_STATUS, 11, running(2), where(5));
    applyMessage(tree, frame(8, [described, gone(INSTANCE_STATUS, 11, where(4)), next]));
    assert.deepEqual([tree.instanceStatuses.get(11).runner.numberOfRestarts, counts()[0]], [2, 5]);
    applyMessage(tree, frame(9, [put(INSTANCE_STATUS, 11, running(3), {}, where(6)), gone(INSTANCE_STATUS, 11, where(5))]));
    assert.equal(tree.instanceStatuses.get(11).runner.numberOfRestarts, 3, 'the removal of the version before leaves the latest');

    applyMessage(tree, frame(10, [gonePath(REPORTED, [1, 3, 2, 7, 2, 11]), gonePath(REPORTED, [2, 1])]));
    assert.deepEqual([tree.instanceStatuses.size, tree.nodeObservedStatuses.size, tree.descriptors.size], [0, 0, 0], 'the element of the statuses holds its versions and its descriptor');
});

test('sidecars update without advancing the block and survive a snapshot', () => {
    const tree = createTree();
    applyMessage(tree, frame(8, [put(SPACE, 1, {id: 1, name: 'global'})]));
    const status = {assetPending: 2};
    assert.deepEqual([...applyMessage(tree, {backupStatus: status})], ['backupStatus']);
    assert.equal(tree.backupStatus, status);
    assert.equal(tree.blockSeq, 8);
    open(tree, frame(12, [put(SPACE, 2, {id: 2, name: 'other'}, {blockSeq: 12})]));
    assert.equal(tree.backupStatus, status);
    assert.deepEqual([...tree.spaces.keys()], [2]);
    assert.equal(tree.blockSeq, 12);
    resetTree(tree, {preserveSidecars: false});
    assert.equal(tree.backupStatus, undefined);
});

test('a snapshot replaces every collection even when its block goes backwards', () => {
    const tree = createTree();
    applyMessage(tree, frame(9, [version(1), put(SPACE, 0, {id: 0, name: 'system'}), put(CLUSTER_GRANT, 1, {id: 1}), put(NODE, 1, {id: 1}), put(NODE_OBSERVED_STATUS, 1, {nodeId: 1, updatedAt: new Date(5), isConnected: true})]));
    open(tree, frame(2, [put(SPACE, 1, {id: 1, name: 'global'}, {blockSeq: 2})]));
    assert.equal(tree.deployments.size, 0);
    assert.equal(tree.nodeObservedStatuses.size, 0);
    assert.deepEqual([...tree.spaces.keys()], [1]);
    assert.equal(tree.clusterGrants.size, 0);
    assert.equal(tree.blockSeq, 2);
    applyMessage(tree, frame(3, [gone(NODE, 1)]));
    assert.equal(tree.nodes.size, 0, 'what a snapshot dropped is not held to be removed again');
});

test('removals take documents, policies and values', () => {
    const tree = createTree();
    applyMessage(tree, frame(1, [put(SECRET, 2, {id: 2}), put(NETWORK_POLICY, 3, {action: 1}), put(DOMAIN_ALLOCATION, 5, {id: 5, name: 'p'}), put(SPACE, 4, {id: 4}), put(NODE, 1, {id: 1}), put(VAULT_DIRECTORY, 6, {id: 6}), put(USER, 8, {id: 8})]));
    applyMessage(tree, frame(2, [goneElement(SECRET, 2), gone(NETWORK_POLICY, 3), gone(DOMAIN_ALLOCATION, 5), gone(SPACE, 4), gone(NODE, 1), gone(VAULT_DIRECTORY, 6), gone(USER, 8)]));
    assert.equal(tree.secrets.size + tree.networkPolicies.size + tree.domainAllocations.size + tree.spaces.size + tree.nodes.size + tree.vaultDirectories.size + tree.users.size, 0);
});

test('policies keep the latest entity under the block of its last write', () => {
    const tree = createTree();
    const policy = disabled => ({id: 5, name: 'prod-only', disabled});
    assert.deepEqual([...applyMessage(tree, frame(4, [put(DOMAIN_ALLOCATION, 5, policy(false), {blockSeq: 4}), put(NODE_ACCESS_POLICY, 5, policy(false), {blockSeq: 4})]))], ['domainAllocations', 'nodeAccessPolicies']);
    applyMessage(tree, frame(6, [put(DOMAIN_ALLOCATION, 5, policy(true), {blockSeq: 6}), put(NODE_ACCESS_POLICY, 5, policy(true), {blockSeq: 6})]));
    assert.deepEqual([tree.domainAllocations.get(5).domainAllocationId, tree.domainAllocations.get(5).blockSeq, tree.domainAllocations.get(5).value.disabled], [5, 6, true]);
    assert.deepEqual([tree.nodeAccessPolicies.get(5).nodeAccessPolicyId, tree.nodeAccessPolicies.get(5).blockSeq, tree.nodeAccessPolicies.get(5).value.name], [5, 6, 'prod-only']);
    const reconnected = createTree();
    open(reconnected, frame(9, [put(DOMAIN_ALLOCATION, 5, policy(true), {blockSeq: 6}), put(NODE_ACCESS_POLICY, 5, policy(true), {blockSeq: 6})]));
    assert.deepEqual(reconnected.domainAllocations, tree.domainAllocations);
    assert.deepEqual(reconnected.nodeAccessPolicies, tree.nodeAccessPolicies);
});

test('the node access sidecar replaces the held one and survives a snapshot', () => {
    const tree = createTree();
    const first = {items: [{nodeId: 1, runDeploymentSpaces: [1, 2]}]};
    assert.deepEqual([...applyMessage(tree, {nodeAccess: first})], ['nodeAccess']);
    assert.equal(tree.nodeAccess, first);
    open(tree, frame(3, []));
    assert.equal(tree.nodeAccess, first);
    const next = {items: [{nodeId: 1, runDeploymentSpaces: [1]}]};
    const changed = open(tree, frame(4, [], {nodeAccess: next}));
    assert.equal(tree.nodeAccess, next);
    assert.equal(changed.has('nodeAccess'), true);
});

test('leaves the browser folds nothing from are skipped, and a descriptor is kept as its count', () => {
    const tree = createTree();
    const leaf = (path, value) => ({tree: CORE, path, removed: false, leaf: ({value})});
    const changed = applyMessage(tree, frame(3, [
        idLeaf(DEPLOYMENT, 7), leaf([1, 9, 5, 1], {hostname: 'app.test'}),
        leaf([1, 8, 1], {nixStoreReset: {metadata: metadataOf({blockSeq: 3}), nixStoreReset: {id: 1}}}),
    ]));
    assert.equal(changed.size, 0);
    assert.equal(tree.blockSeq, 3);
    assert.deepEqual([...applyMessage(tree, frame(4, [leaf([2, 1, 2, 7, 2], {list: {count: 4}}), leaf([2, 1, 2, 7, 3], {list: {count: 9}})]))], ['descriptors']);
    assert.deepEqual([tree.descriptors.get(descriptorKey(CORE, [2, 1, 2, 7, 2])), tree.descriptors.get(descriptorKey(CORE, [2, 1, 2, 7, 3]))], [4, 9]);
    assert.deepEqual([...applyMessage(tree, frame(5, [gonePath(CORE, [2, 1, 2, 7])]))], ['descriptors']);
    assert.equal(tree.descriptors.size, 0);
});

test('a count leaf is kept by entity type, with the head of the log and the last block that wrote each type', () => {
    const tree = createTree();
    const changed = applyMessage(tree, frame(9, [
        counts(CORE, DEPLOYMENT, {total: 3, reconciling: 2, deleted: 1, versionsTotal: 12, versionsReconciling: 3, versionsDeleted: 4}),
        counts(REPORTED, NODE_OBSERVED_STATUS, {total: 42, latest: 2}),
        version(2, {blockSeq: 6}), ...status(NODE_OBSERVED_STATUS, 1, {isConnected: true}, {version: 21}),
    ]), true);
    assert.deepEqual([...changed].filter(name => name === 'counts'), ['counts']);
    assert.deepEqual(tree.counts.get(DEPLOYMENT), {tree: CORE, total: 3, reconciling: 2, deleted: 1, pruned: 0, versionsTotal: 12, versionsReconciling: 3, versionsDeleted: 4, versionsPruned: 0});
    assert.deepEqual(tree.counts.get(NODE_OBSERVED_STATUS), {tree: REPORTED, total: 42, latest: 2, pruned: 0});
    assert.deepEqual(tree.head, {blockSeq: 9, time: 9000, writeSeq: 9, logBytes: 0});
    assert.deepEqual([tree.wrote.get(DEPLOYMENT), tree.wrote.get(NODE_OBSERVED_STATUS) || 0], [6, 0], 'the first frame states what is held: the block of a leaf is the block of its metadata');

    assert.deepEqual([...applyMessage(tree, {blockSeq: 10, block: {block: blockMeta(10, {time: 10_500, writeSeq: 12}), logSizeBytes: 52_000, core: {changes: []}, reported: {changes: [
        ...status(NODE_OBSERVED_STATUS, 1, {isConnected: false}, {version: 22}).slice(1).map(({tree: _, ...change}) => change),
        (({tree: _, ...change}) => change)(counts(REPORTED, NODE_OBSERVED_STATUS, {total: 43, latest: 2})),
    ]}}})].sort(), ['counts', 'descriptors', 'nodeObservedStatuses']);
    assert.deepEqual(tree.head, {blockSeq: 10, time: 10_500, writeSeq: 12, logBytes: 52_000}, 'a cluster admin is sent the size of the log in each block frame');
    assert.deepEqual([tree.wrote.get(DEPLOYMENT), tree.wrote.get(NODE_OBSERVED_STATUS)], [6, 10]);
    assert.equal(tree.counts.get(NODE_OBSERVED_STATUS).total, 43);

    assert.deepEqual([...applyMessage(tree, {blockSeq: 11, block: {block: blockMeta(11, {writeSeq: 14}), logSizeBytes: 52_400, core: {changes: []}}})], [], 'a block frame with no change moves the head alone');
    assert.deepEqual(tree.head, {blockSeq: 11, time: 11_000, writeSeq: 14, logBytes: 52_400}, 'the seal gives the final write sequence even when the viewer sees no changes');

    applyMessage(tree, frame(12, [gonePath(CORE, [5]), gonePath(REPORTED, [4])]));
    assert.equal(tree.counts.size, 0, 'a viewer who is no longer a cluster admin loses the counts');
    applyMessage(tree, frame(13, [version(2, {blockSeq: 6})]), true);
    assert.deepEqual([tree.counts.size, tree.wrote.size, tree.head.blockSeq], [0, 1, 13], 'the first frame of a connection replaces what was held');
});

test('sessions and system config are latest-only documents', () => {
    const tree = createTree();
    applyMessage(tree, frame(10, [put(AGENT_SESSION, 1, {id: 1, sessionId: 'mine', status: 1}, {blockSeq: 10}, {user: 4}), put(USER_SESSION, 2, {id: 2, sessionId: 'u1'}, {blockSeq: 10}, {user: 4}), put(SYSTEM_CONFIG, 1, {id: 1}, {blockSeq: 10})]));
    applyMessage(tree, frame(11, [put(AGENT_SESSION, 1, {id: 1, sessionId: 'mine', status: 2}, {blockSeq: 11}, {user: 4}), put(USER_SESSION, 3, {id: 3, sessionId: 'u2'}, {blockSeq: 11}, {user: 5}), put(SYSTEM_CONFIG, 1, {id: 1}, {blockSeq: 11})]));
    assert.equal(tree.agentSessions.get(1).status, 2);
    assert.deepEqual(tree.agentSessions.get(1).updatedAt, new Date(11000));
    assert.deepEqual([...tree.userSessions.keys()], [2, 3]);
    assert.deepEqual([tree.systemConfig.blockSeq, tree.systemConfig.id], [11, 1]);
    applyMessage(tree, frame(12, [gonePath(CORE, [4, 4])]));
    assert.equal(tree.agentSessions.size, 0, 'the sessions of a user leave with the user');
    assert.deepEqual([...tree.userSessions.keys()], [3]);
});

test('heartbeats advance the block', () => {
    const tree = createTree();
    applyMessage(tree, frame(3, [put(SPACE, 1, {id: 1})]));
    assert.equal(applyMessage(tree, {blockSeq: 9, heartbeat: true}).size, 0);
    assert.equal(tree.blockSeq, 9);
});

test('grants and grant templates fold by id with the write of their leaf', () => {
    const tree = createTree();
    const grant = id => ({id, name: `g${id}`});
    applyMessage(tree, frame(1, [put(CLUSTER_GRANT, 10, grant(10), {blockSeq: 1, author: 4, createdTime: 10})]));
    applyMessage(tree, frame(2, [put(CLUSTER_GRANT, 11, grant(11), {blockSeq: 2, author: 4, createdTime: 11})]));
    assert.deepEqual([...tree.clusterGrants.keys()], [10, 11]);
    applyMessage(tree, frame(3, [gone(CLUSTER_GRANT, 10)]));
    assert.deepEqual([...tree.clusterGrants.keys()], [11]);
    const held = tree.clusterGrants.get(11);
    assert.deepEqual([held.id, held.blockSeq, held.author, held.createdAt, held.name], [11, 2, by(4), 11, 'g11']);
    const reconnected = createTree();
    open(reconnected, frame(3, [put(CLUSTER_GRANT, 11, grant(11), {blockSeq: 2, author: 4, createdTime: 11})]));
    assert.deepEqual(tree.clusterGrants, reconnected.clusterGrants);

    const changed = applyMessage(tree, frame(4, [put(CLUSTER_GRANT_TEMPLATE, 4, {id: 4, name: 'viewer'}, {blockSeq: 4, author: 2, createdTime: 100})]));
    assert.deepEqual([...changed], ['clusterGrantTemplates']);
    const template = tree.clusterGrantTemplates.get(4);
    assert.deepEqual([template.name, template.createdAt, template.author], ['viewer', new Date(100), by(2)]);
    applyMessage(tree, frame(5, [gone(CLUSTER_GRANT_TEMPLATE, 4)]));
    assert.equal(tree.clusterGrantTemplates.size, 0);
});

test('an ACME attempt is kept by id with the write of its leaf, and leaves with its hostname group', () => {
    const tree = createTree();
    const attempt = state => ({id: 4, hostname: 'app.test', attempt: 1, method: 1, initiator: 2, answeringNodes: [2], state});
    assert.deepEqual([...applyMessage(tree, frame(3, [put(ACME_ISSUANCE_ATTEMPT, 4, attempt(1), {blockSeq: 3}, {group: 77})]))], ['acmeAttempts']);
    applyMessage(tree, frame(5, [put(ACME_ISSUANCE_ATTEMPT, 4, attempt(5), {blockSeq: 5}, {group: 77})]));
    const held = tree.acmeAttempts.get(4);
    assert.deepEqual([held.attemptId, held.blockSeq, held.eventTime, held.value.state, held.value.hostname], [4, 5, 5000, 5, 'app.test']);
    applyMessage(tree, frame(6, [gonePath(CORE, [1, 9, 77])]));
    assert.equal(tree.acmeAttempts.size, 0);
});

test('written reads the newest version of the entity a receipt states', () => {
    const answer = receipt(9, [goneElement(PLAIN_VALUE, 2), idLeaf(PLAIN_VALUE, 2), value(1, 'one', {blockSeq: 4, author: 4, createdTime: 4000}), value(2, 'two', {blockSeq: 9, author: 4, createdTime: 4000})]);
    const got = written(answer, PLAIN_VALUE);
    assert.deepEqual([got.id, got.blockSeq, got.time, got.author, got.entity.value], [2, 9, 9000, by(4), 'two']);
    assert.deepEqual(got.meta, {createdTime: 4000, updatedTime: 9000, blockSeq: 9, author: by(4), valueVersion: 2});
    assert.equal(written(answer, DEPLOYMENT), undefined);
    assert.equal(written(undefined, PLAIN_VALUE), undefined);
    assert.equal(written(receipt(9, []), PLAIN_VALUE), undefined, 'a receipt outside what the writer sees states nothing');
    const moved = receipt(12, [goneElement(DEPLOYMENT, 8), version(1, {blockSeq: 12}, 8, 'moved')]);
    assert.deepEqual([written(moved, DEPLOYMENT).id, written(moved, DEPLOYMENT).meta.version, written(moved, DEPLOYMENT).entity.name], [8, 1, 'moved']);
    assert.equal(written(receipt(13, [version(1, {blockSeq: 2}), deleted(2, {blockSeq: 13})]), DEPLOYMENT).meta.version, 1, 'the version that deletes holds no entity to read');
    assert.equal(written(receipt(14, [put(USER, 6, {id: 6, name: 'alice'}, {blockSeq: 14})]), USER).entity.name, 'alice');
});

test('the author of a write is its user, through an agent session or not, and no user for a node', () => {
    const meta = write => readLeaf(put(SPACE, 3, {id: 3}, write)).meta;
    assert.deepEqual(meta({blockSeq: 8, author: 9, createdTime: 100}), {createdTime: 100, updatedTime: 8000, blockSeq: 8, author: {user: 9, agent: false}});
    assert.deepEqual(meta({blockSeq: 8, author: 3, agent: true}).author, {user: 3, agent: true});
    assert.deepEqual(authorOf({authorKind: 1, author: 3, session: {value: {agentSession: 5}}}), {user: 3, agent: true});
    assert.deepEqual(meta({blockSeq: 8}), {createdTime: 0, updatedTime: 8000, blockSeq: 8, author: {user: 0, agent: false}});
    assert.deepEqual(authorOf({authorKind: 7, author: 4, session: {value: {instanceSession: 12}}}), {user: 0, agent: false, spaceServiceAccount: 4});
    assert.deepEqual(authorOf({authorKind: 11, author: 4}), {user: 0, agent: false, clusterServiceAccount: 4});
    const tree = createTree();
    applyMessage(tree, frame(8, [put(NETWORK_POLICY, 3, {action: 1}, {blockSeq: 8, author: 3, agent: true})]));
    assert.deepEqual(tree.networkPolicies.get(3).author, {user: 3, agent: true});
});

test('a path names its entity by the kind of its leaf', () => {
    const at = change => { const leaf = readLeaf(change); return [leaf.type, leaf.id, leaf.version]; };
    assert.deepEqual(at(put(SYSTEM_CONFIG, 1, {id: 1})), [SYSTEM_CONFIG, 1, 0]);
    assert.deepEqual(at(put(NODE, 4, {id: 4})), [NODE, 4, 0]);
    assert.deepEqual(at(put(SPACE, 3, {id: 3})), [SPACE, 3, 0]);
    assert.deepEqual(at(put(DEPLOYMENT, 7, deployment(), {}, {space: 3, version: 5})), [DEPLOYMENT, 7, 5]);
    assert.deepEqual(at(put(DEPLOYMENT, 7, undefined, {}, {space: 3, version: 6})), [DEPLOYMENT, 7, 6]);
    assert.deepEqual(at(put(INSTANCE, 12, instance(12), {}, {space: 3, deployment: 7})), [INSTANCE, 12, 0]);
    assert.deepEqual(at(put(ASSET, 9, {id: 9}, {}, {space: 3, version: 2})), [ASSET, 9, 2]);
    assert.deepEqual(at(put(SECRET, 9, {id: 9}, {}, {version: 4})), [SECRET, 9, 4]);
    assert.deepEqual(at(put(VAULT_DIRECTORY, 5, {id: 5}, {}, {space: 3})), [VAULT_DIRECTORY, 5, 0]);
    assert.deepEqual(at(put(USER, 6, {id: 6})), [USER, 6, 0]);
    assert.deepEqual(at(put(ACME_ISSUANCE_ATTEMPT, 8, {id: 8}, {}, {group: 99})), [ACME_ISSUANCE_ATTEMPT, 8, 0]);
    assert.deepEqual(at(put(INSTANCE_STATUS, 12, {instanceId: 12}, {}, {space: 3, deployment: 7, version: 5})), [INSTANCE_STATUS, 12, 5]);
    assert.deepEqual(at(put(NODE_OBSERVED_STATUS, 4, {nodeId: 4}, {}, {version: 3})), [NODE_OBSERVED_STATUS, 4, 3]);
    assert.deepEqual(at(put(AGENT_SESSION, 2, {id: 2}, {}, {user: 6})), [AGENT_SESSION, 2, 0]);
    assert.deepEqual(at(put(USER_SESSION, 2, {id: 2}, {}, {user: 6})), [USER_SESSION, 2, 0]);
    assert.deepEqual(at(put(USER_INVITE, 3, {id: 3})), [USER_INVITE, 3, 0]);
    assert.deepEqual(at(put(USER_RECOVERY, 4, {id: 4})), [USER_RECOVERY, 4, 0]);
    assert.deepEqual(at(put(NODE_INVITE, 5, {id: 5})), [NODE_INVITE, 5, 0]);
    assert.deepEqual(at(put(AGENT_SESSION_INVITE, 8, {id: 8, userId: 6}, {}, {user: 6})), [AGENT_SESSION_INVITE, 8, 0]);
    assert.deepEqual(put(AGENT_SESSION_INVITE, 8, {id: 8, userId: 6}, {}, {user: 6}).path, [4, 6, 4, 8]);
    assert.equal(readLeaf(idLeaf(SECRET, 9)), undefined);
});

test('a rendered message preserves its state after a structured clone, with the largest key a path holds', () => {
    const attempt = {id: 4, hostname: 'app.test', attempt: 1, method: 1, initiator: 2, answeringNodes: [2], state: 1};
    const group = Number.MAX_SAFE_INTEGER;
    const message = frame(7, [
        put(ACME_ISSUANCE_ATTEMPT, 4, attempt, {blockSeq: 7}, {group}),
        version(2, {blockSeq: 6, author: 3, createdTime: 1000}),
        deleted(3, {blockSeq: 7, author: 3, createdTime: 1000}),
        value(1, 'one', {blockSeq: 5}),
    ]);
    const direct = createTree(), wired = createTree();
    applyMessage(direct, message);
    applyMessage(wired, structuredClone(message));
    assert.deepEqual(wired.acmeAttempts, direct.acmeAttempts);
    assert.deepEqual(wired.deployments, direct.deployments);
    assert.deepEqual(wired.plainValues, direct.plainValues);
    assert.equal(wired.acmeAttempts.get(4).value.hostname, 'app.test');
    assert.equal(wired.deployments.get(7).get(3).meta.deleted, true);
    applyMessage(wired, structuredClone(frame(8, [gonePath(CORE, [1, 9, group])])));
    assert.equal(wired.acmeAttempts.size, 0);
});
