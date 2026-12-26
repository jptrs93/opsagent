// @generated from datamodel/entities/core/user_key.dm. Do not edit.

use super::NonEmptyBytes;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserKey {
    pub id: u64,
    pub user_id: u64,
    pub material: UserKeyMaterial,
    pub status: UserKeyStatus,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UserKeyMaterial {
    WebAuthnKey(WebAuthnKey),
    ExternalSigningKey(ExternalSigningKey),
    P256SigningKey(P256SigningKey),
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct P256SigningKey {
    pub public_key: [u8; 65],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UserKeyStatus {
    Active = 1,
    Revoked = 2,
}
