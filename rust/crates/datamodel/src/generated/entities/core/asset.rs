// @generated from datamodel/entities/core/asset.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Asset {
    pub redacted: crate::partitions::redacted::Asset,
    pub unredacted: crate::partitions::unredacted::Asset,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAsset {
    pub id: u64,
    pub key: FileName,
    pub space_id: SpaceNumber,
    pub content_id: u64,
    pub directory_id: Option<u64>,
}
