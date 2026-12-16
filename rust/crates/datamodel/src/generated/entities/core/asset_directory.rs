// @generated from datamodel/entities/core/asset_directory.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetDirectory {
    pub redacted: crate::partitions::redacted::AssetDirectory,
    pub unredacted: crate::partitions::unredacted::AssetDirectory,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAssetDirectory {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub key: FileName,
    pub parent_id: Option<u64>,
}
