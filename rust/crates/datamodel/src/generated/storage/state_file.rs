// @generated from datamodel/storage/state_file.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::materialised;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageNumber(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootSlot {
    pub root: Root,
    pub hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Root {
    pub root_seq: core::PositiveU64,
    pub format: u32,
    pub page_size: core::PositiveU32,
    pub block: materialised::BlockMeta,
    pub versions: Vec<VersionRange>,
    pub core: Vec<Series>,
    pub reported: Vec<Series>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionRange {
    pub first_block: core::PositiveU64,
    pub data_model_version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Series {
    pub entity_type: u32,
    pub group_hash: core::NonEmptyBytes,
    pub elements: core::PositiveU64,
    pub last_chunk_seq: core::PositiveU64,
    pub table: NodeRef,
    pub levels: core::PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeRef {
    pub page: PageNumber,
    pub hash: [u8; 32],
}
