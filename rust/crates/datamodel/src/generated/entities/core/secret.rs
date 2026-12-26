// @generated from datamodel/entities/core/secret.dm. Do not edit.

use super::{FileName, NonEmptyBytes, PositiveU32, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Secret {
    pub redacted: crate::partitions::redacted::Secret,
    pub unredacted: crate::partitions::unredacted::Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalSecret {
    pub id: u64,
    pub key: FileName,
    pub space_id: Option<SpaceNumber>,
    pub sealed: Option<CustodialSealed>,
    pub directory_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GuardSeal {
    pub guard_key_version: PositiveU32,
    pub ciphertext: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodialSealed {
    pub key_id: u64,
    pub encrypted_value: NonEmptyBytes,
    pub wrap_hash: [u8; 32],
    pub sealed_dek_wrap: GuardSeal,
}
