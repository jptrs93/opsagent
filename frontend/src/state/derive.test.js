import assert from 'node:assert/strict';
import test from 'node:test';
import {createTree, applyMessage} from './tree.js';
import {deriveDeploymentRows} from './deploymentMerge.js';
import {deriveEnrollments, plainValueViewModel, authzGrantViewModel, machinesS, nodeAccessPoliciesS, nodesS, nodeViewModel, publishDerived, spaceDomainPoliciesS} from './derive.js';

import {frame, put} from './frames.js';

const DEPLOYMENT = 1, INSTANCE = 2, NODE = 3, INSTANCE_STATUS = 16, NODE_STATUS = 17, SPACE_DOMAIN_POLICY = 22, NODE_ACCESS_POLICY = 23;
const deployment = version => ({id: 7, spec: {workload: {value: {container: {version: `sha-${version}`}}}}});
const instance = (id, version = 1, state = 0, ordinal = 0) => ({id, deployment: {deploymentId: 7, version}, state, instanceOrdinal: ordinal});
const fold = (changes, blockSeq = 1) => {
    const tree = createTree();
    applyMessage(tree, frame(blockSeq, changes));
    return tree;
};
const rows = (versions, instances = [], statuses = []) => deriveDeploymentRows(fold([
    ...versions.map(v => put(DEPLOYMENT, 7, deployment(v), {blockSeq: v}, {version: v})),
    ...instances.map(i => put(INSTANCE, i.id, i, {}, {deployment: 7})),
    ...statuses.map(s => put(INSTANCE_STATUS, s.instanceId, s, {}, {deployment: 7})),
]));

test('stopped desired deployment remains without assignments', () => {
    const [row] = rows([2]);
    assert.equal(row.config.meta.version, 2);
    assert.deepEqual(row.instances, []);
    assert.equal(row.instance, undefined);
});

test('latest desired config and every live pinned config retain distinct versions', () => {
    const [row] = rows([1, 2, 3], [instance(11, 2), instance(10, 1), instance(12, 3, 2)]);
    assert.equal(row.config.meta.version, 3);
    assert.deepEqual(row.instances.map(s => s.instance.id), [10, 11]);
    assert.deepEqual(row.instances.map(s => s.config.meta.version), [1, 2]);
    assert.equal(row.instance.id, 11);
    assert.equal(row.pinnedConfig.meta.version, 2);
});

test('each ordinal selects live instances or its newest finalized incarnation', () => {
    const [row] = rows([1], [instance(10, 1, 2), instance(11, 1, 2), instance(12, 1, 2, 1), instance(13, 1, 0, 1)]);
    assert.deepEqual(row.instances.map(s => s.instance.id), [11, 13]);
});

test('the running version of a runner is the workload version its instance pins', () => {
    const status = id => ({instanceId: id, updatedAt: new Date(10), runner: {status: 2}});
    const [row] = rows([1, 2], [instance(10, 1), instance(11, 2)], [status(10), status(11)]);
    assert.equal(row.instances[0].status.runner.runningVersion, 'sha-1');
    assert.equal(row.instances[1].status.runner.runningVersion, 'sha-2');
    assert.equal(row.status.runner.runningVersion, 'sha-2');
    const [unpinned] = rows([2], [instance(10, 1)], [status(10)]);
    assert.equal(unpinned.instances[0].status.runner.runningVersion, undefined, 'a runner whose pinned version is not held has no version');
    const [preparing] = rows([1], [instance(10, 1)], [{instanceId: 10, updatedAt: new Date(10), preparer: {inputs: 1}}]);
    assert.equal(preparing.instances[0].status.runner, undefined, 'a status with no runner is left as it is');
});

test('enrollments derive pending members without changing their membership status', () => {
    const tree = createTree();
    const v4 = {value: {ipv4: {octets: Uint8Array.from([10, 0, 0, 2])}}};
    applyMessage(tree, frame(4, [
        put(NODE, 2, {status: 4}, {blockSeq: 2}), put(NODE, 3, {status: 1, enrollmentRequestedAt: new Date(124)}, {blockSeq: 2}),
        put(NODE, 1, {status: 4, enrollmentRequestedAt: new Date(123), reported: {identifier: 'member', underlayAddress: v4}}, {blockSeq: 4}),
        put(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(10), isConnected: true}),
    ]));
    const result = deriveEnrollments(tree);
    assert.deepEqual(result.map(r => r.id), [3, 1]);
    assert.equal(result[1].blockSeq, 4, 'accept carries the block of the node row the operator reviewed');
    assert.equal(result[1].isConnected, true);
    assert.equal(result[1].underlayAddress, '10.0.0.2');
    assert.equal(result[1].createdAt.getTime(), 123);
    assert.equal(tree.nodes.get(1).value.status, 4);
});

test('evicted nodes are neither members nor pending enrollments', () => {
    const tree = createTree();
    applyMessage(tree, frame(2, [
        put(NODE, 1, {status: 4, reported: {identifier: 'member'}}, {blockSeq: 1, time: 100}), put(NODE, 3, {status: 6, reported: {identifier: 'draining'}}, {blockSeq: 1, time: 100}),
        put(NODE, 2, {status: 8, reported: {identifier: 'gone'}}, {blockSeq: 2, time: 500}),
    ]));
    assert.deepEqual(deriveEnrollments(tree).map(r => r.id), []);
    const gone = nodeViewModel(tree.nodes.get(2));
    assert.equal(gone.evicted, true);
    assert.equal(gone.draining, false);
    assert.equal(gone.eventTime, 500);
    assert.equal(gone.blockSeq, 2);
    assert.equal(nodeViewModel(tree.nodes.get(3)).draining, true);
    assert.equal(nodeViewModel(tree.nodes.get(1)).evicted, false);
});

