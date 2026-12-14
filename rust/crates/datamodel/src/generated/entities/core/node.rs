// @generated from datamodel/entities/core/node.dm. Do not edit.

use super::{
    DeviceKind, IPv4Address, IPv6Address, Label, NonEmptyString, PositiveU32, PositiveU64,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Node {
    pub id: u64,
    pub status: NodeLifecycleStatus,
    pub operator: NodeOperator,
    pub reported: NodeReported,
    pub invite: Option<u64>,
    pub software: Option<NodeSoftware>,
    pub profile: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeLifecycleStatus {
    EnrollmentRequested = 1,
    EnrollmentCancelled = 2,
    MemberNormal = 4,
    MemberUnhealthy = 5,
    MemberDraining = 6,
    MemberMissing = 7,
    MemberEvicted = 8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeOperator {
    pub name: Label,
    pub roles: Vec<NodeRole>,
    pub enrolled_time: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeRole {
    Primary = 0,
    Secondary = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeReported {
    pub identifier: String,
    pub underlay_address: NodeReportedUnderlayAddress,
    pub wg_public_key: String,
    pub host_addresses: Vec<NodeReportedHostAddresses>,
    pub architecture: Option<CpuArchitecture>,
    pub capacity: Option<NodeCapacity>,
    pub agent: Option<RunningRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeReportedUnderlayAddress {
    IPv4Address(IPv4Address),
    IPv6Address(IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeReportedHostAddresses {
    IPv4Address(IPv4Address),
    IPv6Address(IPv6Address),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum CpuArchitecture {
    Amd64 = 1,
    Arm64 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeCapacity {
    pub cpu_count: PositiveU32,
    pub memory_bytes: PositiveU64,
    pub disk_bytes: PositiveU64,
    pub devices: Vec<NodeDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeDevice {
    pub kind: DeviceKind,
    pub id: NonEmptyString,
    pub model: NonEmptyString,
    pub memory_bytes: Option<PositiveU64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunningRelease {
    pub version: NonEmptyString,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeSoftware {
    pub agent: SoftwareRelease,
    pub reconciler: SoftwareRelease,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoftwareRelease {
    pub version: NonEmptyString,
    pub sha256: Option<[u8; 32]>,
}
