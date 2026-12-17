import {deploymentRecordOf} from "../state/tree.js";

export const deploymentDnsLabel = name => name.toLowerCase().replace(/[-_]+/g, '-');

// Readers over a DeploymentRecord {deployment, meta}: one version of a
// deployment as the pages read it. The state tree builds one from each
// version leaf, and historyRecords and deletedRecord build them from the
// history and recently-deleted answers.

export function deploymentOf(record) {
    return record?.deployment || null;
}

export function deploymentMeta(record) {
    return record?.meta || {};
}

export function deploymentId(record) {
    return Number(record?.deployment?.id || 0);
}

export function deploymentBlockSeq(record) {
    return Number(record?.meta?.blockSeq || 0);
}

export function deploymentDeleted(record) {
    return Boolean(record?.meta?.deleted);
}

export const SYSTEM_SPACE_ID = 0;

export function containerWorkload(record) {
    return record?.deployment?.spec?.workload?.value?.container || null;
}

// repinEnv moves the environment variables of a deployment that name the
// value to version. kind is the field of an environment variable that holds
// the reference: secret or plainValue.
export function repinEnv(deployment, kind, id, version) {
    const idField = kind === 'secret' ? 'secretId' : 'plainValueId';
    for (const envVar of Object.values(deployment?.spec?.workload?.value?.container?.runtime?.envVars || {})) {
        const ref = envVar?.value?.[kind]?.[kind];
        if (ref && Number(ref[idField]) === Number(id)) ref.version = Number(version);
    }
}

export function deploymentWorkload(record) {
    return containerWorkload(record);
}

const sourceOf = container => {
    const source = container?.source?.value;
    return source?.nixImageBuild || source?.remoteImage;
};

export function workloadVersion(container) {
    return sourceOf(container)?.version || '';
}

export function setWorkloadVersion(container, version) {
    const source = sourceOf(container);
    if (version) source.version = version;
    else delete source.version;
}

export function rolloverOf(container) {
    return container?.upgradeStrategy?.value?.rollover;
}

export function placementNodeId(record) {
    return Number(record?.deployment?.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || 0);
}

export function desiredRunning(record) {
    return Boolean(record?.deployment?.scheduling?.running);
}

export function dedicatedScheduling(running, nodeId) {
    const id = Number(nodeId || 0);
    return {running: Boolean(running), placement: {value: {dedicatedNodes: {nodes: id ? [id] : []}}}};
}

export function restartGeneration(record) {
    return Number(record?.deployment?.scheduling?.restartGeneration || 0);
}

// The encoding writes map entries in key order, so two specs with the same
// content encode to the same bytes.
export function deploymentSpecsEqual(record, prevRecord) {
    const canonical = (_, v) => {
        if (!v || typeof v !== 'object' || Array.isArray(v)) return v;
        return Object.fromEntries(Object.keys(v).sort().map(key => [key, v[key]]));
    };
    return JSON.stringify(record?.deployment?.spec, canonical) === JSON.stringify(prevRecord?.deployment?.spec, canonical);
}

// The status of an instance says nothing of a version: the instance pins one.
// The workload version a runner stands for is read off that pinned config and
// exposed as runner.runningVersion for the views.
export function statusWithRunningVersion(config, instance, status) {
    const runner = status?.runner;
    const pinned = Number(instance?.deployment?.version || 0);
    if (!runner || !config || !pinned || pinned !== Number(config.meta?.version || 0)) return status;
    const runningVersion = workloadVersion(deploymentWorkload(config));
    return runner.runningVersion === runningVersion ? status : {...status, runner: {...runner, runningVersion}};
}

export function deploymentRestartEvent(record, prevRecord) {
    if (!record || !prevRecord) return false;
    if (deploymentDeleted(record) || deploymentDeleted(prevRecord)) return false;
    return restartGeneration(record) !== restartGeneration(prevRecord)
        && deploymentSpecsEqual(record, prevRecord)
        && (record.deployment?.name || '') === (prevRecord.deployment?.name || '')
        && Number(record.deployment?.spaceId || 0) === Number(prevRecord.deployment?.spaceId || 0)
        && desiredRunning(record) === desiredRunning(prevRecord)
        && placementNodeId(record) === placementNodeId(prevRecord);
}

