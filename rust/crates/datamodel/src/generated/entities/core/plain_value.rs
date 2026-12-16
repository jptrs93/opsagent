// @generated from datamodel/entities/core/plain_value.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValue {
    pub redacted: crate::partitions::redacted::PlainValue,
    pub unredacted: crate::partitions::unredacted::PlainValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalPlainValue {
    pub id: u64,
    pub key: FileName,
    pub space_id: SpaceNumber,
    pub value: String,
    pub directory_id: Option<u64>,
}
