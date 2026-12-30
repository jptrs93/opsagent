import assert from 'node:assert/strict';
import test from 'node:test';
import {deriveDeploymentRows} from './deploymentMerge.js';
import {administratorRefsS, sourceCredentialRefsS, plainValueRefsS, secretRefsS, secretMetasS, assetMetasS, agentSessionInvitesS, deriveEnrollments, plainValueViewModel, authzGrantsS, machinesS, nodeAccessPoliciesS, nodeInvitesS, nodesS, nodeViewModel, publishDerived, domainAllocationsS, serviceAccountsS, usersMapS} from './derive.js';

import {createTree, applyMessage, frame, gone, metadataOf, put, status} from './frames.js';

import {CLUSTER_GRANT, SPACE_GRANT, SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT, CLUSTER_SERVICE_ACCOUNT, SPACE_SERVICE_ACCOUNT, coreCounts, presentation, DEPLOYMENT, INSTANCE, NODE, USER, USER_PROFILE, INSTANCE_STATUS, NODE_OBSERVED_STATUS, NODE_REPORTED_STATUS, DOMAIN_ALLOCATION, NODE_ACCESS_POLICY, NODE_INVITE, AGENT_SESSION_INVITE} from './tree.js';
const deployment = version => ({id: 7, spec: {workload: {value: {container: {source: {value: {nixImageBuild: {version: `sha-${version}`}}}}}}}});
const instance = (id, version = 1, state = 0, ordinal = 0) => ({id, deployment: {deploymentId: 7, version}, state, instanceOrdinal: ordinal});
const signingKey = byte => ({scheme: 1, publicKey: new Uint8Array(32).fill(byte)});
const keys = {fingerprint: key => `fingerprint ${key.publicKey[0]}`, signed: node => !!node.enrollmentSignature};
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
    const [row] = rows([1, 2, 3], [instance(11, 2), instance(10, 1)]);
    assert.equal(row.config.meta.version, 3);
    assert.deepEqual(row.instances.map(s => s.instance.id), [10, 11]);
    assert.deepEqual(row.instances.map(s => s.config.meta.version), [1, 2]);
    assert.equal(row.instance.id, 11);
    assert.equal(row.pinnedConfig.meta.version, 2);
});

