import {test} from "node:test";
import assert from "node:assert/strict";
import {nextSoftware, nvidiaLine, releaseHash, softwareLine, softwareProgress, upgradeOrder} from "./nodeSoftware.js";

const AMD64 = 1, ARM64 = 2;
const hash = byte => new Uint8Array(32).fill(byte);
const release = {version: "v0.0.700", binaries: [{architecture: AMD64, sha256: hash(1)}, {architecture: ARM64, sha256: hash(2)}]};

test("the hash of a release is the one of the architecture of the node", () => {
    assert.deepEqual(releaseHash(release, ARM64), hash(2));
    assert.equal(releaseHash({version: "v0.0.699", binaries: []}, AMD64), undefined);
});

test("the parts chosen move to the release and the others stay as the node holds them", () => {
    const held = {agent: {version: "v0.0.650", sha256: hash(9)}, net: {version: "v0.0.650"}};
    assert.deepEqual(nextSoftware(held, AMD64, release), {agent: {version: "v0.0.700", sha256: hash(1)}, net: {version: "v0.0.700", sha256: hash(1)}});
    assert.deepEqual(nextSoftware(held, ARM64, release, {agent: false}), {agent: {version: "v0.0.650", sha256: hash(9)}, net: {version: "v0.0.700", sha256: hash(2)}});
    assert.equal(nextSoftware(held, 0, release), null);
});

test("a rollout waits for a status of the node at its version, and fails on a failure of the agent or the proxy", () => {
    const wanted = {agent: "v0.0.700", net: "v0.0.700"};
    const told = {agentWanted: "v0.0.700", netWanted: "v0.0.700"};
    assert.equal(softwareProgress({...told, settled: false}, wanted).state, "waiting");
    assert.equal(softwareProgress({agentWanted: "v0.0.650", netWanted: "v0.0.700", settled: true}, wanted).state, "waiting", "the tree does not hold the write yet");
    assert.equal(softwareProgress({...told, settled: true, agentFailure: null, proxyFailure: null}, wanted).state, "done");
    assert.deepEqual(softwareProgress({...told, settled: true, agentFailure: "hash differs"}, wanted), {state: "failed", detail: "hash differs"});
    assert.deepEqual(softwareProgress({...told, settled: true, proxyFailure: "the proxy crashed"}, wanted), {state: "failed", detail: "the proxy crashed"});
});

test("the workers go first by name and the primary last, with no evicted node", () => {
    const order = upgradeOrder([
        {id: 1, name: "primary", isPrimary: true}, {id: 3, name: "b"}, {id: 2, name: "a"}, {id: 4, name: "gone", evicted: true},
    ]);
    assert.deepEqual(order.map(m => m.name), ["a", "b", "primary"]);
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
