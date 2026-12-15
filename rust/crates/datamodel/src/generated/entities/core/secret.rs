// @generated from datamodel/entities/core/secret.dm. Do not edit.

use super::{FileName, NonEmptyBytes, PositiveU32, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Secret {
    pub id: u64,
    pub fs: SecretFs,
    pub space_id: Option<SpaceNumber>,
    pub sealed: Option<SealedSecret>,
    pub value: Option<NonEmptyBytes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretFs {
    pub key: FileName,
    pub directory_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SealedSecret {
    pub smk_version: PositiveU32,
    pub ciphertext: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
}
