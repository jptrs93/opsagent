// @generated from datamodel/entities/core/secret_keyslot.dm. Do not edit.

use super::{NonEmptyBytes, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretKeyslot {
    pub id: u64,
    pub smk_version: PositiveU32,
    pub wrapped_smk: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
    pub wrapping: SecretKeyslotWrapping,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretKeyslotWrapping {
    MachineKey(MachineKey),
    FormerRootKey(FormerRootKey),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MachineKey {
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormerRootKey {
    pub kdf_salt: NonEmptyBytes,
}
