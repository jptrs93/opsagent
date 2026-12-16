// @generated from datamodel/entities/core/user_invite_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserInviteKey {
    pub id: u64,
    pub invite_id: u64,
    pub issuer_signing_key_id: u64,
    pub public_key: [u8; 32],
}
