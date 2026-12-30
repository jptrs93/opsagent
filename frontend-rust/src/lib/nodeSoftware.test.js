import {test} from "node:test";
import assert from "node:assert/strict";
import {KEEP, SAME, nextRelease, nvidiaLine, proxyLine, releaseLine, releaseProgress, runtimeLine, softwareLine, upgradeOrder, wantedOf} from "./nodeSoftware.js";

const AMD64 = 1, ARM64 = 2;
const hash = byte => new Uint8Array(32).fill(byte);
const release = {version: "0.1.1", binaries: [
    {architecture: AMD64, sha256: hash(1), reconcilerSha256: hash(2)},
    {architecture: ARM64, sha256: hash(3), reconcilerSha256: hash(4)},
]};

const older = {version: "0.1.0", binaries: [{architecture: ARM64, sha256: hash(5), reconcilerSha256: hash(6)}]};

const NOW = 1_000;
const worker = {architecture: ARM64, containers: true};

test("the release and the proxy are stated from the releases of the architecture", () => {
    const stated = {version: "0.1.1", agentSha256: hash(3), reconcilerSha256: hash(4), time: NOW};
    assert.deepEqual(nextRelease(worker, release, SAME, NOW), {release: stated});
    assert.deepEqual(nextRelease(worker, release, older, NOW), {release: stated, proxy: {version: "0.1.0", sha256: hash(6)}});
    assert.equal(nextRelease({architecture: 0, containers: true}, release, SAME, NOW), null);
    assert.equal(nextRelease({architecture: AMD64, containers: true}, release, older, NOW), null);
    const partial = {version: "0.1.1", binaries: [{architecture: ARM64, sha256: hash(3)}]};
    assert.equal(nextRelease(worker, partial, SAME, NOW), null);
    assert.deepEqual(nextRelease({architecture: ARM64, containers: false}, release, older, NOW), {release: stated}, "a node that runs no containers states no proxy");
    assert.deepEqual(wantedOf({release: stated}), {release: "0.1.1", proxy: ""});
});

test("a part that is kept is what the node states now", () => {
    const held = {...worker, release: {version: "0.1.0", agentSha256: hash(5), reconcilerSha256: hash(6), time: 10}, proxy: {version: "0.0.9", sha256: hash(7)}};
    assert.deepEqual(nextRelease(held, release, KEEP, NOW).proxy, held.proxy);
    assert.deepEqual(nextRelease(held, KEEP, release, NOW), {release: held.release, proxy: {version: "0.1.1", sha256: hash(4)}});
    assert.deepEqual(nextRelease(held, KEEP, SAME, NOW), {release: held.release});
    assert.deepEqual(nextRelease(worker, KEEP, KEEP, NOW), {release: undefined, proxy: undefined}, "a node that states no release keeps the one it runs");
});

test("a release the node states keeps its time unless the node runs an install made on the machine", () => {
    const held = {...worker, release: {version: "0.1.0", agentSha256: hash(5), reconcilerSha256: hash(6), time: 10}};
    assert.equal(nextRelease(held, older, SAME, NOW).release, held.release);
    assert.equal(nextRelease({...held, externalTime: 500}, older, SAME, NOW).release.time, NOW, "a later statement ends the hold of the install");
    assert.equal(nextRelease({...held, release: {...held.release, agentSha256: hash(9)}}, older, SAME, NOW).release.time, NOW);
});

test("a rollout waits until the node states the release and the proxy it was told", () => {
    const wanted = {release: "0.1.1", proxy: "0.1.0"};
    const machine = {containers: true, agentWanted: "0.1.1", proxyWanted: "0.1.0", agentVersion: "0.1.0", netVersion: "0.1.0", settled: true};
    assert.equal(releaseProgress({...machine, proxyWanted: "0.1.1"}, wanted).state, "waiting");
    assert.equal(releaseProgress(machine, wanted).state, "waiting");
    const upgraded = {...machine, agentVersion: "0.1.1"};
    assert.equal(releaseProgress(upgraded, wanted).state, "done");
    assert.equal(releaseProgress({...upgraded, settled: false}, wanted).state, "waiting");
    assert.equal(releaseProgress({...upgraded, netVersion: "0.0.9"}, wanted).state, "waiting");
    assert.deepEqual(releaseProgress({...machine, agentFailure: 4}, wanted), {state: "failed", detail: "A downloaded binary does not have the hash this release states."});
    assert.deepEqual(releaseProgress({...upgraded, proxyFailure: 2}, wanted),
        {state: "failed", detail: "Neither the node's release source nor the published release has the binary of the proxy release for the node's architecture."});
    assert.deepEqual([runtimeLine({containerd: "2.3.7", runc: "1.5.3"}), runtimeLine({runc: "1.5.3"}), runtimeLine({}), runtimeLine(undefined)],
        ["containerd 2.3.7 · runc 1.5.3", "runc 1.5.3", "", ""]);
});

test("a node that states no proxy release runs the proxy of the release it runs", () => {
    const wanted = {release: "0.1.1", proxy: ""};
    const machine = {containers: true, agentWanted: "0.1.1", proxyWanted: "", agentVersion: "0.1.1", netVersion: "0.1.0", settled: true};
    assert.equal(releaseProgress(machine, wanted).state, "waiting");
    assert.equal(releaseProgress({...machine, netVersion: "0.1.1"}, wanted).state, "done");
    assert.equal(releaseProgress({...machine, containers: false, netVersion: ""}, wanted).state, "done", "a node that runs no containers has no proxy");
    assert.equal(proxyLine({...machine, containers: false}), "-");
    assert.equal(proxyLine(machine), "0.1.0 → 0.1.1");
    assert.equal(proxyLine({...machine, proxyWanted: "0.1.0"}), "0.1.0");
});

test("a node that keeps an install made on the machine has nothing left to do for its release", () => {
    const wanted = {release: "0.1.1", proxy: ""};
    const machine = {containers: false, agentWanted: "0.1.1", proxyWanted: "", agentVersion: "0.2.0", externalTime: 2_000, held: true, settled: true};
    assert.equal(releaseProgress(machine, wanted).state, "held");
    assert.equal(releaseProgress({...machine, settled: false}, wanted).state, "waiting");
    assert.equal(releaseLine(machine), "0.2.0, installed on the machine after 0.1.1 was stated");
    assert.equal(releaseLine({...machine, agentWanted: "", held: false}), "0.2.0, installed on the machine");
    assert.equal(releaseLine({...machine, agentWanted: "0.2.0"}), "0.2.0, installed on the machine");
    assert.equal(releaseLine({...machine, held: false}), "0.2.0 → 0.1.1, installed on the machine");
    assert.equal(releaseLine({agentVersion: "0.1.0", agentWanted: "0.1.1"}), "0.1.0 → 0.1.1");
});

test("a rollout takes every member, and the node that hosts the cluster last", () => {
    const order = upgradeOrder([
        {id: 1, name: "primary", isLeader: true}, {id: 5, name: "standby", isStandby: true}, {id: 3, name: "b"}, {id: 2, name: "a"}, {id: 4, name: "gone", evicted: true},
    ]);
    assert.deepEqual(order.map(m => m.name), ["a", "b", "standby", "primary"]);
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
