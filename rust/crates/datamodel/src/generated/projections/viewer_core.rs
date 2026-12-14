// @generated from datamodel/projections/viewer_core.dm. Do not edit.

use crate::generated::materialised::WriteMetadata;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wrapper<T> {
    pub metadata: WriteMetadata,
    pub value: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentCounts {
    pub total: u64,
    pub reconciling: u64,
    pub deleted: u64,
    pub pruned: u64,
    pub versions_total: u64,
    pub versions_reconciling: u64,
    pub versions_deleted: u64,
    pub versions_pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceCounts {
    pub total: u64,
    pub reconciling: u64,
    pub finalised: u64,
    pub deleted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeCounts {
    pub total: u64,
    pub reconciling: u64,
    pub evicted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ValueCounts {
    pub total: u64,
    pub reconciling: u64,
    pub pruned: u64,
    pub versions_total: u64,
    pub versions_reconciling: u64,
    pub versions_pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReconcilingEntityCounts {
    pub total: u64,
    pub reconciling: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreEntityCounts {
    pub total: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetView {
    pub asset: crate::entities::core::Asset,
    pub sha256: [u8; 32],
    pub size_bytes: u64,
}
