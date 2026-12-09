// @generated from datamodel/materialised/reported_state_tree.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::entities::reported;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedStateTree {
    pub spaces: Vec<ReportedSpace>,
    pub node_observed_statuses: Vec<NodeObservedStatuses>,
    pub node_reported_statuses: Vec<NodeReportedStatuses>,
    pub log_chunks: Vec<reported::LogChunk>,
    pub deployment_metrics_chunks: Vec<reported::DeploymentMetricsChunk>,
    pub node_metrics_chunks: Vec<reported::NodeMetricsChunk>,
    pub counts: ReportedCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedSpace {
    pub space_id: core::SpaceNumber,
    pub deployments: Vec<ReportedDeployment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedDeployment {
    pub deployment_id: u64,
    pub instance_statuses: Vec<InstanceStatuses>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceStatuses {
    pub instance_id: u64,
    pub versions: Vec<reported::InstanceStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeObservedStatuses {
    pub node_id: u64,
    pub versions: Vec<reported::NodeObservedStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeReportedStatuses {
    pub node_id: u64,
    pub versions: Vec<reported::NodeReportedStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedCounts {
    pub instance_statuses: InstanceStatusCounts,
    pub node_observed_statuses: NodeStatusCounts,
    pub node_reported_statuses: NodeStatusCounts,
    pub log_chunks: ReportedEntityCounts,
    pub deployment_metrics_chunks: ReportedEntityCounts,
    pub node_metrics_chunks: ReportedEntityCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceStatusCounts {
    pub total: u64,
    pub latest: u64,
    pub finalised: u64,
    pub deleted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeStatusCounts {
    pub total: u64,
    pub latest: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedEntityCounts {
    pub total: u64,
    pub pruned: u64,
}
