// @generated from datamodel/entities/core/user.dm. Do not edit.

use super::{NonEmptyBytes, NonEmptyString};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct User {
    pub redacted: crate::partitions::redacted::User,
    pub unredacted: crate::partitions::unredacted::User,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUser {
    pub id: u64,
    pub name: Option<NonEmptyString>,
    pub authentication: UserAuthentication,
    pub email: Option<NonEmptyString>,
    pub password_hash: Option<NonEmptyString>,
    pub status: UserStatus,
    pub invite: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebAuthnCredential {
    pub id: NonEmptyBytes,
    pub data: NonEmptyBytes,
    pub label: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserAuthentication {
    pub web_authn_id: Vec<u8>,
    pub credentials: Vec<WebAuthnCredential>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserStatus {
    Active = 1,
    UnapprovedLocked = 2,
    RecoveringLocked = 3,
    Rejected = 4,
}
