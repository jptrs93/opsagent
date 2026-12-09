// @generated from datamodel/entities/core/asset.dm. Do not edit.

use super::{FileName, NonEmptyString, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Asset {
    pub id: u64,
    pub fs: AssetFs,
    pub space_id: SpaceNumber,
    pub size_bytes: u64,
    pub sha256: [u8; 32],
    pub storage_key: NonEmptyString,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetFs {
    pub key: FileName,
    pub directory_id: Option<u64>,
}
