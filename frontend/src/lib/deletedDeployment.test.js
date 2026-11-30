import test from "node:test";
import assert from "node:assert/strict";
import {deletedDeploymentItem, deletedPage, rememberDeleted} from "./deletedDeployment.js";

const spec = (version) => ({workload: {value: {container: {version}}}});

const config = (version, specVersion, workloadVersion, deleted = false) => ({
    deployment: {id: 7, name: "api", spaceId: 2, spec: spec(workloadVersion)},
    meta: {version, specVersion, deleted, updatedTime: 1000 * version},
});

const status = (instanceId, at, runner) => ({instanceId, updatedAt: new Date(at), runner});

const instance = (id, version, ordinal, nodeId) => ({
    id, nodeId, instanceOrdinal: ordinal, state: 2, deployment: {deploymentId: 7, version},
});

const history = {
    entries: [
        {value: {deployment: config(3, 2, "bbb", true)}},
        {value: {status: status(12, 5000, {status: 3, deploymentSpecVersion: 2, numberOfRestarts: 1})}},
        {value: {status: status(12, 4000, {status: 2, deploymentSpecVersion: 2, numberOfRestarts: 1})}},
        {value: {deployment: config(3, 2, "bbb")}},
        {value: {status: status(11, 3000, {status: 3, deploymentSpecVersion: 1})}},
        {value: {status: status(10, 2500, {status: 5, deploymentSpecVersion: 1, crashReason: 2})}},
        {value: {deployment: config(2, 1, "aaa")}},
        {value: {deployment: config(1, 1, "aaa")}},
    ],
    instances: [instance(12, 3, 0, 5), instance(10, 1, 0, 5), instance(11, 2, 1, 6)],
};

test("a deleted deployment keeps the newest instance of each ordinal", () => {
    const record = config(3, 2, "bbb", true);
    const item = deletedDeploymentItem(record, history);

    assert.equal(item.config, record);
    assert.deepEqual(item.instances.map((s) => s.instance.id), [11, 12]);
    assert.deepEqual(item.allInstances.map((s) => s.instance.id), [10, 11, 12]);
    assert.equal(item.instance.id, 12);
    assert.equal(item.pinnedConfig.meta.version, 3);
});

test("an instance carries its pinned config and its last status", () => {
    const item = deletedDeploymentItem(config(3, 2, "bbb", true), history);
    const byId = new Map(item.allInstances.map((s) => [s.instance.id, s]));

    assert.equal(byId.get(12).config.meta.version, 3);
    assert.equal(byId.get(12).config.meta.deleted, false);
    assert.equal(byId.get(12).status.runner.status, 3);
    assert.equal(byId.get(12).status.runner.numberOfRestarts, 1);
    assert.equal(byId.get(12).status.runner.runningVersion, "bbb");
    assert.equal(byId.get(10).status.runner.crashReason, 2);
    assert.equal(byId.get(10).status.runner.runningVersion, "aaa");
    assert.equal(byId.get(11).config.meta.version, 2);
});

test("a runner on another spec version than the pinned config gets no running version", () => {
    const item = deletedDeploymentItem(config(1, 1, "aaa", true), {
        entries: [
            {value: {status: status(4, 2000, {status: 3, deploymentSpecVersion: 9})}},
            {value: {deployment: config(1, 1, "aaa")}},
        ],
        instances: [instance(4, 1, 0, 5)],
    });

    assert.equal(item.instances[0].status.runner.runningVersion, undefined);
});

test("an instance without a status or a logged config is still listed", () => {
    const item = deletedDeploymentItem(config(1, 1, "aaa", true), {entries: [], instances: [instance(4, 8, 0, 5)]});

    assert.equal(item.instances.length, 1);
    assert.equal(item.instances[0].config, null);
    assert.equal(item.instances[0].status, undefined);
});

test("a record without history has no instances", () => {
    const record = config(1, 1, "aaa", true);

    for (const missing of [null, undefined, {}]) {
        const item = deletedDeploymentItem(record, missing);
        assert.equal(item.config, record);
        assert.deepEqual(item.instances, []);
        assert.deepEqual(item.allInstances, []);
        assert.equal(item.instance, undefined);
    }
});

test("remembering a deleted deployment puts it first and keeps one copy", () => {
    const a = {deployment: {id: 1}, meta: {deleted: true}};
    const b = {deployment: {id: 2}, meta: {deleted: true}};
    const again = {deployment: {id: 1}, meta: {deleted: true, updatedTime: 5}};

    assert.deepEqual(rememberDeleted([], a), [a]);
    assert.deepEqual(rememberDeleted([a], b), [b, a]);
    assert.deepEqual(rememberDeleted([b, a], again), [again, b]);
    assert.deepEqual(rememberDeleted([a], {deployment: {}}), [a]);
});

test("the page footer names the rows shown and where the neighbours start", () => {
    assert.deepEqual(deletedPage(60, 0, 25), {label: "1–25 of 60", hasPrevious: false, hasNext: true, previousOffset: 0, nextOffset: 25});
    assert.deepEqual(deletedPage(60, 25, 25), {label: "26–50 of 60", hasPrevious: true, hasNext: true, previousOffset: 0, nextOffset: 50});
    assert.deepEqual(deletedPage(60, 50, 10), {label: "51–60 of 60", hasPrevious: true, hasNext: false, previousOffset: 25, nextOffset: 75});
    assert.deepEqual(deletedPage(3, 0, 3), {label: "1–3 of 3", hasPrevious: false, hasNext: false, previousOffset: 0, nextOffset: 25});
    assert.equal(deletedPage(0, 0, 0).label, "");
    assert.equal(deletedPage(0, 0, 0).hasNext, false);
});
