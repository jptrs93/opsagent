import "entities/core"
import "entities/reported"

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
// (wire/block_frame.dm). Tag 2 of InstanceStatuses, of NodeObservedStatuses
// and of NodeReportedStatuses is that descriptor in a frame.
//
// A node has two lists of statuses: those the primary observed of it and
// those it stated of its reconciliation.
//
// An entity here is held without a wrapper. A status of an instance and a
// status the primary observed hold in updated_at the time they were
// observed, which orders nothing.
//
// A status is under the deployment of its instance, as the instance is in
// the core tree.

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
    node_observed_statuses@2: []type NodeObservedStatuses@C24 {
        reserve @2
        node_id@1: leaf core.Node.id
        versions@3: []leaf reported.NodeObservedStatus
    }
    node_reported_statuses@8: []type NodeReportedStatuses@C44 {
        reserve @2
        node_id@1: leaf core.Node.id
        versions@3: []leaf reported.NodeReportedStatus
    }
    log_chunks@3: []leaf reported.LogChunk
    deployment_metrics_chunks@4: []leaf reported.DeploymentMetricsChunk
    node_metrics_chunks@5: []leaf reported.NodeMetricsChunk
    // The conventions of the counts are in core_state_tree.dm. A status is
    // a version of the statuses of its instance or its node, so its counts
    // are of versions alone. No status is reconciled against. What is left
    // of each total is history: an earlier status of an instance that is
    // not final, and an earlier status of a node.
    //
    // The tag of a field is the number of its entity type on the wire.
    counts@7: type ReportedCounts {
        instance_statuses@16: leaf type InstanceStatusCounts {
            total@1: u64
            // the latest status of an instance that is not final
            latest@2: u64
            // a status of a final instance of a deployment that is not deleted
            finalised@3: u64
            // a status of a final instance of a deleted deployment
            deleted@4: u64
            pruned@5: u64
        }
        node_observed_statuses@17: leaf type NodeStatusCounts {
            total@1: u64
            // the latest status of a node
            latest@2: u64
            pruned@3: u64
        }
        node_reported_statuses@32: leaf NodeStatusCounts
        // A chunk record, held until its delete prunes it. What is left of the
        // total is held. The type is the tree's own: the core tree declares one
        // of the same fields.
        log_chunks@24: leaf type ReportedEntityCounts {
            total@1: u64
            pruned@2: u64
        }
        deployment_metrics_chunks@25: leaf ReportedEntityCounts
        node_metrics_chunks@26: leaf ReportedEntityCounts
    }
}
