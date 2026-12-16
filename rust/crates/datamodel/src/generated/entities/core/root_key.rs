// @generated from datamodel/entities/core/root_key.dm. Do not edit.

use super::NonEmptyBytes;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootKey {
    pub id: u64,
    pub kdf_salt: NonEmptyBytes,
    pub recovery_public_key: WrapKey,
    pub smk_recovery: SmkRecovery,
    pub revoked_at: Option<i64>,
    pub signing_public_key: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrapKey {
    pub scheme: RecoveryScheme,
    pub public_key: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SymmetricWrap {
    pub nonce: NonEmptyBytes,
    pub ciphertext: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AsymmetricWrap {
    pub encapsulation: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
    pub ciphertext: NonEmptyBytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SmkRecovery {
    Symmetric = 1,
    Asymmetric = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum RecoveryScheme {
    MlKem768 = 1,
    HpkeX25519 = 2,
}