// The wording of one history row: what a version changed from the version
// before it. A restart is a version that only advances the restart generation,
// so its spec is the spec of the version before it.
export function describeDeploymentChange(record, prevRecord) {
    if (!prevRecord) return 'created';
    const parts = [];
    const version = workloadVersion(deploymentWorkload(record));
    if (version !== workloadVersion(deploymentWorkload(prevRecord)) && version) {
        parts.push(`version=${version.substring(0, 7)}`);
    }
    if (desiredRunning(record) !== desiredRunning(prevRecord)) {
        parts.push(desiredRunning(record) ? 'running=true' : 'running=false');
    }
    if (deploymentDeleted(record) && !deploymentDeleted(prevRecord)) {
        parts.push('deleted');
    }
    if (!deploymentDeleted(record) && deploymentDeleted(prevRecord)) {
        parts.push('restored');
    }
    if (parts.length === 0 && deploymentRestartEvent(record, prevRecord)) {
        parts.push('restarted');
    }
    return parts.length > 0 ? parts.join(', ') : 'config update';
}

// A history answer with each version as a DeploymentRecord. The version that
// deletes a deployment reads as the document of the version before it.
export function historyRecords(history) {
    const entries = history?.entries || [];
    const documents = entries.map(e => e?.value?.version).filter(v => v?.deployment)
        .map(v => [Number(v.metadata?.authorship?.version || 0), v.deployment]).sort((a, b) => b[0] - a[0]);
    const before = version => documents.find(([v]) => v < version)?.[1];
    return {...history, entries: entries.map((entry) => {
        const version = entry?.value?.version;
        if (!version) return entry;
        return {value: {deployment: deploymentRecordOf(version, before(Number(version.metadata?.authorship?.version || 0)))}};
    })};
}

const instanceIdOf = (state) => Number(state.instance?.id || 0);

// A deployment as its history gives it: the newest instance of each ordinal
// with its last status, as a row of the stream holds the instances that are
// not final. History entries arrive newest first, so the first status seen
// for an instance is its last one.
export function historyItem(record, history) {
    const configs = new Map();
    const statuses = new Map();
    for (const entry of history?.entries || []) {
        const config = entry?.value?.deployment;
        if (config && !deploymentDeleted(config)) configs.set(Number(config.meta?.version || 0), config);
        const status = entry?.value?.status;
        const instanceId = Number(status?.instanceId || 0);
        if (instanceId && !statuses.has(instanceId)) statuses.set(instanceId, status);
    }
    const allInstances = (history?.instances || [])
        .filter(instance => Number(instance?.id || 0) > 0)
        .map(instance => {
            const config = configs.get(Number(instance.deployment?.version || 0)) || null;
            return {instance, config, status: statusWithRunningVersion(config, instance, statuses.get(Number(instance.id)))};
        })
        .sort((a, b) => instanceIdOf(a) - instanceIdOf(b));
    const newest = new Map();
    for (const state of allInstances) newest.set(Number(state.instance.instanceOrdinal || 0), state);
    const instances = [...newest.values()].sort((a, b) => instanceIdOf(a) - instanceIdOf(b));
    const runtime = instances.at(-1);
    return {
        config: record,
        instances,
        allInstances,
        instance: runtime?.instance,
        status: runtime?.status,
        pinnedConfig: runtime?.config,
    };
}

// A deleted deployment of the recently deleted list as a DeploymentRecord:
// the version that deleted it, read as its last document. The state tree
// holds a deleted deployment the same way.
export const deletedRecord = (item) => deploymentRecordOf({metadata: item?.deleted}, item?.last?.deployment);

// A history answer holds the versions that have a document, so it ends before
// the version that deleted the deployment. The record of the delete stands
// first: entries are newest first.
export const historyOfDeleted = (history, record) =>
    ({...history, entries: [{value: {deployment: record}}, ...(history?.entries || [])]});
