// @generated from datamodel/block/outer_block.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OuterHeader {
    pub entries: Vec<OuterEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OuterEntry {
    pub tenant: [u8; 32],
    pub block_seq: u64,
}
