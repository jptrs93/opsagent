import assert from 'node:assert/strict';
import test from 'node:test';
import {CUSTODIAL_KEY, CUSTODIAL_KEY_RECOVERY, CUSTODY_ASSIGNMENT, CUSTODIAN_PAIR, AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, DEPLOYMENT, INSTANCE, INSTANCE_STATUS, LOG_CHUNK, NODE, NODE_OBSERVED_STATUS, SECRET, USER} from '../state/tree.js';
import {applyMessage, createTree, CORE, REPORTED, blockMeta, counts, frame} from '../state/frames.js';
import {stateStats} from './stateStats.js';
import {barLength, formatCompact, percent, splitBar} from './stateBars.js';

const deployments = {total: 4, reconciling: 3, deleted: 1, versionsTotal: 19, versionsReconciling: 4, versionsDeleted: 6};
const opening = () => frame(40, [
    counts(CORE, DEPLOYMENT, deployments),
    counts(CORE, INSTANCE, {total: 19, reconciling: 5, finalised: 12, deleted: 2}),
    counts(CORE, NODE, {total: 3, reconciling: 2, evicted: 1}),
    counts(CORE, SECRET, {total: 9, reconciling: 4, pruned: 2, versionsTotal: 24, versionsReconciling: 5, versionsPruned: 6}),
    counts(CORE, USER, {total: 5, pruned: 1}),
    counts(CORE, AUTHZ_GRANT, {total: 6, reconciling: 4}),
    counts(CORE, AUTHZ_GRANT_TEMPLATE, {total: 3, reconciling: 2}),
    counts(REPORTED, INSTANCE_STATUS, {total: 126, latest: 5, finalised: 80, deleted: 11}),
    counts(REPORTED, NODE_OBSERVED_STATUS, {total: 202, latest: 2}),
    counts(REPORTED, LOG_CHUNK, {total: 64}),
]);
const table = (stats, stream, key) => stats.tables[stream].find(t => t.key === key);
const states = t => t.states.map(st => [st.label, st.tone, st.count]);

test('a viewer who holds no count has no stats', () => {
    const tree = createTree();
    applyMessage(tree, frame(3, []), true);
    assert.equal(stateStats(tree), null);
});

test('the stats are the head of the last block frame and a row for each table from the count of its type', () => {
    const tree = createTree();
    applyMessage(tree, opening(), true);
    const stats = stateStats(tree);
    assert.deepEqual(stats.head, {blockSeq: 40, writeSeq: {core: 40, reported: 40}, lastBlockTime: 40_000, logBytes: 0});
    applyMessage(tree, {blockSeq: 41, block: {block: blockMeta(41, {reported: 40}), logSizeBytes: 96_000, core: {changes: []}, reported: {changes: []}}});
    assert.deepEqual(stateStats(tree).head, {blockSeq: 41, writeSeq: {core: 41, reported: 40}, lastBlockTime: 41_000, logBytes: 96_000});
    assert.deepEqual(states(table(stats, 'core', 'deployments')), [['reconciling', 'main', 3], ['deleted', 'bad', 1]]);
    assert.deepEqual(states(table(stats, 'core', 'deployment_versions')), [['reconciling', 'main', 4], ['history', 'soft', 9], ['deleted', 'bad', 6]], 'what the classes leave of the versions is history');
    assert.equal(table(stats, 'core', 'deployment_versions').versionsOf, 'deployments');
    assert.deepEqual(states(table(stats, 'core', 'instances')), [['reconciling', 'main', 5], ['finalised', 'soft', 12], ['deleted', 'bad', 2]]);
    assert.deepEqual(states(table(stats, 'core', 'nodes')), [['reconciling', 'main', 2], ['evicted', 'off', 1]]);
    assert.deepEqual([states(table(stats, 'core', 'secrets')), states(table(stats, 'core', 'secret_versions'))],
        [[['reconciling', 'main', 4], ['unreferenced', 'soft', 3], ['deleted', 'bad', 2]], [['reconciling', 'main', 5], ['unreferenced', 'soft', 13], ['deleted', 'bad', 6]]],
        'what is left of a value and its versions is unreferenced, and what was pruned is drawn as deleted');
    assert.deepEqual(states(table(stats, 'core', 'users')), [['not reconciling', 'soft', 4], ['deleted', 'bad', 1]]);
    assert.deepEqual([states(table(stats, 'core', 'grants')), states(table(stats, 'core', 'grant_templates'))], [[['reconciling', 'main', 4], ['disabled', 'soft', 2]], [['reconciling', 'main', 2], ['unused', 'soft', 1]]]);
    assert.deepEqual(states(table(stats, 'reported', 'instance_status')), [['latest', 'main', 5], ['history', 'soft', 30], ['finalised', 'soft', 80], ['deleted', 'bad', 11]]);
    assert.deepEqual(states(table(stats, 'reported', 'node_observed_status')), [['latest', 'main', 2], ['history', 'soft', 200]]);
    assert.deepEqual([table(stats, 'reported', 'node_observed_status').entities, table(stats, 'reported', 'log_chunks').entities, table(stats, 'core', 'secrets').entities], [202, 64, 9], 'the rows of a table are its total');
    assert.deepEqual([table(stats, 'core', 'spaces').entities, table(stats, 'core', 'spaces').states], [0, []], 'a type with no count is an empty table');
    assert.deepEqual(stats.changedTables, [], 'the first frame names no table as written by its block');
    assert.equal(new Set(Object.values(stats.tables).flat().map(t => `${t.stream}/${t.key}`)).size, 44);
});

