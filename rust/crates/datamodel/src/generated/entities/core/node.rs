// @generated from datamodel/entities/core/node.dm. Do not edit.

use super::{
    DeviceId, DeviceKind, DeviceModel, IPv4Address, IPv6Address, Label, NonEmptyBytes,
    NonEmptyString, PositiveU32, PositiveU64, SoftwareVersion, SshServer, Sudo,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Node {
    pub redacted: crate::partitions::redacted::Node,
    pub unredacted: crate::partitions::unredacted::Node,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNode {
    pub id: u64,
    pub status: NodeLifecycleStatus,
    pub operator: NodeOperator,
    pub reported: NodeReported,
    pub invite: Option<u64>,
    pub release: Option<NodeRelease>,
    pub profile: Option<NodeProfileChoice>,
    pub signing_key: NodeSigningKey,
    pub capabilities: NodeCapabilities,
    pub enrollment_signature: Option<[u8; 64]>,
    pub principal_id: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeProfileChoice {
    NodeProfileReference(NodeProfileReference),
    InlineNodeProfile(InlineNodeProfile),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeSigningKey {
    pub scheme: NodeSignatureScheme,
    pub public_key: NonEmptyBytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeLifecycleStatus {
    EnrollmentRequested = 1,
    EnrollmentCancelled = 2,
    MemberActive = 3,
    MemberDraining = 4,
    MemberEvicted = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeOperator {
    pub name: Label,
    pub enrolled_time: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum CpuArchitecture {
    Amd64 = 1,
    Arm64 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeDevice {
    pub kind: DeviceKind,
    pub id: DeviceId,
    pub model: DeviceModel,
    pub memory_bytes: Option<PositiveU64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeCapacity {
    pub cpu_count: PositiveU32,
    pub memory_bytes: PositiveU64,
    pub disk_bytes: PositiveU64,
    pub devices: Vec<NodeDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunningRelease {
    pub version: SoftwareVersion,
    pub sha256: [u8; 32],
    pub external_time: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyMaterialStatus {
    pub guard_keys: Vec<u64>,
    pub private_keys: Vec<u64>,
    pub leader_shares: Vec<u64>,
    pub custodian_shares: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeReported {
    pub tls_key_fingerprint: [u8; 32],
    pub underlay_address: NodeReportedUnderlayAddress,
    pub wg_public_key: [u8; 32],
    pub host_addresses: Vec<NodeReportedHostAddresses>,
    pub architecture: Option<CpuArchitecture>,
    pub capacity: Option<NodeCapacity>,
    pub release: Option<RunningRelease>,
    pub key_material: Option<KeyMaterialStatus>,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeRelease {
    pub version: NonEmptyString,
    pub agent_sha256: [u8; 32],
    pub reconciler_sha256: [u8; 32],
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeProfileReference {
    pub profile_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InlineNodeProfile {
    pub ssh: Option<SshServer>,
    pub sudo: Option<Sudo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProxyRelease {
    pub version: NonEmptyString,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerCapability {
    pub proxy: Option<ProxyRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeCapabilities {
    pub containers: Option<ContainerCapability>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeSignatureScheme {
    Ed25519 = 1,
}
