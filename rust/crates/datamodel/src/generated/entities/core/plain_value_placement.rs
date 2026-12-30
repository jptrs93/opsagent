// @generated from datamodel/entities/core/plain_value_placement.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValuePlacement {
    pub redacted: crate::partitions::redacted::PlainValuePlacement,
    pub unredacted: crate::partitions::unredacted::PlainValuePlacement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalPlainValuePlacement {
    pub plain_value_id: u64,
    pub space_id: SpaceNumber,
    pub key: FileName,
    pub directory_id: Option<u64>,
}
