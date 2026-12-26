// @generated from datamodel/entities/reported/user_session.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserSession {
    pub redacted: crate::partitions::redacted::UserSession,
    pub unredacted: crate::partitions::unredacted::UserSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUserSession {
    pub id: u64,
    pub session_id: core::NonEmptyString,
    pub user_id: u64,
    pub lifetime: i64,
    pub status: UserSessionStatus,
    pub requesting_address: String,
    pub user_agent: String,
    pub token_hash: Option<core::NonEmptyBytes>,
    pub user_key_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserSessionStatus {
    Active = 1,
    Revoked = 2,
}
