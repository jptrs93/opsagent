// Translate the controls' labels and filters into the shapes of the Rust
// queries. The WASM client owns encoding and correlation on the wire.
function workload(q) {
    return {
        deploymentId: q.deploymentId || undefined,
        version: q.deploymentVersion || undefined,
        nodeId: q.targetNodeId || q.nodeId || undefined,
        instanceId: q.instanceId || undefined,
        run: q.run || undefined,
        component: q.nodeComponent || undefined,
    };
}

const timeRange = q => ({start: q.timeStart, end: q.timeEnd});

export function logQuery(q) {
    return {
        scope: workload(q),
        time: timeRange(q),
        filters: (q.filters || []).map(({field, op, values, value, text}) => ({
            field: field || '', operator: op, text, values: values || (value == null ? [] : [value]),
        })),
        limit: q.limit, histogramBuckets: q.histogramBuckets, includeRaw: q.includeRaw, newestFirst: true,
    };
}

export function logView({records, stats, histogram, fields, warnings}) {
    return {
        records, warnings,
        stats: {...stats, timeStart: new Date(stats.start), timeEnd: new Date(stats.end),
            matchedRows: stats.matched, sampledRows: stats.sampled, scannedRows: stats.scanned},
        histogram: histogram && {...histogram, startTime: new Date(histogram.start),
            series: Object.entries(histogram.countsByLevel).map(([level, counts]) => ({level, counts}))},
        fields: fields.map(({name, top, ...rest}) => ({
            ...rest, field: name, top: Object.entries(top).map(([value, count]) => ({value, count})).sort((a, b) => b.count - a.count),
        })),
    };
}

export function metricQuery(q, nodes, latest) {
    return {
        scope: nodes ? {nodes: {nodeId: q.nodeId || undefined}} : {workloadFilter: workload(q)},
        mode: latest ? {latest: {}} : {range: {time: timeRange(q), stepMs: q.stepMs}},
        fields: q.fields || [],
    };
}

function sourceInfo({nodeId, instance}) {
    return {
        nodeId, instanceId: instance?.id, run: instance?.run, ordinal: instance?.ordinal,
        deploymentId: instance?.deployment?.deploymentId, deploymentVersion: instance?.deployment?.version,
    };
}

function latestEntry({source, counters, gauges, ratesPerSecond, time, terminal}) {
    const sample = {...sourceInfo(source), time, terminal};
    for (const [name, value] of Object.entries({...counters, ...gauges})) {
        sample[name.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase())] = value;
    }
    return {sample, rates: Object.entries(ratesPerSecond).map(([field, perSecond]) => ({field, perSecond}))};
}

export function metricView({data, warnings}) {
    const {range, latest} = data;
    if (latest) return {
        warnings, entries: latest.samples.map(latestEntry),
        volumes: latest.volumes.map(row => ({...row, bytes: row.sizeBytes})),
    };
    return {
        ...range, warnings, timeStart: new Date(range.start),
        series: range.series.map(({source, ...series}) => ({...series, ...sourceInfo(source)})),
    };
}

export function sourceQuery({containerImage, nixImageBuild}) {
    if (containerImage) return {image: {image: containerImage.image, listTags: containerImage.refreshVersions}};
    const repo = nixImageBuild;
    return {repository: {
        url: repo.repoUrl, branch: repo.selectedBranch || undefined, commit: repo.selectedCommit?.id,
        flakePath: repo.selectedFlakePath || undefined,
        listBranches: repo.refreshAvailableBranches, listCommits: repo.refreshAvailableCommits,
    }};
}

const versions = rows => (rows || []).map(row => ({...row, time: new Date(row.time)}));

export function sourceView({repository}, {checks, branches, versions: rows}) {
    const checked = field => {
        const finding = checks.find(check => check.field === field);
        return finding ? {...finding, checked: true} : {checked: false};
    };
    if (!repository) return {source: {containerImage: {image: checked('image'), tags: versions(rows)}}};
    return {source: {nixImageBuild: {
        checkedRepoUrl: repository.url, checkedBranch: repository.branch,
        checkedCommit: {id: repository.commit}, checkedFlakePath: repository.flakePath,
        gitRepository: checked('url'), branchCheck: checked('branch'), commitCheck: checked('commit'),
        nixFlakeFile: checked('flake_path'),
        availableBranches: {loaded: !!branches, branches},
        availableCommits: {loaded: !!rows, commits: versions(rows), branch: repository.branch},
    }}};
}

export function versionView(deploymentId, {source}) {
    const {repositoryVersions, imageVersions} = source;
    return {deploymentId, source: {
        nixImageBuild: repositoryVersions && {...repositoryVersions, commits: versions(repositoryVersions.commits)},
        containerImage: imageVersions && {tags: versions(imageVersions.tags)},
    }};
}
