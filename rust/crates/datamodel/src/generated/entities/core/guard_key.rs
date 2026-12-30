// @generated from datamodel/entities/core/guard_key.dm. Do not edit.

use super::PositiveU32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GuardKey {
    pub id: u64,
    pub version: PositiveU32,
    pub commitment: Option<[u8; 32]>,
}
