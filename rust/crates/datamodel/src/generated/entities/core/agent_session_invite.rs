// @generated from datamodel/entities/core/agent_session_invite.dm. Do not edit.

use super::{Label, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSessionInvite {
    pub redacted: crate::partitions::redacted::AgentSessionInvite,
    pub unredacted: crate::partitions::unredacted::AgentSessionInvite,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAgentSessionInvite {
    pub id: u64,
    pub label: Option<Label>,
    pub max_uses: Option<PositiveU32>,
    pub uses: u32,
    pub expires_at: i64,
    pub status: AgentSessionInviteStatus,
    pub user_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AgentSessionInviteStatus {
    Active = 1,
    Revoked = 2,
}
