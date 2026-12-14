// The agent and the proxy of a node, which are no deployments: their logs
// are read by the node and the component, and the proxy reports its metrics
// as deployment 1 of its node. A page that lists deployments lists them
// beside the deployments, as items with a negative id that no deployment has.

export const NODE_COMPONENT_AGENT = 1;
export const NODE_COMPONENT_NET = 2;
export const NETPROXY_DEPLOYMENT_ID = 1;

export const COMPONENT_NAMES = {[NODE_COMPONENT_AGENT]: "opendeploy-agent", [NODE_COMPONENT_NET]: "opendeploy-proxy"};

export const componentTargetId = (nodeId, component) => -(Number(nodeId) * 4 + component);

// componentTarget is the node and the component of a target id, or null for
// the id of a deployment.
export function componentTarget(id) {
    const n = Number(id || 0);
    if (n >= 0) return null;
    return {nodeId: Math.floor(-n / 4), component: -n % 4};
}

// nodeComponentItems is an item in the shape of a deployment row for the
// agent and the proxy of each node that is not evicted, in the system space.
export const nodeComponentItems = (machines) => (machines || []).filter(machine => !machine.evicted).flatMap(machine =>
    [NODE_COMPONENT_AGENT, NODE_COMPONENT_NET].map(component => ({
        nodeComponent: component,
        nodeId: machine.id,
        config: {deployment: {
            id: componentTargetId(machine.id, component),
            name: COMPONENT_NAMES[component],
            spaceId: 0,
            scheduling: {placement: {value: {dedicatedNodes: {nodes: [machine.id]}}}},
        }},
    })));
