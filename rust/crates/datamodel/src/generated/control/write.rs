// @generated from datamodel/control/write.dm. Do not edit.

use super::ControlMutation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ControlOperation {
    EntityWrites = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlChanges {
    pub mutations: Vec<ControlMutation>,
    pub effects: Option<[u8; 32]>,
    pub operation_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlSignature {
    pub principal_id: u32,
    pub role: SignatureRole,
    pub signature: [u8; 64],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockReference {
    pub block_seq: u64,
    pub core_head_hash: [u8; 32],
    pub reported_head_hash: [u8; 32],
    pub write_seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SignatureRole {
    Root = 1,
    IncomingRoot = 2,
    Grantee = 3,
}
