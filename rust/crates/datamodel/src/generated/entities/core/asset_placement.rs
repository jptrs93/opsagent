// @generated from datamodel/entities/core/asset_placement.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetPlacement {
    pub redacted: crate::partitions::redacted::AssetPlacement,
    pub unredacted: crate::partitions::unredacted::AssetPlacement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAssetPlacement {
    pub asset_id: u64,
    pub space_id: SpaceNumber,
    pub key: FileName,
    pub directory_id: Option<u64>,
}
