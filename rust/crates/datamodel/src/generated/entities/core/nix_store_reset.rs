// @generated from datamodel/entities/core/nix_store_reset.dm. Do not edit.

use super::NonEmptyString;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NixStoreReset {
    pub id: u64,
    pub repo: NonEmptyString,
}
