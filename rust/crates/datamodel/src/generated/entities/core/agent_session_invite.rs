// @generated from datamodel/entities/core/agent_session_invite.dm. Do not edit.

use super::PositiveU32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSessionInvite {
    pub id: u64,
    pub label: String,
    pub max_uses: Option<PositiveU32>,
    pub uses: u32,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub user_id: u64,
    pub link_key: String,
}
