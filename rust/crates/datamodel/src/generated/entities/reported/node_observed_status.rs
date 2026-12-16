// @generated from datamodel/entities/reported/node_observed_status.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeObservedStatus {
    pub redacted: crate::partitions::redacted::NodeObservedStatus,
    pub unredacted: crate::partitions::unredacted::NodeObservedStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNodeObservedStatus {
    pub node_id: u64,
    pub updated_at: i64,
    pub is_connected: bool,
    pub last_connected_at: Option<i64>,
    pub remote_address: String,
}
