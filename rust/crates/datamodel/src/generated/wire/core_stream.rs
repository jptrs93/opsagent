// Wire shapes from datamodel/wire/core_stream.dm.
use crate::generated::block;
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreStreamFrame {
    pub block_seq: u64,
    pub epoch: u64,
    pub events: Vec<CoreEvent>,
    pub core_head: block::StreamHead,
    pub reported_head_hash: [u8; 32],
    pub signature: Vec<u8>,
    pub time: i64,
    pub write_seq: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreEvent {
    pub header: block::EventHeader,
    pub mutations: Vec<CoreMutation>,
    pub signature: Option<Vec<u8>>,
    pub write_seq: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreMutation {
    pub header: block::MutationHeader,
    pub unredacted: Option<Vec<u8>>,
    pub commitments: Vec<[u8; 32]>,
}
