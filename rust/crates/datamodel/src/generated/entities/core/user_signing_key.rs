// @generated from datamodel/entities/core/user_signing_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserSigningKey {
    pub id: u64,
    pub user_id: u64,
    pub user_key_id: u64,
    pub public_key: [u8; 32],
    pub lifetime: i64,
    pub status: UserSigningKeyStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserSigningKeyStatus {
    Active = 1,
    Revoked = 2,
}
