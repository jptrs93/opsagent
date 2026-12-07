import {test} from "node:test";
import assert from "node:assert/strict";
import {machineDevices, machineSummary} from "./nodeCapacity.js";

const GiB = 1024 ** 3;

test("a machine with its architecture and capacity", () => {
    const reported = {architecture: 1, capacity: {cpuCount: 8, memoryBytes: 16 * GiB, diskBytes: 500 * GiB, devices: []}};
    assert.equal(machineSummary(reported), "amd64 · 8 CPUs · 16.0 GiB memory · 500 GiB disk");
    assert.deepEqual(machineDevices(reported), []);
});

test("a node that has stated no capacity", () => {
    assert.equal(machineSummary({identifier: "old"}), '');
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