test('node views render reported addresses in their text form', () => {
    const tree = createTree();
    const v4 = {value: {ipv4: {octets: Uint8Array.from([10, 7, 20, 100])}}};
    const v6 = {value: {ipv6: {octets: Uint8Array.from([0xfd, 0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])}}};
    applyMessage(tree, frame(1, [put(NODE, 1, {status: 4, operator: {enrolledTime: new Date(50)}, reported: {identifier: 'n', underlayAddress: v6, hostAddresses: [v4, v6]}}, {blockSeq: 1})]));
    const node = nodeViewModel(tree.nodes.get(1));
    assert.deepEqual(node.addresses, ['fd12::1']);
    assert.deepEqual(node.hostAddresses, ['10.7.20.100', 'fd12::1']);
    assert.equal(node.hostAddressesUnknown, false);
    assert.equal(node.enrolledAt.getTime(), 50);
    applyMessage(tree, frame(2, [put(NODE, 2, {status: 4, operator: {}, reported: {identifier: 'm', hostAddresses: [], hostAddressesUnknown: true}}, {blockSeq: 2})]));
    assert.equal(nodeViewModel(tree.nodes.get(2)).hostAddressesUnknown, true);
});

// A value is one entry for each version. The newest carries the last write
// of the value, which a rename or a move within the space makes without a
// new version.
test('a renamed value keeps the versions that can be pinned under its new key', () => {
    const history = [
        {plainValueId: 1, blockSeq: 10, eventTime: 100, author: {user: 3, agent: false}, valueVersion: 1, value: {fs: {key: 'new'}, spaceId: 1, value: 'a'}},
        {plainValueId: 1, blockSeq: 12, eventTime: 300, author: {user: 4, agent: false}, valueVersion: 2, value: {fs: {key: 'new'}, spaceId: 1, value: 'b'}},
    ];
    const model = plainValueViewModel(history);
    assert.equal(model.key, 'new');
    assert.equal(model.name, 'new');
    assert.equal(model.spaceId, 1);
    assert.equal(model.version, 2);
    assert.equal(model.blockSeq, 12);
    assert.deepEqual(model.valueVersions.map(v => v.version), [2, 1]);
    assert.deepEqual(model.valueVersions.map(v => v.value), ['b', 'a']);
    assert.deepEqual(model.valueVersions.map(v => v.createdAt.getTime()), [300, 100]);
});

test('grant view preserves users, bindings, attribution and the block an update expects', () => {
    const value = {id: 10, name: 'ops', disabled: true, users: {allUsersExcluding: {values: [7]}}, grant: {value: {template: {templateId: 2, args: [{argumentId: 1, values: {value: {spaces: {values: [3]}}}}]}}}};
    const author = {user: 4, agent: false};
    assert.deepEqual(authzGrantViewModel({authzGrantId: 10, blockSeq: 9, author, createdTime: 123, value}), {
        ...value, id: 10, blockSeq: 9, author, createdAt: 123,
    });
});

test('space domain policies derive in id order with the block an update expects', () => {
    const policy = (id, name, disabled = false) => ({id, name, disabled});
    const tree = createTree();
    const changed = applyMessage(tree, frame(6, [
        put(SPACE_DOMAIN_POLICY, 2, policy(2, 'prod-only', true), {blockSeq: 6}), put(SPACE_DOMAIN_POLICY, 1, policy(1, 'default_ingress_domains'), {blockSeq: 5}),
    ]));
    publishDerived(tree, changed);
    assert.deepEqual(spaceDomainPoliciesS.val.map(p => [p.id, p.blockSeq, p.name, p.disabled]), [[1, 5, 'default_ingress_domains', false], [2, 6, 'prod-only', true]]);
});

test('node access policies derive in id order with the block an update expects', () => {
    const policy = (id, name, builtin = 0) => ({id, name, disabled: false, builtin, nodes: {allNodesExcluding: {values: []}}});
    const tree = createTree();
    const changed = applyMessage(tree, frame(5, [
        put(NODE_ACCESS_POLICY, 3, policy(3, 'edge is prod only'), {blockSeq: 5}), put(NODE_ACCESS_POLICY, 2, policy(2, 'all_spaces_everywhere', 2), {blockSeq: 5}),
    ]));
    publishDerived(tree, changed);
    assert.deepEqual(nodeAccessPoliciesS.val.map(p => [p.id, p.blockSeq, p.name, p.builtin]), [[2, 5, 'all_spaces_everywhere', 2], [3, 5, 'edge is prod only', 0]]);
});

test('the spaces a node may run come from the node access sidecar, not the node', () => {
    const tree = createTree();
    const node = identifier => ({status: 4, operator: {name: identifier}, reported: {identifier}});
    let changed = applyMessage(tree, frame(1, [put(NODE, 1, node('a'), {blockSeq: 1}), put(NODE, 2, node('b'), {blockSeq: 1})],
        {nodeAccess: {items: [{nodeId: 1, runDeploymentSpaces: [1, 2]}, {nodeId: 2, runDeploymentSpaces: [2]}]}}));
    publishDerived(tree, changed);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);
    assert.deepEqual(machinesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);

    changed = applyMessage(tree, {nodeAccess: {items: [{nodeId: 1, runDeploymentSpaces: [1]}]}});
    publishDerived(tree, changed);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1], []]);
});
