// @generated from datamodel/entities/core/asset.dm. Do not edit.

use super::SpaceNumber;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Asset {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub content_id: u64,
}
