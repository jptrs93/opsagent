import assert from 'node:assert/strict';
import test from 'node:test';
import {createTree, applyMessage} from './tree.js';
import {deriveDeploymentRows} from './deploymentMerge.js';
import {deriveEnrollments, plainValueViewModel, authzGrantViewModel, machinesS, nodeAccessPoliciesS, nodesS, nodeViewModel, publishDerived, spaceDomainPoliciesS} from './derive.js';

const DEPLOYMENT = 1, INSTANCE = 2, NODE = 3, INSTANCE_STATUS = 16, NODE_STATUS = 17, SPACE_DOMAIN_POLICY = 22, NODE_ACCESS_POLICY = 23;
const fields = {[DEPLOYMENT]: 'deployment', [INSTANCE]: 'instance', [NODE]: 'node', [INSTANCE_STATUS]: 'instanceStatus', [NODE_STATUS]: 'nodeStatus',
    [SPACE_DOMAIN_POLICY]: 'spaceDomainPolicy', [NODE_ACCESS_POLICY]: 'nodeAccessPolicy'};
const create = (type, id, entity, meta) => ({value: {create: {entityType: type, entityId: id, entity: {value: {[fields[type]]: entity}}, ...(meta ? {meta} : {})}}});
const deployment = version => ({spec: {workload: {value: {container: {version: `sha-${version}`}}}}});
const deploymentMeta = version => ({version});
const instance = (id, version = 1, state = 0, ordinal = 0) => ({id, deployment: {deploymentId: 7, version}, state, instanceOrdinal: ordinal});
const fold = (mutations, seq = 1) => {
    const tree = createTree();
    applyMessage(tree, {seq, events: [{seq, time: seq * 1000, actor: 0, mutations}]});
    return tree;
};
const rows = (versions, instances = [], statuses = []) => deriveDeploymentRows(fold([
    ...versions.map(v => create(DEPLOYMENT, 7, deployment(v), deploymentMeta(v))),
    ...instances.map(i => create(INSTANCE, i.id, i)),
    ...statuses.map(s => create(INSTANCE_STATUS, s.instanceId, s)),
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
    applyMessage(tree, {seq: 4, events: [
        {seq: 2, time: 2000, mutations: [create(NODE, 2, {status: 4}), create(NODE, 3, {status: 1, enrollmentRequestedAt: new Date(124)})]},
        {seq: 4, time: 4000, mutations: [create(NODE, 1, {status: 4, enrollmentRequestedAt: new Date(123), reported: {identifier: 'member', underlayAddress: {value: {ipv4: {octets: Uint8Array.from([10, 0, 0, 2])}}}}}), create(NODE_STATUS, 1, {nodeId: 1, updatedAt: new Date(10), isConnected: true})]},
    ]});
    const result = deriveEnrollments(tree);
    assert.deepEqual(result.map(r => r.id), [3, 1]);
    assert.equal(result[1].seq, 4, 'accept carries the seq of the node row the operator reviewed');
    assert.equal(result[1].isConnected, true);
    assert.equal(result[1].underlayAddress, '10.0.0.2');
    assert.equal(result[1].createdAt.getTime(), 123);
    assert.equal(tree.nodes.get(1).value.status, 4);
});

test('evicted nodes are neither members nor pending enrollments', () => {
    const tree = createTree();
    applyMessage(tree, {seq: 2, events: [
        {seq: 1, time: 100, mutations: [create(NODE, 1, {status: 4, reported: {identifier: 'member'}}), create(NODE, 3, {status: 6, reported: {identifier: 'draining'}})]},
        {seq: 2, time: 500, mutations: [create(NODE, 2, {status: 8, reported: {identifier: 'gone'}})]},
    ]});
    assert.deepEqual(deriveEnrollments(tree).map(r => r.id), []);
    const gone = nodeViewModel(tree.nodes.get(2));
    assert.equal(gone.evicted, true);
    assert.equal(gone.draining, false);
    assert.equal(gone.eventTime, 500);
    assert.equal(gone.seq, 2);
    assert.equal(nodeViewModel(tree.nodes.get(3)).draining, true);
    assert.equal(nodeViewModel(tree.nodes.get(1)).evicted, false);
});

test('node views render reported addresses in their text form', () => {
    const tree = createTree();
    const v4 = {value: {ipv4: {octets: Uint8Array.from([10, 7, 20, 100])}}};
    const v6 = {value: {ipv6: {octets: Uint8Array.from([0xfd, 0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])}}};
    applyMessage(tree, {seq: 1, events: [{seq: 1, time: 100, mutations: [create(NODE, 1, {status: 4, operator: {enrolledTime: new Date(50)}, reported: {identifier: 'n', underlayAddress: v6, hostAddresses: [v4, v6]}})]}]});
    const node = nodeViewModel(tree.nodes.get(1));
    assert.deepEqual(node.addresses, ['fd12::1']);
    assert.deepEqual(node.hostAddresses, ['10.7.20.100', 'fd12::1']);
    assert.equal(node.hostAddressesUnknown, false);
    assert.equal(node.enrolledAt.getTime(), 50);
    applyMessage(tree, {seq: 2, events: [{seq: 2, time: 200, mutations: [create(NODE, 2, {status: 4, operator: {}, reported: {identifier: 'm', hostAddresses: [], hostAddressesUnknown: true}})]}]});
    assert.equal(nodeViewModel(tree.nodes.get(2)).hostAddressesUnknown, true);
});

test('rename and move history preserve the value versions that can be pinned', () => {
    const history = [
        {plainValueId: 1, seq: 10, eventTime: 100, author: 3, valueVersion: 1, value: {fs: {key: 'old'}, spaceId: 1, value: 'a'}},
        {plainValueId: 1, seq: 11, eventTime: 200, author: 3, valueVersion: 2, value: {fs: {key: 'old'}, spaceId: 1, value: 'b'}},
        {plainValueId: 1, seq: 12, eventTime: 300, author: 4, valueVersion: 2, value: {fs: {key: 'new'}, spaceId: 2, value: 'b'}},
    ];
    const model = plainValueViewModel(history);
    assert.equal(model.key, 'new');
    assert.equal(model.name, 'new');
    assert.equal(model.spaceId, 2);
    assert.equal(model.version, 2);
    assert.equal(model.seq, 12);
    assert.deepEqual(model.valueVersions.map(v => v.version), [2, 1]);
    assert.deepEqual(model.valueVersions.map(v => v.value), ['b', 'a']);
    assert.deepEqual(model.valueVersions.map(v => v.createdAt.getTime()), [200, 100]);
});

test('grant view preserves users, bindings, attribution and the seq an update expects', () => {
    const value = {id: 10, name: 'ops', disabled: true, users: {allUsersExcluding: {values: [7]}}, grant: {value: {template: {templateId: 2, args: [{argumentId: 1, values: {value: {spaces: {values: [3]}}}}]}}}};
    assert.deepEqual(authzGrantViewModel({authzGrantId: 10, seq: 9, author: 4, createdTime: 123, value}), {
        ...value, id: 10, seq: 9, author: 4, createdAt: 123,
    });
});

test('space domain policies derive in id order with the seq an update expects', () => {
    const rule = {effect: {value: {allow: {}}}, selector: {spaces: {allSpacesExcluding: {values: []}}, domains: {allDomainsExcluding: {values: []}}}};
    const policy = (id, name, disabled = false) => ({id, name, disabled, rule});
    const tree = createTree();
    const changed = applyMessage(tree, {seq: 6, events: [
        {seq: 5, time: 5000, mutations: [create(SPACE_DOMAIN_POLICY, 2, policy(2, 'prod-only')), create(SPACE_DOMAIN_POLICY, 1, policy(1, 'default_ingress_domains'))]},
        {seq: 6, time: 6000, mutations: [{value: {update: {entityType: SPACE_DOMAIN_POLICY, entityId: 2, entity: {value: {spaceDomainPolicy: policy(2, 'prod-only', true)}}}}}]},
    ]});
    publishDerived(tree, changed);
    assert.deepEqual(spaceDomainPoliciesS.val, [
        {id: 1, seq: 5, name: 'default_ingress_domains', disabled: false, rule},
        {id: 2, seq: 6, name: 'prod-only', disabled: true, rule},
    ]);
});

test('node access policies derive in id order with the seq an update expects', () => {
    const policy = (id, name, builtin = 0) => ({id, name, disabled: false, builtin, nodes: {allNodesExcluding: {values: []}}});
    const tree = createTree();
    const changed = applyMessage(tree, {seq: 5, events: [
        {seq: 5, time: 5000, mutations: [create(NODE_ACCESS_POLICY, 3, policy(3, 'edge is prod only')), create(NODE_ACCESS_POLICY, 2, policy(2, 'all_spaces_everywhere', 2))]},
    ]});
    publishDerived(tree, changed);
    assert.deepEqual(nodeAccessPoliciesS.val.map(p => [p.id, p.seq, p.name, p.builtin]), [[2, 5, 'all_spaces_everywhere', 2], [3, 5, 'edge is prod only', 0]]);
});

test('the spaces a node may run come from the node access sidecar, not the node', () => {
    const tree = createTree();
    const node = identifier => ({status: 4, operator: {name: identifier}, reported: {identifier}});
    let changed = applyMessage(tree, {seq: 1, events: [{seq: 1, time: 100, mutations: [create(NODE, 1, node('a')), create(NODE, 2, node('b'))]}],
        nodeAccess: {items: [{nodeId: 1, runDeploymentSpaces: [1, 2]}, {nodeId: 2, runDeploymentSpaces: [2]}]}});
    publishDerived(tree, changed);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);
    assert.deepEqual(machinesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);

    changed = applyMessage(tree, {nodeAccess: {items: [{nodeId: 1, runDeploymentSpaces: [1]}]}});
    publishDerived(tree, changed);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1], []]);
});
