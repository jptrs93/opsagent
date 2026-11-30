import assert from "node:assert/strict";
import {test} from "node:test";
import {
    containerWorkload,
    dedicatedScheduling,
    deploymentDeleted,
    deploymentId,
    deploymentRestartEvent,
    deploymentSeq,
    deploymentSpecsEqual,
    describeDeploymentChange,
    isSelfDeployment,
    placementNodeId,
    statusWithRunningVersion,
} from "./deployment.js";

const record = ({generation = 1, spec, name = 'api', spaceId = 1, running = true, nodes = [2], deleted = false, version = 2} = {}) => ({
    deployment: {id: 7, name, spaceId, ...(spec ? {spec} : {}), scheduling: {running, restartGeneration: generation, placement: {value: {dedicatedNodes: {nodes}}}}},
    meta: {version, updatedSeq: 40, deleted},
});

const literal = value => ({value: {literal: {value}}});
const specOf = (version, envVars = {}) => ({workload: {value: {container: {version, runtime: {envVars}}}}});

test("an update that only advances the restart generation is a restart", () => {
    assert.equal(deploymentRestartEvent(record({generation: 2}), record()), true);
    assert.equal(deploymentRestartEvent(record({generation: 2, version: 3, spec: specOf("v1", {A: literal("1"), B: literal("2")})}),
        record({spec: specOf("v1", {B: literal("2"), A: literal("1")})})), true, "the order of a map's keys is not a spec change");
});

test("a history row is worded from a version and the version before it", () => {
    const env = {A: literal("1")};
    const v1 = record({version: 1, spec: specOf("abcdef0123", env)});
    assert.equal(describeDeploymentChange(v1, undefined), "created");
    assert.equal(describeDeploymentChange(record({version: 2, generation: 2, spec: specOf("abcdef0123", env)}), v1), "restarted");
    assert.equal(describeDeploymentChange(record({version: 2, spec: specOf("abcdef0123", {A: literal("2")})}), v1), "config update");
    assert.equal(describeDeploymentChange(record({version: 2, generation: 2, spec: specOf("abcdef0123", {A: literal("2")})}), v1), "config update",
        "a restart generation that moves with a spec change is not worded as a restart");
    assert.equal(describeDeploymentChange(record({version: 2, spec: specOf("1234567890", env)}), v1), "version=1234567");
    assert.equal(describeDeploymentChange(record({version: 2, running: false, spec: specOf("abcdef0123", env)}), v1), "running=false");
    assert.equal(describeDeploymentChange(record({version: 2, running: false, spec: specOf("1234567890", env)}), v1), "version=1234567, running=false");
    assert.equal(describeDeploymentChange(record({version: 2, deleted: true, spec: specOf("abcdef0123", env)}), v1), "deleted");
    assert.equal(describeDeploymentChange(record({version: 2, name: "web", spec: specOf("abcdef0123", env)}), v1), "config update");
});

test("two versions have the same spec when every field of it matches", () => {
    const base = record({spec: specOf("v1", {A: literal("1")})});
    assert.equal(deploymentSpecsEqual(base, record({version: 9, generation: 4, name: "web", spec: specOf("v1", {A: literal("1")})})), true);
    assert.equal(deploymentSpecsEqual(base, record({spec: specOf("v2", {A: literal("1")})})), false);
    assert.equal(deploymentSpecsEqual(base, record({spec: specOf("v1", {A: literal("2")})})), false);
    assert.equal(deploymentSpecsEqual(base, record({spec: specOf("v1", {A: literal("1"), B: literal("")})})), false);
    assert.equal(deploymentSpecsEqual(base, record()), false);
    assert.equal(deploymentSpecsEqual(record(), record()), true);
});

test("a status takes the workload version of the config its instance pins", () => {
    const config = record({version: 5, spec: specOf("v1")});
    const instance = {id: 11, deployment: {deploymentId: 7, version: 5}};
    const status = {instanceId: 11, runner: {status: 2}};
    const merged = statusWithRunningVersion(config, instance, status);
    assert.equal(merged.runner.runningVersion, "v1");
    assert.equal(status.runner.runningVersion, undefined, "the status it was given is not changed");
    assert.equal(statusWithRunningVersion(config, instance, merged), merged, "a status that already has it is returned as it is");
    assert.equal(statusWithRunningVersion(config, {id: 11, deployment: {deploymentId: 7, version: 4}}, status), status, "a config of another version says nothing of this instance");
    assert.equal(statusWithRunningVersion(null, instance, status), status);
    const preparing = {instanceId: 11, preparer: {inputs: 1}};
    assert.equal(statusWithRunningVersion(config, instance, preparing), preparing);
    assert.equal(statusWithRunningVersion(config, instance, undefined), undefined);
});

test("a spec, space, name, running, or placement change is not a restart", () => {
    assert.equal(deploymentRestartEvent(record({generation: 2, spec: specOf("v1", {A: literal("2")})}), record({spec: specOf("v1", {A: literal("1")})})), false);
    assert.equal(deploymentRestartEvent(record({generation: 2, spaceId: 2}), record()), false);
    assert.equal(deploymentRestartEvent(record({generation: 2, name: 'web'}), record()), false);
    assert.equal(deploymentRestartEvent(record({generation: 2, running: false}), record()), false);
    assert.equal(deploymentRestartEvent(record({generation: 2, nodes: [3]}), record()), false);
    assert.equal(deploymentRestartEvent(record(), record()), false);
});

test("creates and deletes are not restarts", () => {
    assert.equal(deploymentRestartEvent(record(), null), false);
    assert.equal(deploymentRestartEvent(record({generation: 2, deleted: true}), record()), false);
    assert.equal(deploymentRestartEvent(record({generation: 3}), record({generation: 2, deleted: true})), false);
});

test("record readers follow the DeploymentRecord shape", () => {
    const item = record();
    assert.equal(deploymentId(item), 7);
    assert.equal(deploymentSeq(item), 40);
    assert.equal(placementNodeId(item), 2);
    assert.equal(deploymentDeleted(item), false);
    assert.equal(deploymentDeleted(record({deleted: true})), true);
    assert.equal(containerWorkload(item), null);
    item.deployment.spec = {workload: {value: {container: {version: "1"}}}};
    assert.deepEqual(containerWorkload(item), {version: "1"});
    assert.equal(isSelfDeployment(record({spaceId: 0, name: 'opendeploy'})), true);
    assert.equal(isSelfDeployment(record({spaceId: 1, name: 'opendeploy'})), false);
    assert.deepEqual(dedicatedScheduling(true, 4), {running: true, placement: {value: {dedicatedNodes: {nodes: [4]}}}});
    assert.deepEqual(dedicatedScheduling(false, 0), {running: false, placement: {value: {dedicatedNodes: {nodes: []}}}});
});
