// @generated from datamodel/control/recovery.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrappingRecipient {
    pub id: u32,
    pub wrapping_key: WrappingKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrappingKey {
    pub scheme: WrappingScheme,
    pub public_key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecoveryPolicy {
    pub custody: u32,
    pub guard: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum WrappingScheme {
    HpkeX25519 = 1,
    MlKem768X25519 = 2,
}
