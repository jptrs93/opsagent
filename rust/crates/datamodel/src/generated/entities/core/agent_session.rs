// @generated from datamodel/entities/core/agent_session.dm. Do not edit.

use super::{NonEmptyBytes, NonEmptyString};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSession {
    pub id: u64,
    pub session_id: NonEmptyString,
    pub user_id: u64,
    pub status: AgentSessionStatus,
    pub approved_at: Option<i64>,
    pub requesting_address: String,
    pub approval_code: Option<NonEmptyString>,
    pub token: Option<AgentToken>,
    pub invite: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AgentSessionStatus {
    Pending = 1,
    Approved = 2,
    Rejected = 3,
    Revoked = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentToken {
    pub hash: Option<NonEmptyBytes>,
    pub prefix: NonEmptyString,
    pub expires_at: i64,
}
