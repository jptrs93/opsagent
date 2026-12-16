// @generated from datamodel/entities/reported/node_metrics_chunk.dm. Do not edit.

use super::{ChunkBytes, ChunkLocation, ChunkRows};

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeMetricsChunk {
    pub redacted: crate::partitions::redacted::NodeMetricsChunk,
    pub unredacted: crate::partitions::unredacted::NodeMetricsChunk,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNodeMetricsChunk {
    pub id: u64,
    pub node_id: u64,
    pub day: u32,
    pub seq: core::PositiveU32,
    pub min_time: i64,
    pub max_time: i64,
    pub row_count: ChunkRows,
    pub size_bytes: ChunkBytes,
    pub sha256: [u8; 32],
    pub location: ChunkLocation,
}