test('the tables a block wrote are those of the types its frame changes', () => {
    const tree = createTree();
    applyMessage(tree, opening(), true);
    applyMessage(tree, frame(41, [counts(REPORTED, NODE_OBSERVED_STATUS, {total: 203, latest: 2}), counts(CORE, DEPLOYMENT, {...deployments, total: 5, reconciling: 4, versionsTotal: 20, versionsReconciling: 5})]));
    const stats = stateStats(tree);
    assert.deepEqual(stats.changedTables.sort(), ['core/deployment_versions', 'core/deployments', 'reported/node_observed_status']);
    assert.deepEqual([table(stats, 'reported', 'node_observed_status').lastBlock, table(stats, 'core', 'instances').lastBlock], [41, 0]);
    applyMessage(tree, {blockSeq: 42, block: {block: blockMeta(42, {core: 41}), core: {changes: []}, reported: {changes: []}}});
    assert.deepEqual([stateStats(tree).changedTables, stateStats(tree).head.blockSeq], [[], 42]);
});

test('a bar is as long as its count on the scale, and its parts keep at least two pixels', () => {
    assert.deepEqual([barLength(0, 100, 400), barLength(50, 100, 400), barLength(1, 100_000, 400), barLength(9, 99, 400, 'log')], [0, 200, 3, 200]);
    assert.deepEqual(splitBar([{count: 999}, {count: 1}, {count: 0}], 100), [98, 2, 0]);
    assert.deepEqual([formatCompact(999), formatCompact(1500), formatCompact(48_213), formatCompact(1_842_301)], ['999', '1.5k', '48k', '1.84M']);
    assert.deepEqual([percent(0, 0), percent(1, 5000), percent(1, 8), percent(1, 3)], ['0%', '<0.1%', '13%', '33%']);
});

test('each custody series has its own count in the viewer', () => {
    const tree = createTree();
    applyMessage(tree, frame(1, [
        counts(CORE, CUSTODIAL_KEY, {total: 2}),
        counts(CORE, CUSTODIAL_KEY_RECOVERY, {total: 3}),
        counts(CORE, CUSTODY_ASSIGNMENT, {total: 4}),
        counts(CORE, CUSTODIAN_PAIR, {total: 5}),
    ]), true);
    const stats = stateStats(tree);
    assert.deepEqual(['custodial_keys', 'custodial_key_recoveries', 'custody_assignments', 'custodian_pairs']
        .map(name => table(stats, 'core', name).entities), [2, 3, 4, 5]);
});
