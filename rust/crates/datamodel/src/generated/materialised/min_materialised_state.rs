// @generated from datamodel/materialised/min_materialised_state.dm. Do not edit.

use super::{CoreStateTree, ReportedStateTree};
use crate::generated::block;
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct State {
    pub core: CoreStateTree,
    pub reported: ReportedStateTree,
    pub block: BlockMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockMeta {
    pub block_seq: core::PositiveU64,
    pub epoch: u64,
    pub time: i64,
    pub seal: block::BlockSeal,
}
