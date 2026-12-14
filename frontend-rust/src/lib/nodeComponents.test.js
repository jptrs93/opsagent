import {test} from "node:test";
import assert from "node:assert/strict";
import {componentTarget, componentTargetId, nodeComponentItems, NODE_COMPONENT_AGENT, NODE_COMPONENT_NET} from "./nodeComponents.js";
import {deploymentChoices} from "./deploymentChoices.js";

test("a target id gives back its node and component, and a deployment id gives none", () => {
    assert.deepEqual(componentTarget(componentTargetId(7, NODE_COMPONENT_NET)), {nodeId: 7, component: NODE_COMPONENT_NET});
    assert.deepEqual(componentTarget(componentTargetId(1, NODE_COMPONENT_AGENT)), {nodeId: 1, component: NODE_COMPONENT_AGENT});
    assert.equal(componentTarget(12), null);
});

test("each node that is not evicted gives an agent and a proxy, named by its node in the choices", () => {
    const machines = [{id: 1, name: "primary"}, {id: 2, name: "worker"}, {id: 3, name: "gone", evicted: true}];
    const items = nodeComponentItems(machines);
    assert.equal(items.length, 4);
    const choices = deploymentChoices(items, [{id: 0, name: "_system"}], machines);
    assert.deepEqual(choices.map(c => [c.name, c.detail]), [
        ["opendeploy-agent", "primary"], ["opendeploy-agent", "worker"],
        ["opendeploy-proxy", "primary"], ["opendeploy-proxy", "worker"],
    ]);
});
