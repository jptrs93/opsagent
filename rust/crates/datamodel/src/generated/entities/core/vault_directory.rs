// @generated from datamodel/entities/core/vault_directory.dm. Do not edit.

use super::{FileName, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VaultDirectory {
    pub redacted: crate::partitions::redacted::VaultDirectory,
    pub unredacted: crate::partitions::unredacted::VaultDirectory,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalVaultDirectory {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub key: FileName,
    pub parent_id: Option<u64>,
}
