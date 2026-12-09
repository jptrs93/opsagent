// @generated from datamodel/entities/core/plain_value.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValue {
    pub id: u64,
    pub fs: PlainValueFs,
    pub space_id: SpaceNumber,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValueFs {
    pub key: FileName,
    pub directory_id: Option<u64>,
}
