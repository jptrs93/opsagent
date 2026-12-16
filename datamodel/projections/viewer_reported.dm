import "entities/core"
import "entities/reported"

/// Path schema for the disposable reported viewer forest. The latest
/// status is visible under its actual version. Tag 2 of each status list
/// holds a wire.ListDescriptor with the version count. Instance statuses
/// follow the owning active instance. Chunk records stay outside the view.
type ViewerReported@M {
    spaces@1: []type ReportedSpace@C21 {
        space_id@1: leaf core.Space.id
        deployments@2: []type ReportedDeployment@C22 {
            deployment_id@1: leaf core.Deployment.id
            instance_statuses@2: []type InstanceStatuses@C23 {
                instance_id@1: leaf core.Instance.id
                versions@2: []leaf reported.InstanceStatus
            }
        }
    }
    node_observed_statuses@2: []type NodeObservedStatuses@C24 {
        node_id@1: leaf core.Node.id
        versions@2: []leaf reported.NodeObservedStatus
    }
    node_reported_statuses@3: []type NodeReportedStatuses@C25 {
        node_id@1: leaf core.Node.id
        versions@2: []leaf reported.NodeReportedStatus
    }
    /// The conventions of the counts are in viewer_core.dm. A status is
    /// a version of the statuses of its instance or its node, so its counts
    /// are of versions alone. No status is reconciled against. What is left
    /// of each total is history: an earlier status of an instance that is
    /// not final, and an earlier status of a node.
    ///
    /// Count fields are numbered within ReportedCounts.
    counts@4: type ReportedCounts {
        instance_statuses@1: leaf type InstanceStatusCounts {
            total@1: u64
            /// the latest status of an instance that is not final
            latest@2: u64
            /// a status of a final instance of a deployment that is not deleted
            finalised@3: u64
            /// a status of a final instance of a deleted deployment
            deleted@4: u64
            pruned@5: u64
        }
        node_observed_statuses@2: leaf type NodeStatusCounts {
            total@1: u64
            /// the latest status of a node
            latest@2: u64
            pruned@3: u64
        }
        node_reported_statuses@3: leaf NodeStatusCounts
        /// Count a chunk as pruned when System.Prune removes its history.
        /// What is left of the total is held.
        log_chunks@4: leaf type ReportedEntityCounts {
            total@1: u64
            pruned@2: u64
        }
        deployment_metrics_chunks@5: leaf ReportedEntityCounts
        node_metrics_chunks@6: leaf ReportedEntityCounts
    }
}
