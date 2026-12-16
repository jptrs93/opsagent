// @generated from datamodel/entities/core/secret_keyslot.dm. Do not edit.

use super::{AsymmetricWrap, PositiveU32, SymmetricWrap};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretKeyslot {
    pub redacted: crate::partitions::redacted::SecretKeyslot,
    pub unredacted: crate::partitions::unredacted::SecretKeyslot,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalSecretKeyslot {
    pub id: u64,
    pub purpose: KeyPurpose,
    pub key_version: PositiveU32,
    pub recipient: SecretKeyslotRecipient,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretKeyslotRecipient {
    Machine(Machine),
    Recovery(Recovery),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum KeyPurpose {
    PrimaryMaster = 1,
    Keeper = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Machine {
    pub node_id: u64,
    pub wrap: SymmetricWrap,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Recovery {
    pub root_key_id: u64,
    pub wrap: RecoveryWrap,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RecoveryWrap {
    SymmetricWrap(SymmetricWrap),
    AsymmetricWrap(AsymmetricWrap),
}
