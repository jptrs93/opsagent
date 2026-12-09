// @generated from datamodel/wire/core_stream.dm. Do not edit.

use crate::generated::block;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreStreamFrame {
    pub block_seq: u64,
    pub epoch: u64,
    pub events: Option<block::StreamBlock>,
    pub core_head: block::StreamHead,
    pub reported_head_hash: [u8; 32],
    pub signature: Vec<u8>,
}
