// @generated from datamodel/entities/reported/log_chunk.dm. Do not edit.

use super::{ChunkBytes, ChunkLocation, ChunkRows};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogChunk {
    pub redacted: crate::partitions::redacted::LogChunk,
    pub unredacted: crate::partitions::unredacted::LogChunk,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalLogChunk {
    pub id: u64,
    pub deployment_id: u64,
    pub node_id: u64,
    pub day: u32,
    pub level: u32,
    pub seq: i64,
    pub min_time: i64,
    pub max_time: i64,
    pub row_count: ChunkRows,
    pub size_bytes: ChunkBytes,
    pub sha256: [u8; 32],
    pub location: ChunkLocation,
}
