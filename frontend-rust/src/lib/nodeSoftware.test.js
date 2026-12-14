import {test} from "node:test";
import assert from "node:assert/strict";
import {nextSoftware, nvidiaLine, softwareLine, softwareProgress, upgradeOrder} from "./nodeSoftware.js";

const AMD64 = 1, ARM64 = 2;
const hash = byte => new Uint8Array(32).fill(byte);
const release = {version: "0.1.1", binaries: [
    {architecture: AMD64, sha256: hash(1), reconcilerSha256: hash(2)},
    {architecture: ARM64, sha256: hash(3), reconcilerSha256: hash(4)},
]};

test("each architecture selects both matching release checksums", () => {
    assert.deepEqual(nextSoftware(ARM64, release), {
        agent: {version: "0.1.1", sha256: hash(3)},
        reconciler: {version: "0.1.1", sha256: hash(4)},
    });
    assert.equal(nextSoftware(0, release), null);
    const partial = {version: "0.1.1", binaries: [{architecture: ARM64, sha256: hash(3)}]};
    assert.equal(nextSoftware(ARM64, partial), null);
});

test("a rollout waits until the worker reports the requested version", () => {
    const machine = {agentWanted: "0.1.1", reconcilerWanted: "0.1.1", agentVersion: "0.1.0"};
    assert.equal(softwareProgress(machine, "0.1.1").state, "waiting");
    assert.equal(softwareProgress({...machine, agentVersion: "0.1.1"}, "0.1.1").state, "done");
    assert.deepEqual(softwareProgress({...machine, agentFailure: "hash differs"}, "0.1.1"), {state: "failed", detail: "hash differs"});
});

test("rollouts skip the primary and evicted workers", () => {
    const order = upgradeOrder([
        {id: 1, name: "primary", isPrimary: true}, {id: 3, name: "b"}, {id: 2, name: "a"}, {id: 4, name: "gone", evicted: true},
    ]);
    assert.deepEqual(order.map(m => m.name), ["a", "b"]);
});

test("a line shows the version wanted beside the one that runs", () => {
    assert.equal(softwareLine("v1", "v1"), "v1");
    assert.equal(softwareLine("v1", "v2"), "v1 → v2");
    assert.equal(softwareLine("", ""), "-");
    assert.equal(nvidiaLine("", ""), "");
    assert.equal(nvidiaLine("570.86.16", "1.20.1"), "driver 570.86.16, container toolkit 1.20.1");
    assert.equal(nvidiaLine("570.86.16", ""), "driver 570.86.16, container toolkit not found");
    assert.equal(nvidiaLine("", "1.20.1"), "driver not loaded, container toolkit 1.20.1");
});
