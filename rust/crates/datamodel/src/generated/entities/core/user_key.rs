// @generated from datamodel/entities/core/user_key.dm. Do not edit.

use super::NonEmptyBytes;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserKey {
    pub id: u64,
    pub user_id: u64,
    pub material: UserKeyMaterial,
    pub revoked_at: Option<i64>,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UserKeyMaterial {
    WebAuthnKey(WebAuthnKey),
    ExternalSigningKey(ExternalSigningKey),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebAuthnKey {
    pub credential_id: NonEmptyBytes,
    pub public_key: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExternalSigningKey {
    pub public_key: [u8; 32],
}
