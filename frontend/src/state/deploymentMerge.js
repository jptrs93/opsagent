import {deploymentDeleted, statusWithRunningVersion} from '../lib/deployment.js';

const latest = versions => [...versions.values()].reduce((a, b) => !a || b.meta.version > a.meta.version ? b : a, undefined);

// The stream holds the instances that are not final. The last instances of
// a stopped deployment are read from its history (lib/deploymentHistoryItem.js).
export function deriveDeploymentRows(tree) {
    const byDeployment = new Map();
    for (const event of [...tree.instances.values()].sort((a, b) => a.instanceId - b.instanceId)) {
        const value = event.value;
        const ref = value.deployment || {};
        const config = tree.deployments.get(ref.deploymentId)?.get(ref.version);
        const state = {
            instance: {...value, id: event.instanceId},
            config,
            status: statusWithRunningVersion(config, value, tree.instanceStatuses.get(event.instanceId)),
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
