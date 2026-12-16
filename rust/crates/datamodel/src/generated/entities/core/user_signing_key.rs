// @generated from datamodel/entities/core/user_signing_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserSigningKey {
    pub id: u64,
    pub user_id: u64,
    pub user_key_id: u64,
    pub session_id: u64,
    pub public_key: [u8; 32],
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
}
