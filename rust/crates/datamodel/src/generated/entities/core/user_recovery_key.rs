// @generated from datamodel/entities/core/user_recovery_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserRecoveryKey {
    pub id: u64,
    pub recovery_id: u64,
    pub issuer_signing_key_id: u64,
    pub public_key: [u8; 32],
    pub target_user_id: u64,
}
