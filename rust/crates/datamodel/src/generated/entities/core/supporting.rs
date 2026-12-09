// @generated from datamodel/entities/core/supporting.dm. Do not edit.

use super::PositiveU32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IPv4Address {
    pub octets: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IPv6Address {
    pub octets: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IPv4Prefix {
    pub address: IPv4Address,
    pub prefix_length: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IPv6Prefix {
    pub address: IPv6Address,
    pub prefix_length: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretRef {
    pub secret_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValueRef {
    pub plain_value_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetRef {
    pub asset_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum FilePermission {
    ReadWrite = 1,
    ReadOnly = 2,
    ReadExecute = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum DeviceKind {
    NvidiaGpu = 1,
}
