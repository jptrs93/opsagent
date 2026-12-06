import "core"
import "reported"

// Built without hashes, signatures or scope by interest; the built trees are
// in docs/engineering/api.md and what remains in
// docs/future-work/entity-state-trees.md.
//
// The state tree of the node-reported stream: a direct translation of the
// entities of the reported module. A status is a versioned entity: each
// status an instance or a node had is a version of its statuses, numbered
// from 1 with no gap in the order the node reported them, and the latest
// version is the status. The tree holds every version. No rule prunes one.
// A status reported for an instance the core tree does not hold is not
// taken. The conventions are those of core_state_tree.dm.
//
// The view state of the statuses of an instance or a node is the latest
// version. A frame for a viewer carries it with a descriptor of the list
// (wire/block_frame.dm). Tag 2 of InstanceStatuses and of NodeStatuses is
// that descriptor in a frame.
//
// An entity here is held without a wrapper. A status is reported by a node
// and holds in updated_at the time that node observed it, which orders
// nothing.
//
// A status is under the deployment of its instance, as the instance is in
// the core tree.

// The conventions of the counts are in core_state_tree.dm. A status is a version of the statuses of its instance
// or its node, so its counts are of versions alone. No status is
// reconciled against. What is left of each total is history: an earlier
// status of an instance that is not final, and an earlier status of a
// node.

type InstanceStatusCounts {
    total@1: u64
    // the latest status of an instance that is not final
    latest@2: u64
    // a status of a final instance of a deployment that is not deleted
    finalised@3: u64
    // a status of a final instance of a deleted deployment
    deleted@4: u64
    pruned@5: u64
}

type NodeStatusCounts {
    total@1: u64
    // the latest status of a node
    latest@2: u64
    pruned@3: u64
}

type ReportedStateTree@M {
    reserve @6
    spaces@1: []type ReportedSpace@C21 {
        space_id@1: leaf core.Space.id
        deployments@2: []type ReportedDeployment@C22 {
            reserve @3
            deployment_id@1: leaf core.Deployment.id
            instance_statuses@2: []type InstanceStatuses@C23 {
                reserve @2
                instance_id@1: leaf core.Instance.id
                versions@3: []leaf reported.InstanceStatus
            }
        }
    }
    node_statuses@2: []type NodeStatuses@C24 {
        reserve @2
        node_id@1: leaf core.Node.id
        versions@3: []leaf reported.NodeStatus
    }
    log_chunks@3: []leaf reported.LogChunk
    deployment_metrics_chunks@4: []leaf reported.DeploymentMetricsChunk
    node_metrics_chunks@5: []leaf reported.NodeMetricsChunk
    // The tag of a field is the number of its entity type on the wire.
    counts@7: type ReportedCounts {
        instance_statuses@16: leaf InstanceStatusCounts
        node_statuses@17: leaf NodeStatusCounts
        log_chunks@24: leaf EntityCounts
        deployment_metrics_chunks@25: leaf EntityCounts
        node_metrics_chunks@26: leaf EntityCounts
    }
}
