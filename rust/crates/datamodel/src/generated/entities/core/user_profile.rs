// @generated from datamodel/entities/core/user_profile.dm. Do not edit.

use super::NonEmptyString;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserProfile {
    pub redacted: crate::partitions::redacted::UserProfile,
    pub unredacted: crate::partitions::unredacted::UserProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUserProfile {
    pub user_id: u64,
    pub name: Option<NonEmptyString>,
    pub email: Option<NonEmptyString>,
}
