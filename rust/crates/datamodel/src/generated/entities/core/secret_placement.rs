// @generated from datamodel/entities/core/secret_placement.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretPlacement {
    pub redacted: crate::partitions::redacted::SecretPlacement,
    pub unredacted: crate::partitions::unredacted::SecretPlacement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalSecretPlacement {
    pub secret_id: u64,
    pub space_id: Option<SpaceNumber>,
    pub key: FileName,
    pub directory_id: Option<u64>,
}
