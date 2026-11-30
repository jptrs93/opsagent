import {deploymentDeleted, deploymentWorkload} from '../lib/deployment.js';

const latest = versions => [...versions.values()].reduce((a, b) => !a || b.meta.version > a.meta.version ? b : a, undefined);

// One read rule for both browser rows and their retained version pins. An
// ordinal uses its live placements; without any, it uses its newest final run.
export function selectInstanceEvents(tree) {
    const ordinals = new Map();
    for (const event of tree.instances.values()) {
        const value = event.value;
        const key = `${value.deployment?.deploymentId}:${value.instanceOrdinal || 0}`;
        const group = ordinals.get(key) || {live: [], final: undefined};
        if (value.state === 2) {
            if (!group.final || event.instanceId > group.final.instanceId) group.final = event;
        } else group.live.push(event);
        ordinals.set(key, group);
    }
    const result = [];
    for (const group of ordinals.values()) {
        if (group.live.length) result.push(...group.live);
        else if (group.final) {
            const versions = tree.deployments.get(group.final.value.deployment?.deploymentId);
            if (!versions || !deploymentDeleted(latest(versions))) result.push(group.final);
        }
    }
    return result.sort((a, b) => a.instanceId - b.instanceId);
}

// The runner reports only the spec version it runs; the workload version it
// stands for is read off the instance's pinned config, as the worker view does,
// and exposed as runner.runningVersion for the views.
const withRunningVersion = (config, status) => {
    const runner = status?.runner;
    const specVersion = Number(runner?.deploymentSpecVersion || 0);
    if (!runner || !config || !specVersion || specVersion !== Number(config.meta?.specVersion || 0)) return status;
    const runningVersion = deploymentWorkload(config)?.version || '';
    return runner.runningVersion === runningVersion ? status : {...status, runner: {...runner, runningVersion}};
};

export function deriveDeploymentRows(tree) {
    const byDeployment = new Map();
    for (const event of selectInstanceEvents(tree)) {
        const value = event.value;
        const ref = value.deployment || {};
        const config = tree.deployments.get(ref.deploymentId)?.get(ref.version);
        const state = {
            instance: {...value, id: event.instanceId},
            config,
            status: withRunningVersion(config, tree.instanceStatuses.get(event.instanceId)),
        };
        const group = byDeployment.get(ref.deploymentId) || [];
        group.push(state);
        byDeployment.set(ref.deploymentId, group);
    }
    const rows = [];
    for (const [id, versions] of tree.deployments) {
        const config = latest(versions);
        if (deploymentDeleted(config)) continue;
        const instances = byDeployment.get(id) || [];
        const runtime = instances.at(-1);
        rows.push({config, instances, instance: runtime?.instance, status: runtime?.status, pinnedConfig: runtime?.config});
    }
    return rows.sort((a, b) => Number(a.config.deployment?.id || 0) - Number(b.config.deployment?.id || 0));
}
