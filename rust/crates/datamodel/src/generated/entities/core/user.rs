// @generated from datamodel/entities/core/user.dm. Do not edit.

use super::NonEmptyString;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct User {
    pub redacted: crate::partitions::redacted::User,
    pub unredacted: crate::partitions::unredacted::User,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUser {
    pub id: u64,
    pub name: Option<NonEmptyString>,
    pub web_authn_id: Vec<u8>,
    pub email: Option<NonEmptyString>,
    pub password_hash: Option<NonEmptyString>,
    pub status: UserStatus,
    pub invite: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserStatus {
    Active = 1,
    UnapprovedLocked = 2,
    RecoveringLocked = 3,
    Rejected = 4,
}
