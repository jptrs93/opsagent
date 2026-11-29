import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// The state tree of the node-reported stream: a direct translation of the
// status and chunk entities of the core module. It holds the newest status of
// each instance and node. The history of a status is the stream's log and is
// not in the tree. The conventions are those of core_state_tree.dm.
//
// A leaf here has no wrapper. A status is reported by a node and holds that
// node's own clock in updated_at.
//
// A status is under the space of its instance, which does not change.
//       [2, 7, 90]              spaces, space 7, instance 90
//       [3, 12]                 node_statuses, node 12

type ReportedStateTree mat {
    // the state root of the node-reported stream
    hash@1: [32]u8
    spaces@2: type ReportedSpacesBranch {
        hash@2: [32]u8
        spaces@4: []type ReportedSpaceBranch {
            space_id@1: core.Space.id
            hash@2: [32]u8
            instance_statuses@4: []type InstanceStatusLeaf {
                instance_id@1: core.ScheduledInstance.id
                hash@2: [32]u8
                status@4: core.ScheduledInstanceStatus
            }
        }
    }
    node_statuses@3: type NodeStatusesBranch {
        hash@2: [32]u8
        nodes@4: []type NodeStatusLeaf {
            node_id@1: core.Node.id
            hash@2: [32]u8
            status@4: core.NodeStatus
        }
    }
    log_chunks@4: type LogChunksBranch {
        hash@2: [32]u8
        chunks@4: []type LogChunkLeaf {
            chunk_id@1: core.LogChunk.id
            hash@2: [32]u8
            chunk@4: core.LogChunk
        }
    }
    deployment_metrics_chunks@5: type DeploymentMetricsChunksBranch {
        hash@2: [32]u8
        chunks@4: []type DeploymentMetricsChunkLeaf {
            chunk_id@1: core.DeploymentMetricsChunk.id
            hash@2: [32]u8
            chunk@4: core.DeploymentMetricsChunk
        }
    }
    node_metrics_chunks@6: type NodeMetricsChunksBranch {
        hash@2: [32]u8
        chunks@4: []type NodeMetricsChunkLeaf {
            chunk_id@1: core.NodeMetricsChunk.id
            hash@2: [32]u8
            chunk@4: core.NodeMetricsChunk
        }
    }
}
