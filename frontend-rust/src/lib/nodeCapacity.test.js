import {test} from "node:test";
import assert from "node:assert/strict";
import {machineDevices, machineSummary, memoryReserveBytes, placeable, reservationLines, reservedOn} from "./nodeCapacity.js";

const GiB = 1024 ** 3;

test("a machine with its architecture and capacity", () => {
    const reported = {architecture: 1, capacity: {cpuCount: 8, memoryBytes: 16 * GiB, diskBytes: 500 * GiB, devices: []}};
    assert.equal(machineSummary(reported), "amd64 · 8 CPUs · 16.0 GiB memory · 500 GiB disk");
    assert.deepEqual(machineDevices(reported), []);
});

test("a node that has stated no capacity", () => {
    assert.equal(machineSummary({tlsKeyFingerprint: new Uint8Array(32)}), '');
    assert.equal(machineSummary(undefined), '');
    assert.deepEqual(machineDevices({}), []);
});

test("the GPUs of a machine, with and without their memory", () => {
    const reported = {architecture: 2, capacity: {cpuCount: 1, memoryBytes: GiB, diskBytes: GiB, devices: [
        {kind: 1, id: "GPU-a", model: "NVIDIA L4", memoryBytes: 24 * GiB},
        {kind: 1, id: "GPU-b", model: ""},
    ]}};
    assert.equal(machineSummary(reported), "arm64 · 1 CPU · 1.00 GiB memory · 1.00 GiB disk");
    assert.deepEqual(machineDevices(reported), [
        {id: "GPU-a", label: "NVIDIA L4 · 24.0 GiB"},
        {id: "GPU-b", label: "NVIDIA GPU"},
    ]);
});

const MiB = 1024 ** 2;

test("the memory reserve is 5% between 500 MiB and 8 GiB, and no more than the machine", () => {
    assert.equal(memoryReserveBytes(1 * GiB), 500 * MiB);
    assert.equal(memoryReserveBytes(8 * GiB), 500 * MiB);
    assert.equal(memoryReserveBytes(64 * GiB), Math.floor(64 * GiB / 20));
    assert.equal(memoryReserveBytes(125 * GiB), Math.floor(125 * GiB / 20));
    assert.equal(memoryReserveBytes(512 * GiB), 8 * GiB);
    assert.equal(memoryReserveBytes(256 * MiB), 256 * MiB);
});

test("what can be placed is the memory less the reserve, every CPU and every GPU", () => {
    assert.equal(placeable(undefined), null);
    assert.deepEqual(placeable({cpuCount: 8, memoryBytes: 64 * GiB, devices: [{kind: 1, id: "a"}, {kind: 1, id: "b"}]}),
        {memoryBytes: 64 * GiB - Math.floor(64 * GiB / 20), cpuMillis: 8000, gpus: 2});
});

const record = (id, name, version, resources) => ({
    deployment: {id, name, spec: {workload: {value: {container: {runtime: {resources}}}}}},
    meta: {version},
});
const placed = (id, nodeId, state, config, devices) => ({
    instance: {id, nodeId, state, deployment: {deploymentId: config?.deployment.id, version: config?.meta.version}},
    config,
    status: devices ? {runner: {devices}} : undefined,
});

test("the reservations of a node sum its instances that are not pending and not final, each by the version it runs", () => {
    const web = record(1, "web", 3, {memoryBytes: 2 * GiB, cpuMillis: 500});
    const webBefore = record(1, "web", 2, {memoryBytes: 1 * GiB, cpuMillis: 250});
    const train = record(2, "train", 1, {memoryBytes: 8 * GiB, devices: [{kind: 1, count: 1}]});
    const plain = record(3, "plain", 1, undefined);
    const rows = [
        {config: web, instances: [placed(10, 7, 4, webBefore), placed(11, 7, 3, web), placed(12, 7, 5, web), placed(13, 9, 0, web)]},
        {config: train, instances: [placed(20, 7, 0, train, ["GPU-a"]), placed(21, 7, 2, train)]},
        {config: plain, instances: [placed(30, 7, 1, plain), placed(31, 7, 0, undefined)]},
    ];
    const reserved = reservedOn(7, rows);
    assert.equal(reserved.memoryBytes, 11 * GiB);
    assert.equal(reserved.cpuMillis, 750);
    assert.equal(reserved.gpus, 1);
    assert.equal(reserved.instances, 4);
    assert.equal(reserved.unknown, 1);
    assert.deepEqual([...reserved.holders], [["GPU-a", {deployment: "train", instanceId: 20}]]);
    assert.deepEqual(reservedOn(8, rows), {memoryBytes: 0, cpuMillis: 0, gpus: 0, instances: 0, unknown: 0, holders: new Map()});

    const capacity = {cpuCount: 8, memoryBytes: 16 * GiB, devices: []};
    assert.deepEqual(reservationLines(capacity, reserved), [
        {key: "memory", label: "Memory", text: "11.0 GiB of 15.2 GiB", over: false},
        {key: "cpu", label: "CPU", text: "0.75 of 8 CPUs", over: false},
        {key: "gpus", label: "GPUs", text: "1 of 0", over: true},
    ]);
    assert.deepEqual(reservationLines(undefined, reserved), []);
});
