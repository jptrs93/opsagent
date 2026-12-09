// @generated from datamodel/entities/core/user_session.dm. Do not edit.

use super::{NonEmptyBytes, NonEmptyString};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserSession {
    pub id: u64,
    pub session_id: NonEmptyString,
    pub user_id: u64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub requesting_address: String,
    pub user_agent: String,
    pub token_hash: Option<NonEmptyBytes>,
}
