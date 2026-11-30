import {deploymentDeleted, deploymentId, deploymentWorkload} from "./deployment.js";

export const DELETED_PAGE_SIZE = 25;

const instanceIdOf = (state) => Number(state.instance?.id || 0);

const withRunningVersion = (config, status) => {
    const runner = status?.runner;
    const specVersion = Number(runner?.deploymentSpecVersion || 0);
    if (!runner || !config || !specVersion || specVersion !== Number(config.meta?.specVersion || 0)) return status;
    return {...status, runner: {...runner, runningVersion: deploymentWorkload(config)?.version || ''}};
};

// History entries arrive newest first, so the first status seen for an
// instance is its last one.
export function deletedDeploymentItem(record, history) {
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
            return {instance, config, status: withRunningVersion(config, statuses.get(Number(instance.id)))};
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

export function rememberDeleted(records, record) {
    const id = deploymentId(record);
    if (!id) return records;
    return [record, ...records.filter(item => deploymentId(item) !== id)];
}

export function deletedPage(total, offset, count, limit = DELETED_PAGE_SIZE) {
    const first = count > 0 ? offset + 1 : 0;
    const last = offset + count;
    return {
        label: total > 0 ? `${first}–${last} of ${total}` : '',
        hasPrevious: offset > 0,
        hasNext: last < total,
        previousOffset: Math.max(0, offset - limit),
        nextOffset: offset + limit,
    };
}
