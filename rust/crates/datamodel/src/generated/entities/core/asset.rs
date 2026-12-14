// @generated from datamodel/entities/core/asset.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Asset {
    pub id: u64,
    pub fs: AssetFs,
    pub space_id: SpaceNumber,
    pub content_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetFs {
    pub key: FileName,
    pub directory_id: Option<u64>,
}
