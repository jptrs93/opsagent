// @generated from datamodel/entities/core/node_invite.dm. Do not edit.

use super::{Label, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeInvite {
    pub redacted: crate::partitions::redacted::NodeInvite,
    pub unredacted: crate::partitions::unredacted::NodeInvite,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNodeInvite {
    pub id: u64,
    pub label: Option<Label>,
    pub max_uses: Option<PositiveU32>,
    pub uses: u32,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub link_key: String,
}
