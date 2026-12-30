// @generated from datamodel/entities/core/plain_value.dm. Do not edit.

use super::SpaceNumber;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValue {
    pub redacted: crate::partitions::redacted::PlainValue,
    pub unredacted: crate::partitions::unredacted::PlainValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalPlainValue {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub value: String,
}
