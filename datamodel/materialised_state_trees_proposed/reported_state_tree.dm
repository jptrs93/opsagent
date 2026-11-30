import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// The state tree of the node-reported stream: a direct translation of the
// status and chunk entities of the core module. It holds the newest status of
// each instance and node. The history of a status is the stream's log and is
// not in the tree. The conventions are those of core_state_tree.dm.
//
// An entity here is held without a wrapper. A status is reported by a node
// and holds that node's own clock in updated_at.
//
// A status is under the deployment of its instance, as the instance is in
// the core tree.

type ReportedStateTree mat {
    spaces@1: []type ReportedSpace {
        space_id@1: leaf core.Space.id
        deployments@2: []type ReportedDeployment {
            deployment_id@1: leaf core.Deployment.id
            instance_statuses@2: []leaf core.InstanceStatus
        }
    }
    node_statuses@2: []leaf core.NodeStatus
    log_chunks@3: []leaf core.LogChunk
    deployment_metrics_chunks@4: []leaf core.DeploymentMetricsChunk
    node_metrics_chunks@5: []leaf core.NodeMetricsChunk
}
