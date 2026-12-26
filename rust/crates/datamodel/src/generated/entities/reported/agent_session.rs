// @generated from datamodel/entities/reported/agent_session.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSession {
    pub redacted: crate::partitions::redacted::AgentSession,
    pub unredacted: crate::partitions::unredacted::AgentSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAgentSession {
    pub id: u64,
    pub session_id: core::NonEmptyString,
    pub user_id: u64,
    pub status: AgentSessionStatus,
    pub requesting_address: String,
    pub approval_code: Option<core::NonEmptyString>,
    pub token: Option<AgentToken>,
    pub invite: Option<u64>,
    pub requested_signing_key: Option<[u8; 32]>,
    pub signing_key_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AgentSessionStatus {
    Pending = 1,
    Approved = 2,
    Rejected = 3,
    Revoked = 4,
    Active = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentToken {
    pub hash: Option<core::NonEmptyBytes>,
    pub prefix: core::NonEmptyString,
    pub lifetime: i64,
}
