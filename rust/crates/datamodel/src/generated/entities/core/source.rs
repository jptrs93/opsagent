// @generated from datamodel/entities/core/source.dm. Do not edit.

use super::{Label, NonEmptyString, PositiveU32, SecretRef, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    pub id: u64,
    pub name: Label,
    pub space_id: Option<SpaceNumber>,
    pub available_to: Vec<SpaceNumber>,
    pub origin: SourceOrigin,
    pub verification: SourceVerification,
    pub credential: Option<SecretRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceOrigin {
    SourceRepository(SourceRepository),
    SourceImage(SourceImage),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceVerification {
    PinnedInput(PinnedInput),
    SignedInput(SignedInput),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceRef {
    pub source_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceRepository {
    pub repo: NonEmptyString,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceImage {
    pub image: NonEmptyString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinnedInput {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SignedInput {
    pub signing_keys: Vec<[u8; 32]>,
}
