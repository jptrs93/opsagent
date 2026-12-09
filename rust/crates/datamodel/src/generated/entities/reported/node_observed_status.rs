// @generated from datamodel/entities/reported/node_observed_status.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeObservedStatus {
    pub node_id: u64,
    pub updated_at: i64,
    pub is_connected: bool,
    pub last_connected_at: Option<i64>,
    pub remote_address: String,
}
