// @generated from datamodel/entities/reported/chunk_location.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkLocation {
    pub local: bool,
    pub archive: Option<ChunkArchive>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkArchive {
    pub settings_version: core::PositiveU32,
}
