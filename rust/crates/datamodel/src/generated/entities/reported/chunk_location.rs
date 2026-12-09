// @generated from datamodel/entities/reported/chunk_location.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkLocation {
    pub local: bool,
    pub archive: Option<ChunkLocationArchive>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChunkLocationArchive {
    S3Archive(S3Archive),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct S3Archive {}
