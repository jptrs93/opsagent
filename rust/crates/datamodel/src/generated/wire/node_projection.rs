// @generated from datamodel/wire/node_projection.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectionFrame {
    pub control: Vec<crate::entities::core::ControlRecord>,
    pub block_seq: u64,
    pub snapshot: bool,
    pub entries: Vec<ProjectionEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectionEntry {
    pub path: ProjectionPath,
    pub removed: bool,
    pub node: Option<ProjectionNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectionPath {
    pub elements: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectionNode {
    pub key: u64,
    pub kind: ProjectionNodeKind,
    pub leaf: Vec<u8>,
    pub children: Vec<ProjectionNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ProjectionNodeKind {
    Leaf = 1,
    Branch = 2,
}
