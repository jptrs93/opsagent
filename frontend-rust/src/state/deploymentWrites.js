// The writes of a deployment. Each is a mutation of the one write that states
// the whole deployment in normal form.
import {setWorkloadVersion} from '../lib/deployment.js';
import {normalDeployment} from '../lib/deploymentNormal.js';
import {DEPLOYMENT} from './tree.js';
import {create, held, remove, update, write} from './write.js';

// createDeployment creates the deployment request states: its name, its
// space, its spec and its scheduling.
export const createDeployment = request => write(create(DEPLOYMENT, normalDeployment(undefined, {
    id: 0, spaceId: Number(request.spaceId || 0), name: request.name, spec: request.spec, scheduling: request.scheduling,
})));

// updateDeployment makes the change request.update states: a new spec, a
// version that also starts the deployment, the running state, or a restart.
// It returns undefined, and writes nothing, when the change changes nothing.
export async function updateDeployment(request) {
    const change = request.update || {};
    const before = held(DEPLOYMENT, request.deploymentId)?.entity;
    return write(update(DEPLOYMENT, request.deploymentId, deployment => {
        if (change.spec) {
            deployment.spec = change.spec.spec;
            return normalDeployment(before, deployment);
        }
        if (change.versionOnly) {
            setWorkloadVersion(deployment.spec.workload.value.container, change.versionOnly.targetVersion);
            deployment.scheduling.running = true;
        } else if (change.runningOnly) {
            deployment.scheduling.running = Boolean(change.runningOnly.desiredRunning);
        } else if (change.restart) {
            deployment.scheduling.restartGeneration = Number(deployment.scheduling.restartGeneration || 0) + 1;
        }
        return deployment;
    }, {blockSeq: request.expectedBlockSeq}));
}

export const deleteDeployment = request =>
    write(remove(DEPLOYMENT, request.deploymentId, {blockSeq: request.expectedBlockSeq}));
