// @generated from datamodel/entities/core/root_key.dm. Do not edit.

use super::{NonEmptyBytes, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootKey {
    pub id: u64,
    pub smk_version: PositiveU32,
    pub wrapped_smk: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
    pub kdf_salt: NonEmptyBytes,
    pub revoked_at: Option<i64>,
}
