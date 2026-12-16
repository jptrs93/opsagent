// @generated from datamodel/entities/core/user_recovery.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserRecovery {
    pub redacted: crate::partitions::redacted::UserRecovery,
    pub unredacted: crate::partitions::unredacted::UserRecovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUserRecovery {
    pub id: u64,
    pub user_id: u64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub redeemed_at: Option<i64>,
    pub link_key: String,
}
