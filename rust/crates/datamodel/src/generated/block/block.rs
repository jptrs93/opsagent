// @generated from datamodel/block/block.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthorKind {
    User = 1,
    Node = 2,
    RootKey = 3,
    UserInvite = 4,
    UserRecovery = 5,
    NodeInvite = 6,
    ServiceAccount = 7,
    AgentSessionInvite = 8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamBlock {
    pub events: Vec<WriteEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteEvent {
    pub header: EventHeader,
    pub mutations: Vec<Mutation>,
    pub signature: Option<core::NonEmptyBytes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventHeader {
    pub author_kind: AuthorKind,
    pub author: u64,
    pub session: Option<EventHeaderSession>,
    pub author_time: i64,
    pub operation_group_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventHeaderSession {
    UserSessionId(u64),
    AgentSessionId(u64),
    InstanceSessionId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mutation {
    pub header: MutationHeader,
    pub body: MutationBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationHeader {
    pub entity_type: u32,
    pub kind: MutationKind,
    pub entity_id: u64,
    pub version: u32,
    pub source_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum MutationKind {
    Create = 1,
    Update = 2,
    Delete = 3,
    Clone = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationBody {
    pub payload: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamHead {
    pub write_seq: u64,
    pub hash: [u8; 32],
    pub state_root: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Block {
    pub block_seq: core::PositiveU64,
    pub epoch: u64,
    pub core: Option<StreamBlock>,
    pub reported: Option<StreamBlock>,
    pub time: i64,
    pub seal: BlockSeal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockSeal {
    pub core: StreamHead,
    pub reported: StreamHead,
    pub signature: core::NonEmptyBytes,
}
