import test from "node:test";
import assert from "node:assert/strict";
import {
    draftFromPolicy,
    draftPolicy,
    draftProblems,
    draftSentence,
    formatPorts,
    makePeer,
    newPolicyDraft,
    parsePorts,
    peerRef,
    policiesForDeployment,
    resolvePolicyPeer,
    PEER_KIND_DEPLOYMENT,
    PEER_KIND_SPACE,
    PORTS_ALL,
    PORTS_SOME,
    PROTOCOL_TCP,
    PROTOCOL_UDP,
} from "./networkPolicies.js";

const spaces = [{id: 1, name: "global"}, {id: 2, name: "staging"}];
const deployments = [{config: {deployment: {id: 7, name: "api", spaceId: 2}, meta: {version: 1}}}];
const spacePeer = spaceId => ({target: {value: {space: {spaceId}}}});
const deploymentPeer = deploymentId => ({target: {value: {deployment: {deploymentId}}}});

test("peerRef and makePeer round trip the peer oneof", () => {
    assert.deepEqual(peerRef(spacePeer(2)), {kind: PEER_KIND_SPACE, id: 2});
    assert.deepEqual(peerRef(deploymentPeer(7)), {kind: PEER_KIND_DEPLOYMENT, id: 7});
    assert.deepEqual(peerRef({}), {kind: 0, id: 0});
    assert.deepEqual(makePeer(PEER_KIND_SPACE, "2"), spacePeer(2));
    assert.deepEqual(makePeer(PEER_KIND_DEPLOYMENT, 7), deploymentPeer(7));
});

test("resolvePolicyPeer resolves spaces and deployments", () => {
    const space = resolvePolicyPeer(spacePeer(2), spaces, deployments);
    assert.equal(space.label, "space staging");
    assert.equal(space.spaceId, 2);
    assert.equal(space.dangling, false);

    const dep = resolvePolicyPeer(deploymentPeer(7), spaces, deployments);
    assert.equal(dep.label, "api");
    assert.equal(dep.spaceId, 2);

    const dangling = resolvePolicyPeer(deploymentPeer(99), spaces, deployments);
    assert.equal(dangling.dangling, true);
    assert.equal(dangling.label, "deployment #99");
});

test("parsePorts round trips through formatPorts", () => {
    const {ports, error} = parsePorts("tcp/443, udp/1000-2000");
    assert.equal(error, undefined);
    assert.deepEqual(ports, [
        {protocol: PROTOCOL_TCP, range: {start: 443, end: 443}},
        {protocol: PROTOCOL_UDP, range: {start: 1000, end: 2000}},
    ]);
    assert.equal(formatPorts(ports), "tcp/443, udp/1000-2000");
    assert.equal(formatPorts([]), "all ports");
});

test("parsePorts rejects malformed entries", () => {
    assert.ok(parsePorts("sctp/9").error);
    assert.ok(parsePorts("tcp/0").error);
    assert.ok(parsePorts("tcp/70000").error);
    assert.ok(parsePorts("udp/2000-1000").error);
    assert.deepEqual(parsePorts("  ").ports, []);
});

test("policiesForDeployment classifies roles", () => {
    const policies = [
        {id: 1, source: spacePeer(1), destination: deploymentPeer(7)},
        {id: 2, source: deploymentPeer(7), destination: spacePeer(1)},
        {id: 3, source: spacePeer(1), destination: spacePeer(2)},
        {id: 4, source: spacePeer(5), destination: spacePeer(6)},
    ];
    const matches = policiesForDeployment(policies, 7, 2);
    assert.deepEqual(matches.map((m) => [m.policy.id, m.role]), [
        [1, "inbound"],
        [2, "outbound"],
        [3, "inbound"],
    ]);
});

test("a new draft names no peer and allows every port", () => {
    const draft = newPolicyDraft();
    assert.deepEqual(draftProblems(draft), ["Choose a source.", "Choose a destination."]);
    assert.equal(draftSentence(draft, spaces, deployments), "Allow … to reach … on every port");
});

test("a draft states the policy it reads as", () => {
    const draft = {...newPolicyDraft(), sourceId: 1, destinationKind: PEER_KIND_DEPLOYMENT, destinationId: 7, portsMode: PORTS_SOME, portsText: "tcp/443, udp/1000-2000"};
    assert.deepEqual(draftProblems(draft), []);
    assert.equal(draftSentence(draft, spaces, deployments), "Allow every deployment of space global to reach deployment api on tcp/443, udp/1000-2000");
    assert.deepEqual(draftPolicy(draft), {
        action: 1,
        source: spacePeer(1),
        destination: deploymentPeer(7),
        ports: [{protocol: PROTOCOL_TCP, range: {start: 443, end: 443}}, {protocol: PROTOCOL_UDP, range: {start: 1000, end: 2000}}],
    });
    assert.deepEqual(draftPolicy({...draft, portsMode: PORTS_ALL}).ports, []);
});

test("a draft with named ports needs one that parses", () => {
    const draft = {...newPolicyDraft(), sourceId: 1, destinationId: 2, portsMode: PORTS_SOME};
    assert.deepEqual(draftProblems(draft), ["Name a port, such as tcp/443."]);
    assert.equal(draftProblems({...draft, portsText: "http"}).length, 1);
    assert.equal(draftSentence({...draft, portsText: "http"}, spaces, deployments), "Allow every deployment of space global to reach every deployment of space staging on …");
});

test("the draft of a policy keeps its peers and ports", () => {
    const policy = {source: spacePeer(2), destination: deploymentPeer(7), ports: [{protocol: PROTOCOL_TCP, range: {start: 80, end: 80}}]};
    assert.deepEqual(draftFromPolicy(policy, spaces), {
        sourceKind: PEER_KIND_SPACE, sourceId: 2, destinationKind: PEER_KIND_DEPLOYMENT, destinationId: 7, portsMode: PORTS_SOME, portsText: "tcp/80",
    });
    assert.equal(draftFromPolicy({source: spacePeer(9), destination: spacePeer(1), ports: []}, spaces).sourceId, null);
    assert.equal(draftFromPolicy({source: spacePeer(9), destination: spacePeer(1), ports: []}, spaces).portsMode, PORTS_ALL);
});
