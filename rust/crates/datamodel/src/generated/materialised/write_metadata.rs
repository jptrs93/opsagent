// @generated from datamodel/materialised/write_metadata.dm. Do not edit.

use crate::generated::block;
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteMetadata {
    pub acceptance: Acceptance,
    pub authorship: Authorship,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Acceptance {
    pub block_seq: u64,
    pub write_seq: u64,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Authorship {
    pub author_kind: block::AuthorKind,
    pub author: u64,
    pub session: Option<AuthorshipSession>,
    pub version: core::PositiveU32,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthorshipSession {
    UserSessionId(u64),
    AgentSessionId(u64),
    InstanceSessionId(u64),
}
