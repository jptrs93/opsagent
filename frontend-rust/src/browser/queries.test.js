import assert from 'node:assert/strict';
import {test} from 'node:test';
import {
    logQuery, logView, metricQuery, metricView, sourceQuery, sourceView, versionView,
} from './queries.js';
import {
    buildExactNixValidationRequest, buildNixListingRequest, buildImageDiscoveryRequest,
    attestExactNixValidationResponse, attestNixCommitDiscoveryResponse, attestImageDiscoveryResponse,
} from '../components/deploymentSource.js';
import {buildChartData} from '../lib/metricsData.js';
import {latestByNode, nodeOverviewRow} from '../lib/nodeMetrics.js';

test('worker component logs have no deployment pin and each filter keeps its operator', () => {
    const start = new Date(7000), end = new Date(8500);
    const query = logQuery({targetNodeId: 4, deploymentId: 0, deploymentVersion: 0, nodeComponent: 1,
        timeStart: start, timeEnd: end, filters: [
            {op: 'contains', value: 'success'},
            {op: 'in', field: 'level', values: ['info', 'warn']},
            {op: 'exists', field: 'trace'},
        ]});
    assert.equal(query.scope.deploymentId, undefined);
    assert.equal(query.scope.version, undefined);
    assert.equal(query.scope.component, 1);
    assert.equal(query.scope.nodeId, 4);
    assert.deepEqual(query.time, {start, end});
    assert.deepEqual(query.filters.map(f => [f.field, f.operator, f.values]), [
        ['', 'contains', ['success']], ['level', 'in', ['info', 'warn']], ['trace', 'exists', []],
    ]);
    const result = logView({records: [{time: 7245, message: 'success'}], stats: {start: 7000, end: 8500, matched: 1},
        fields: [{name: 'run', top: {7: 1, 13: 2}}], histogram: {start: 7000, countsByLevel: {info: [1]}}, warnings: []});
    assert.deepEqual(result.stats.timeStart, start);
    assert.equal(result.records[0].time, 7245);
    assert.deepEqual(result.fields[0].top[0], {value: '13', count: 2});
    assert.deepEqual(result.histogram.series, [{level: 'info', counts: [1]}]);
});

test('an exact Nix revision, listing and image each receive the checks for their own exchange', () => {
    const repo = 'https://github.com/example/repo';
    const id = 'a'.repeat(40);
    const query = sourceQuery(buildExactNixValidationRequest(repo, id, 'flake.nix').source);
    assert.deepEqual(query.repository, {
        url: repo, commit: id, branch: undefined, flakePath: 'flake.nix', listBranches: false, listCommits: false,
    });
    const checks = ['url', 'branch', 'commit', 'flake_path'].map(field => ({field, ok: true}));
    const exact = sourceView(query, {checks});
    assert.ok(attestExactNixValidationResponse(exact, repo, id, 'flake.nix').nixFlakeFile.ok);
    assert.equal(attestExactNixValidationResponse(exact, repo, 'b'.repeat(40), 'flake.nix'), null);
    const listing = sourceQuery(buildNixListingRequest(repo, 'stable').source);
    assert.equal(listing.repository.listBranches, true);
    assert.equal(listing.repository.listCommits, true);
    const source = sourceView(listing, {checks, branches: ['stable'], versions: [{id, time: 55}]});
    assert.deepEqual(attestNixCommitDiscoveryResponse(source, repo, 'stable').availableCommits.commits[0].time, new Date(55));
    const image = sourceQuery(buildImageDiscoveryRequest('alpine:latest').source);
    assert.deepEqual(image, {image: {image: 'alpine', listTags: true}});
    const result = sourceView(image, {checks: [{field: 'image', ok: true}], versions: [{id: 'latest', time: 60}]});
    assert.equal(attestImageDiscoveryResponse(result).tags[0].id, 'latest');
    const versions = versionView(8, {source: {imageVersions: {tags: [{id: 'next', time: 65}]}}});
    assert.equal(versions.deploymentId, 8);
    assert.deepEqual(versions.source.containerImage.tags[0].time, new Date(65));
});

test('the latest gauges and rates reach the node overview, ranges reach workload charts', () => {
    assert.deepEqual(metricQuery({nodeId: 1}, true, true),
        {scope: {nodes: {nodeId: 1}}, mode: {latest: {}}, fields: []});
    const result = metricView({data: {latest: {samples: [{
        source: {nodeId: 1}, counters: {}, gauges: {cpu_count: 4, mem_total: 512, mem_available: 128},
        ratesPerSecond: {cpu_usage_usec: 1000000}, time: 55000,
    }], volumes: []}}, warnings: []});
    const row = nodeOverviewRow(latestByNode(result).get(1), 60000);
    assert.equal(row.cpuPct, 25);
    assert.equal(row.memUsed, 384);
    const range = metricView({data: {range: {start: 100000, stepMs: 10000, buckets: 2, series: [{
        source: {nodeId: 1, instance: {id: 9, deployment: {deploymentId: 7, version: 3}, ordinal: 1, run: 8}},
        field: 'mem_current', values: [512, undefined],
    }]}}, warnings: []});
    const chart = buildChartData(range, false);
    assert.equal(chart.startTs, 100000);
    assert.equal(chart.charts.mem.series[0].values[0], 512);
    assert.equal(range.series[0].deploymentVersion, 3);
});
