// @generated from datamodel/storage/chunk_table.dm. Do not edit.

use super::{NodeRef, PageNumber};
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkTableNode {
    pub body: ChunkTableNodeBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChunkTableNodeBody {
    InnerNode(InnerNode),
    LeafNode(LeafNode),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InnerNode {
    pub children: Vec<ChildNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChildNode {
    pub first_seq: core::PositiveU64,
    pub node: NodeRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LeafNode {
    pub chunks: Vec<ChunkEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkEntry {
    pub seq: core::PositiveU64,
    pub scheme: ChunkScheme,
    pub elements: core::PositiveU32,
    pub byte_length: core::PositiveU64,
    pub hash: [u8; 32],
    pub pages: Vec<PageRun>,
    pub key_range: Option<KeyRange>,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PageRun {
    pub first: PageNumber,
    pub count: core::PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyRange {
    pub first: ElementKey,
    pub last: ElementKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ElementKey {
    pub entity_id: u64,
    pub version: core::PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ChunkScheme {
    Plain = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainChunk {
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Element {
    pub key: ElementKey,
    pub metadata: core::NonEmptyBytes,
    pub value: Option<core::NonEmptyBytes>,
}
