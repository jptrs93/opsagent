// @generated from datamodel/entities/core/nix_store_generation.dm. Do not edit.

use super::NonEmptyString;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NixStoreGeneration {
    pub id: u64,
    pub repo: NonEmptyString,
}
