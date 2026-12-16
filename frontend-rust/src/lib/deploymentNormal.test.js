import assert from "node:assert/strict";
import {test} from "node:test";
import {flakePath, normalDeployment, normalSpec, pathClean} from "./deploymentNormal.js";

const container = (fields) => ({workload: {value: {container: fields}}, networking: {mode: 1}});

test("a path is cleaned as the primary cleans it", () => {
    assert.deepEqual(["", "a//b/", "./a/../b", "../a", "/../a", "a/..", "/"].map(pathClean), [".", "a/b", "b", "../a", "/a", ".", "/"]);
    assert.equal(flakePath(" ./sub//flake.nix "), "sub/flake.nix");
    assert.equal(flakePath("flake.nix"), "flake.nix");
    for (const refused of ["/flake.nix", "../flake.nix", "sub/default.nix", ""]) assert.equal(flakePath(refused), refused);
});

test("the normal form of a spec trims, cleans and clears what the primary does", () => {
    const spec = container({
        source: {value: {nixImageBuild: {repo: "r", flake: "./flake.nix", target: "image"}}},
        upgradeStrategy: {value: {recreate: {}}},
        runtime: {
            envVars: {" A ": {value: {literal: "1"}}, B: {value: {literal: "2"}}},
            overrideCommand: [" run ", "", "  ", "--flag"],
            defaultVolume: {containerPath: " /data ", disabled: false},
            hostMounts: [{hostPath: " /srv ", containerPath: " /srv ", permission: 1}],
            crossDeploymentMounts: [{deploymentId: 4, containerPath: " /peer ", permission: 1}],
            assetMounts: [{asset: {assetId: 2, version: 1}, containerPath: " /ca.pem ", permission: 1}],
        },
    });
    const normal = normalSpec(spec);
    const c = normal.workload.value.container;
    assert.equal(c.source.value.nixImageBuild.flake, "flake.nix");
    assert.deepEqual(Object.keys(c.runtime.envVars), ["A", "B"]);
    assert.deepEqual(c.runtime.overrideCommand, ["run", "--flag"]);
    assert.equal(c.runtime.defaultVolume.containerPath, "/data");
    assert.deepEqual(c.runtime.hostMounts[0], {hostPath: "/srv", containerPath: "/srv", permission: 1});
    assert.equal(c.runtime.crossDeploymentMounts[0].containerPath, "/peer");
    assert.equal(c.runtime.assetMounts[0].containerPath, "/ca.pem");
});

test("a rollover keeps its readiness signal", () => {
    const spec = container({upgradeStrategy: {value: {rollover: {readinessSignal: {}}}}, runtime: {envVars: {}}});
    const normal = normalSpec(spec);
    assert.deepEqual(normal.workload.value.container.upgradeStrategy, {value: {rollover: {readinessSignal: {}}}});
});

test("resources that state nothing are left out, and devices are by kind with no zero count", () => {
    const resources = r => normalSpec(container({upgradeStrategy: {value: {recreate: {}}}, runtime: {envVars: {}, resources: r}})).workload.value.container.runtime.resources;
    assert.equal(resources(undefined), undefined);
    assert.equal(resources({memoryBytes: undefined, cpuMillis: undefined, cpuLimitMillis: undefined, devices: []}), undefined);
    assert.equal(resources({devices: [{kind: 1, count: 0}]}), undefined);
    assert.deepEqual(resources({cpuLimitMillis: 500}), {cpuLimitMillis: 500, devices: []});
    assert.deepEqual(resources({memoryBytes: 1 << 30, devices: [{kind: 2, count: 1}, {kind: 1, count: 2}, {kind: 3, count: 0}]}),
        {memoryBytes: 1 << 30, devices: [{kind: 1, count: 2}, {kind: 2, count: 1}]});
});

test("a stopped deployment whose version source changed states no version", () => {
    const of = (image, version, running) => ({
        id: 7, scheduling: {running},
        spec: container({source: {value: {remoteImage: {image, version}}}, upgradeStrategy: {value: {recreate: {}}}, runtime: {envVars: {}}}),
    });
    const version = (before, after) => normalDeployment(before, after).spec.workload.value.container.source.value.remoteImage.version;
    assert.equal(version(of("reg.example:5000/app:1", "1", false), of("reg.example:5000/other", "1", false)), undefined);
    assert.equal(version(of("reg.example:5000/app:1", "1", false), of("reg.example:5000/app:2", "1", false)), "1");
    assert.equal(version(of("app", "1", false), of("other", "1", true)), "1");
    assert.equal(version(undefined, of("app", "1", false)), "1");
});
