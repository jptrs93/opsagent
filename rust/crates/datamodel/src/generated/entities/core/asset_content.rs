// @generated from datamodel/entities/core/asset_content.dm. Do not edit.

use super::{NonEmptyString, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetContent {
    pub redacted: crate::partitions::redacted::AssetContent,
    pub unredacted: crate::partitions::unredacted::AssetContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalAssetContent {
    pub id: u64,
    pub storage_key: NonEmptyString,
    pub sha256: [u8; 32],
    pub size_bytes: u64,
    pub archive: Option<AssetArchive>,
    pub state: AssetContentState,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AssetContentState {
    Unclaimed(Unclaimed),
    Attached(Attached),
    Deleting(Deleting),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetArchive {
    pub settings_version: PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum UploadSessionKind {
    User = 1,
    Agent = 2,
    Instance = 3,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Unclaimed {
    pub session_kind: UploadSessionKind,
    pub session_id: u64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Attached {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deleting {}
