// @generated from datamodel/entities/core/user_recovery.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserRecovery {
    pub id: u64,
    pub user_id: u64,
    pub expires_at: i64,
    pub status: UserRecoveryStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserRecoveryStatus {
    Active = 1,
    Revoked = 2,
    Redeemed = 3,
}