test('a row holds every instance of the stream, oldest first', () => {
    const [row] = rows([1], [instance(13, 1, 0, 1), instance(11, 1, 1), instance(12, 1, 4)]);
    assert.deepEqual(row.instances.map(s => s.instance.id), [11, 12, 13]);
    assert.equal(row.instance.id, 13);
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

test('enrollments are the nodes that are no members, with the invite and what the primary observed', () => {
    const tree = createTree();
    const v4 = {value: {ipv4: {octets: Uint8Array.from([10, 0, 0, 2])}}};
    applyMessage(tree, frame(4, [
        put(NODE, 2, {status: 3, invite: 9, signingKey: signingKey(2)}, {blockSeq: 2}),
        put(NODE, 3, {status: 2, invite: 9, signingKey: signingKey(3)}, {blockSeq: 2, createdTime: 100}),
        put(NODE, 1, {status: 1, invite: 9, signingKey: signingKey(1), reported: {underlayAddress: v4, hostAddresses: [v4], release: {version: 'v0.0.700'}}}, {blockSeq: 4, createdTime: 123}),
        put(NODE_OBSERVED_STATUS, 1, {nodeId: 1, updatedAt: new Date(10), isConnected: false, remoteAddress: '203.0.113.7'}),
    ]));
    const result = deriveEnrollments(tree, keys);
    assert.deepEqual(result.map(r => r.id), [1, 3], 'a member is no enrolment, and the newest request is first');
    const [waiting, rejected] = result;
    assert.equal(waiting.status, 1);
    assert.equal(waiting.invite, 9);
    assert.equal(waiting.blockSeq, 4, 'an answer carries the block of the node the user reviewed');
    assert.equal(waiting.isConnected, false, 'a machine that waits holds no session');
    assert.equal(waiting.fingerprint, 'fingerprint 1');
    assert.equal(waiting.requestingIpAddress, '203.0.113.7');
    assert.equal(waiting.agentVersion, 'v0.0.700', 'the agent a machine runs is the one its request states');
    assert.equal(waiting.underlayAddress, '10.0.0.2');
    assert.deepEqual(waiting.hostAddresses, ['10.0.0.2']);
    assert.equal(waiting.createdAt.getTime(), 123);
    assert.equal(rejected.status, 2);
    assert.equal(nodeViewModel(tree.nodes.get(2), undefined, undefined, keys).invite, 9);
    assert.equal(nodeViewModel(tree.nodes.get(2), undefined, undefined, keys).enrollmentRequestedAt, undefined);
});

test('a request states the fingerprint of its signing key and whether the node signed it', () => {
    const tree = createTree();
    applyMessage(tree, frame(2, [
        put(NODE, 1, {status: 1, invite: 9, signingKey: signingKey(1), enrollmentSignature: new Uint8Array(64).fill(5)}, {blockSeq: 1, createdTime: 200}),
        put(NODE, 2, {status: 1, invite: 9, signingKey: signingKey(2)}, {blockSeq: 2, createdTime: 100}),
    ]));
    assert.deepEqual(deriveEnrollments(tree, keys).map(r => [r.id, r.fingerprint, r.signed]), [[1, 'fingerprint 1', true], [2, 'fingerprint 2', false]]);
});

test('node invites are published newest first', () => {
    const tree = createTree();
    const changed = applyMessage(tree, frame(3, [
        put(NODE_INVITE, 1, {id: 1, label: 'rack 1', uses: 2}, {blockSeq: 2, createdTime: 100}),
        put(NODE_INVITE, 2, {id: 2, label: 'rack 2', maxUses: 3}, {blockSeq: 3, createdTime: 200}),
    ]));
    publishDerived(tree, changed);
    assert.deepEqual(nodeInvitesS.val.map(invite => [invite.id, invite.label, invite.uses || 0, invite.maxUses]), [[2, 'rack 2', 0, 3], [1, 'rack 1', 2, undefined]]);
    assert.equal(nodeInvitesS.val[0].createdAt.getTime(), 200);
});

test('the agent links of a user are published newest first, and leave with their path', () => {
    const tree = createTree();
    const expiresAt = new Date(900000);
    publishDerived(tree, applyMessage(tree, frame(3, [
        put(AGENT_SESSION_INVITE, 1, {id: 1, label: 'laptop', uses: 2, expiresAt, userId: 6}, {blockSeq: 2, createdTime: 100}, {user: 6}),
        put(AGENT_SESSION_INVITE, 2, {id: 2, label: 'ci', maxUses: 3, expiresAt, userId: 6}, {blockSeq: 3, createdTime: 200}, {user: 6}),
    ])));
    assert.deepEqual(agentSessionInvitesS.val.map(link => [link.id, link.label, link.uses || 0, link.maxUses, link.userId]), [[2, 'ci', 0, 3, 6], [1, 'laptop', 2, undefined, 6]]);
    assert.equal(agentSessionInvitesS.val[0].createdAt.getTime(), 200);
    assert.equal(agentSessionInvitesS.val[0].expiresAt.getTime(), 900000);
    publishDerived(tree, applyMessage(tree, frame(4, [gone(AGENT_SESSION_INVITE, 1, {user: 6})])));
    assert.deepEqual(agentSessionInvitesS.val.map(link => link.id), [2]);
});

test('a rejected user stays in the tree and is published to no page', () => {
    const tree = createTree();
    publishDerived(tree, applyMessage(tree, frame(3, [
        put(USER, 6, {id: 6, status: 1}),
        put(USER_PROFILE, 6, {userId: 6, name: 'alice'}),
        put(USER, 7, {id: 7, status: 2}),
        put(USER_PROFILE, 7, {userId: 7, name: 'carol'}),
    ])));
    assert.deepEqual([...usersMapS.val.keys()], [6, 7]);
    publishDerived(tree, applyMessage(tree, frame(4, [put(USER, 7, {id: 7, status: 4})])));
    assert.deepEqual([...usersMapS.val.keys()], [6]);
    assert.equal(tree.users.get(7).status, 4);
    assert.equal(usersMapS.val.get(6).name, 'alice');
    const user = tree.users.get(6);
    publishDerived(tree, applyMessage(tree, frame(5, [put(USER_PROFILE, 6, {userId: 6, name: 'alice2'})])));
    assert.equal(usersMapS.val.get(6).name, 'alice2');
    assert.equal(tree.users.get(6), user);
});

test('evicted nodes are neither members nor pending enrollments', () => {
    const tree = createTree();
    applyMessage(tree, frame(2, [
        put(NODE, 1, {status: 3, signingKey: signingKey(1)}, {blockSeq: 1, time: 100}), put(NODE, 3, {status: 4, signingKey: signingKey(3)}, {blockSeq: 1, time: 100}),
        put(NODE, 2, {status: 5, signingKey: signingKey(2)}, {blockSeq: 2, time: 500}),
    ]));
    assert.deepEqual(deriveEnrollments(tree, keys).map(r => r.id), []);
    const gone = nodeViewModel(tree.nodes.get(2), undefined, undefined, keys);
    assert.equal(gone.evicted, true);
    assert.equal(gone.draining, false);
    assert.equal(gone.eventTime, 500);
    assert.equal(gone.blockSeq, 2);
    assert.equal(nodeViewModel(tree.nodes.get(3), undefined, undefined, keys).draining, true);
    assert.equal(nodeViewModel(tree.nodes.get(1), undefined, undefined, keys).evicted, false);
});

test('node views render reported addresses and keys in their text form', () => {
    const tree = createTree();
    const v4 = {value: {ipv4: {octets: Uint8Array.from([10, 7, 20, 100])}}};
    const v6 = {value: {ipv6: {octets: Uint8Array.from([0xfd, 0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])}}};
    applyMessage(tree, frame(1, [put(NODE, 1, {status: 3, operator: {enrolledTime: new Date(50)}, signingKey: signingKey(7), reported: {tlsKeyFingerprint: new Uint8Array(32).fill(0xa1), underlayAddress: v6, hostAddresses: [v4, v6], wgPublicKey: new Uint8Array(32).fill(2)}}, {blockSeq: 1})]));
    const node = nodeViewModel(tree.nodes.get(1), undefined, undefined, keys);
    assert.equal(node.fingerprint, 'fingerprint 7', 'the fingerprint is of the signing key');
    assert.equal(node.signingKey, '07'.repeat(32), 'the signing key is shown in hex, as an appointment takes it');
    assert.equal(node.principalId, 0, 'a node that no principal is bound to states none');
    assert.equal(nodeViewModel(tree.nodes.get(1), {principalId: 4}, undefined, keys).principalId, 4);
    assert.equal(node.tlsKey, 'a1'.repeat(32));
    assert.equal(node.wgPublicKey, 'AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=', 'the transport key is shown as the base64 text of its bytes');
    assert.deepEqual(node.addresses, ['fd12::1']);
    assert.deepEqual(node.hostAddresses, ['10.7.20.100', 'fd12::1']);
    assert.equal(node.enrolledAt.getTime(), 50);
});

test('the release and the profile of a node are read from the status it stated of its version', () => {
    const tree = createTree();
    const node = {status: 4, profile: {value: {reference: {profileId: 3, version: 2}}}, release: {version: 'v2', time: 100},
        capabilities: {containers: {proxy: {version: 'v1'}}}, signingKey: signingKey(1), reported: {release: {version: 'v1'}}};
    applyMessage(tree, frame(1, [put(NODE, 1, node, {blockSeq: 1, written: 5})]));
    publishDerived(tree, new Set(['nodes']), keys);
    let machine = machinesS.val.find(m => m.id === 1);
    assert.deepEqual([machine.agentVersion, machine.agentWanted, machine.proxyWanted, machine.netVersion, machine.settled], ['v1', 'v2', 'v1', '', false]);
    assert.deepEqual([machine.containers, machine.profileId, machine.profileVersion, machine.inlineProfile, machine.held], [true, 3, 2, false, false]);

    const stated = {nodeId: 1, nodeVersion: 4, proxy: {version: 'v1'}, failures: {release: 4, profileSsh: 3, profileSudo: 3},
        missingAccounts: ['deploy'], runtimeVersions: {containerd: '2.1'},
        nvidiaDriverVersion: '570.86.16', nvidiaContainerToolkitVersion: '1.20.1'};
    applyMessage(tree, frame(2, status(NODE_REPORTED_STATUS, 1, stated, {version: 1})));
    publishDerived(tree, new Set(['nodeReportedStatuses']), keys);
    machine = machinesS.val.find(m => m.id === 1);
    assert.deepEqual([machine.settled, machine.agentFailure, machine.proxyFailure, machine.netVersion, machine.runtimeVersions], [false, null, null, 'v1', {containerd: '2.1'}],
        'a failure of an earlier version of the node is not stated');
    assert.deepEqual([machine.sshFailure, machine.sudoFailure, machine.missingAccounts], [null, null, []], 'the outcome of the profile is of the version of the node');
    assert.deepEqual([machine.nvidiaDriverVersion, machine.nvidiaToolkitVersion], ['570.86.16', '1.20.1']);

    applyMessage(tree, frame(3, [gone(NODE_REPORTED_STATUS, 1, {version: 1}), ...status(NODE_REPORTED_STATUS, 1, {...stated, nodeVersion: 5, proxy: {version: 'v2'}, failures: {proxy: 7}}, {version: 2})]));
    publishDerived(tree, new Set(['nodeReportedStatuses']), keys);
    machine = machinesS.val.find(m => m.id === 1);
    assert.deepEqual([machine.settled, machine.agentFailure, machine.proxyFailure, machine.sshFailure], [true, null, 7, null]);
    assert.deepEqual(machine.missingAccounts, ['deploy']);
});

test('a node states an install made on the machine and keeps it over an earlier release', () => {
    const tree = createTree();
    const node = held => ({status: 3, release: {version: 'v2', time: held ? 100 : 300}, capabilities: {}, signingKey: signingKey(1), reported: {release: {version: 'v3', externalTime: 200}}});
    applyMessage(tree, frame(1, [put(NODE, 1, node(true), {blockSeq: 1, written: 1})]));
    publishDerived(tree, new Set(['nodes']), keys);
    let machine = machinesS.val.find(m => m.id === 1);
    assert.deepEqual([machine.externalTime, machine.held, machine.containers, machine.proxyWanted], [200, true, false, '']);
    applyMessage(tree, frame(2, [put(NODE, 1, node(false), {blockSeq: 2, written: 2})]));
    publishDerived(tree, new Set(['nodes']), keys);
    machine = machinesS.val.find(m => m.id === 1);
    assert.equal(machine.held, false, 'a later statement of the cluster ends the hold');
});

test('a renamed value keeps the versions that can be pinned under its new key', () => {
    const history = [
        {plainValueId: 1, blockSeq: 10, eventTime: 100, author: {user: 3, agent: false}, valueVersion: 1, value: {id: 1, spaceId: 1, value: 'a'}},
        {plainValueId: 1, blockSeq: 12, eventTime: 300, author: {user: 4, agent: false}, valueVersion: 2, value: {id: 1, spaceId: 1, value: 'b'}},
    ];
    const model = plainValueViewModel(history, {plainValueId: 1, spaceId: 1, key: 'new'});
    assert.equal(model.key, 'new');
    assert.equal(model.name, 'new');
    assert.equal(model.spaceId, 1);
    assert.equal(model.version, 2);
    assert.equal(model.blockSeq, 12);
    assert.deepEqual(model.valueVersions.map(v => v.version), [2, 1]);
    assert.deepEqual(model.valueVersions.map(v => v.value), ['b', 'a']);
    assert.deepEqual(model.valueVersions.map(v => v.createdAt.getTime()), [300, 100]);
});

test('grants retain their own scope, binding, author and update position across partial refreshes', () => {
    const tree = createTree();
    const subjects = {value: {allUsers: {excluding: [7]}}};
    const cluster = {id: 10, subjects, builtin: 2, terms: {grant: {value: {clusterGrantTemplateId: 1}}}};
    const local = {id: 10, subjects, spaceId: 3, terms: {grant: {value: {spaceTemplateBinding: {templateId: 1}}}}};
    const author = {user: 4, agent: false};
    publishDerived(tree, applyMessage(tree, frame(9, [put(CLUSTER_GRANT, 10, cluster, {blockSeq: 9, author: 4, createdTime: 123})])));
    publishDerived(tree, applyMessage(tree, frame(10, [put(SPACE_GRANT, 10, local, {blockSeq: 10, author: 4, createdTime: 150}, {space: 3})])));
    assert.deepEqual(authzGrantsS.val, [
        {...cluster, builtin: true, blockSeq: 9, author, createdAt: 123},
        {...local, blockSeq: 10, author, createdAt: 150},
    ]);
});

test('space domain policies derive in id order with the block an update expects', () => {
    const policy = (id, name, disabled = false) => ({id, name, disabled});
    const tree = createTree();
    const changed = applyMessage(tree, frame(6, [
        put(DOMAIN_ALLOCATION, 2, policy(2, 'prod-only', true), {blockSeq: 6}), put(DOMAIN_ALLOCATION, 1, policy(1, 'default_ingress_domains'), {blockSeq: 5}),
    ]));
    publishDerived(tree, changed);
    assert.deepEqual(domainAllocationsS.val.map(p => [p.id, p.blockSeq, p.name, p.disabled]), [[1, 5, 'default_ingress_domains', false], [2, 6, 'prod-only', true]]);
});

test('node access policies derive in id order with the block an update expects', () => {
    const policy = (id, name, builtin = 0) => ({id, name, disabled: false, builtin, nodes: {value: {allNodes: {excluding: []}}}});
    const tree = createTree();
    const changed = applyMessage(tree, frame(5, [
        put(NODE_ACCESS_POLICY, 3, policy(3, 'edge is prod only'), {blockSeq: 5}), put(NODE_ACCESS_POLICY, 2, policy(2, 'all_spaces_everywhere', 2), {blockSeq: 5}),
    ]));
    publishDerived(tree, changed);
    assert.deepEqual(nodeAccessPoliciesS.val.map(p => [p.id, p.blockSeq, p.name, p.builtin]), [[2, 5, 'all_spaces_everywhere', 2], [3, 5, 'edge is prod only', 0]]);
});

test('the spaces a node may run come from the node access sidecar, not the node', () => {
    const tree = createTree();
    const node = name => ({status: 4, operator: {name}, signingKey: signingKey(1)});
    let changed = applyMessage(tree, frame(1, [put(NODE, 1, node('a'), {blockSeq: 1}), put(NODE, 2, node('b'), {blockSeq: 1})],
        {nodeAccess: {items: [{nodeId: 1, leader: true, runDeploymentSpaces: [1, 2]}, {nodeId: 2, standby: true, runDeploymentSpaces: [2]}]}}));
    publishDerived(tree, changed, keys);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);
    assert.deepEqual(machinesS.val.map(n => n.allowedSpaces), [[1, 2], [2]]);
    assert.equal(machinesS.val[0].isLeader, true);
    assert.equal(machinesS.val[1].isStandby, true);

    changed = applyMessage(tree, {nodeAccess: {items: [{nodeId: 1, runDeploymentSpaces: [1]}]}});
    publishDerived(tree, changed, keys);
    assert.deepEqual(nodesS.val.map(n => n.allowedSpaces), [[1], []]);
});

test('ingress replacement and removal update their own collection', async () => {
    const {ingressesS} = await import('./derive.js');
    const {INGRESS, coreCounts} = await import('./tree.js');
    assert.equal(coreCounts[36], INGRESS);
    const tree = createTree();
    const ingress = {id: 7, hostname: 'site.example.org'};
    applyMessage(tree, frame(51, [put(INGRESS, 7, ingress, {blockSeq: 51}, {space: 2})]), true);
    publishDerived(tree, new Set(['ingresses']));
    assert.equal(ingressesS.val[0].hostname, ingress.hostname);
    assert.equal(ingressesS.val[0].blockSeq, 51);
    applyMessage(tree, frame(52, [gone(INGRESS, 7, {space: 2})]));
    publishDerived(tree, new Set(['ingresses']));
    assert.deepEqual(ingressesS.val, []);
});

test('refreshing one service account collection preserves the other at the same ID', () => {
    assert.equal(coreCounts[26], SPACE_SERVICE_ACCOUNT);
    assert.equal(coreCounts[50], CLUSTER_SERVICE_ACCOUNT);
    const publish = (changes, changed) => {
        const view = presentation(frame(15, changes, {changed}));
        publishDerived(view.tree, view.changed, keys);
        return serviceAccountsS.val.map(a => [a.spaceId, a.id, a.name, a.version]);
    };
    const space = {tree: 1, path: [2, 3, 11, 1], leaf: {value: {spaceServiceAccountWrapper: {
        metadata: metadataOf({version: 4}), value: {spaceId: 3, id: 1, name: 'reader'},
    }}}};
    const cluster = {tree: 1, path: [1, 18, 1], leaf: {value: {clusterServiceAccountWrapper: {
        metadata: metadataOf({version: 2}), value: {id: 1, name: 'auditor'},
    }}}};
    assert.deepEqual(publish([space, cluster]), [[undefined, 1, 'auditor', 2], [3, 1, 'reader', 4]]);
    assert.deepEqual(publish([], ['spaceServiceAccounts']), [[undefined, 1, 'auditor', 2]]);
    assert.deepEqual(publish([space], ['spaceServiceAccounts']), [[undefined, 1, 'auditor', 2], [3, 1, 'reader', 4]]);
    assert.deepEqual(publish([], ['clusterServiceAccounts']), [[3, 1, 'reader', 4]]);
    assert.deepEqual(publish([]), []);
});

test('the latest placement names every pin without changing content metadata', () => {
    assert.deepEqual(coreCounts.slice(51), [SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT, USER_PROFILE]);
    const leaf = (path, kind, value, version = 1, blockSeq = 4) => ({
        tree: 1, path, leaf: {value: {[kind]: {value, metadata: metadataOf({blockSeq, version})}}},
    });
    const render = (rows, changed) => {
        const view = presentation(frame(16, rows, {changed}));
        publishDerived(view.tree, view.changed, keys);
    };
    const value = leaf([2, 6, 4, 12, 2, 1], 'plainValueWrapper', {id: 12, spaceId: 6, value: 'example'});
    const placement = (key, version, directoryId) => leaf([2, 6, 4, 12, 3], 'plainValuePlacementWrapper', {
        plainValueId: 12, spaceId: 6, key, directoryId,
    }, version, 15);
    render([
        value, placement('name', 1),
        leaf([2, 6, 6, 12, 2, 1], 'assetViewWrapper', {asset: {id: 12, spaceId: 6, contentId: 4}, sizeBytes: 99}),
        leaf([2, 6, 6, 12, 3], 'assetPlacementWrapper', {assetId: 12, key: 'file', spaceId: 6}),
        leaf([2, 6, 3, 12, 2, 1], 'secretWrapper', {id: 12, spaceId: 6}),
        leaf([2, 6, 3, 12, 3], 'secretPlacementWrapper', {secretId: 12, key: 'source.token', spaceId: 6}),
        leaf([1, 15, 16, 2, 1], 'secretWrapper', {id: 16, purpose: 1}),
        leaf([1, 15, 16, 3], 'secretPlacementWrapper', {secretId: 16, key: 'source.backup'}),
        leaf([1, 15, 18, 2, 1], 'secretWrapper', {id: 18, purpose: 2}),
        leaf([1, 15, 18, 3], 'secretPlacementWrapper', {secretId: 18, key: 'internal.builder'}),
        leaf([1, 15, 19, 2, 1], 'secretWrapper', {id: 19, purpose: 5, ingressHostname: 'app.example'}),
    ]);
    assert.deepEqual(secretRefsS.val.map(ref => ref.name), ['source.token']);
    assert.deepEqual(administratorRefsS.val.map(ref => ref.name), ['source.backup']);
    assert.deepEqual(sourceCredentialRefsS.val.map(ref => ref.name), ['internal.builder']);
    assert.equal(secretMetasS.val.find(meta => meta.id === 19).name, 'Ingress certificate for app.example');
    assert.equal(assetMetasS.val[0].key, 'file');
    assert.equal(assetMetasS.val[0].contentVersions[0].sizeBytes, 99);
    const [pin] = plainValueRefsS.val;
    assert.equal(pin.createdAt.getTime(), 4000);
    render([placement('renamed', 2, 3), value], ['plainValues']);
    assert.deepEqual(plainValueRefsS.val, [{...pin, name: 'renamed', directoryId: 3}]);
    render([], ['plainValues']);
    assert.deepEqual(plainValueRefsS.val, []);
    assert.equal(secretRefsS.val[0].name, 'source.token');
    render([]);
});
