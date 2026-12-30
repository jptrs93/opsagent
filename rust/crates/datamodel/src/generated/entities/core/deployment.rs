// @generated from datamodel/entities/core/deployment.dm. Do not edit.

use super::{
    AssetRef, ContainerPath, DeploymentName, DeviceKind, EnvKey, FilePermission, HostPath,
    IPv4Prefix, IPv6Prefix, NixCommit, NixTarget, NonEmptyString, PlainValueRef, Port, PositiveU32,
    PositiveU64, SecretRef, ServiceAccountRef, SourceRef, SpaceNumber,
};

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Deployment {
    pub redacted: crate::partitions::redacted::Deployment,
    pub unredacted: crate::partitions::unredacted::Deployment,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalDeployment {
    pub id: u64,
    pub name: DeploymentName,
    pub space_id: SpaceNumber,
    pub spec: DeploymentSpec,
    pub scheduling: Scheduling,
    pub volume_id: Option<u64>,
    pub dependencies: DeploymentDependencies,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeploymentSpec {
    ContainerSpec(ContainerSpec),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NixImageBuild {
    pub repo: NonEmptyString,
    pub flake: String,
    pub target: Option<NixTarget>,
    pub version: Option<NixCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteImage {
    pub image: NonEmptyString,
    pub version: Option<NonEmptyString>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LiteralEnv {
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretEnv {
    pub secret_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValueEnv {
    pub plain_value_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetEnv {
    pub asset_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddressEnv {
    pub address_index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OwnAddressEnv {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoVolume {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefaultPath {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AtPath {
    pub container_path: ContainerPath,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CrossDeploymentMount {
    pub volume_index: u32,
    pub container_path: ContainerPath,
    pub permission: FilePermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HostMount {
    pub host_path: HostPath,
    pub container_path: ContainerPath,
    pub permission: FilePermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetMount {
    pub asset_index: u32,
    pub container_path: ContainerPath,
    pub permission: FilePermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceRequest {
    pub kind: DeviceKind,
    pub count: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerResources {
    pub memory_bytes: Option<PositiveU64>,
    pub cpu_millis: Option<PositiveU32>,
    pub cpu_limit_millis: Option<PositiveU32>,
    pub devices: Vec<DeviceRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerRuntime {
    pub user: Option<NonEmptyString>,
    pub env_vars: BTreeMap<EnvKey, ContainerRuntimeEnvVars>,
    pub override_command: Vec<String>,
    pub override_working_dir: Option<NonEmptyString>,
    pub default_volume: ContainerRuntimeDefaultVolume,
    pub cross_deployment_mounts: Vec<CrossDeploymentMount>,
    pub host_mounts: Vec<HostMount>,
    pub asset_mounts: Vec<AssetMount>,
    pub dev_shm_size_bytes: Option<PositiveU64>,
    pub file_descriptor_limit: Option<PositiveU32>,
    pub resources: Option<ContainerResources>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerRuntimeEnvVars {
    LiteralEnv(LiteralEnv),
    SecretEnv(SecretEnv),
    PlainValueEnv(PlainValueEnv),
    AssetEnv(AssetEnv),
    AddressEnv(AddressEnv),
    OwnAddressEnv(OwnAddressEnv),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerRuntimeDefaultVolume {
    NoVolume(NoVolume),
    DefaultPath(DefaultPath),
    AtPath(AtPath),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Container {
    pub source: ContainerSource,
    pub runtime: ContainerRuntime,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerSource {
    NixImageBuild(NixImageBuild),
    RemoteImage(RemoteImage),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Recreate {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerReadinessSignal {
    pub timeout_seconds: Option<PositiveU32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rollover {
    pub readiness_signal: Option<ContainerReadinessSignal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NetworkingMode {
    Virtual = 1,
    Host = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum PortForwardProtocol {
    Tcp = 1,
    Udp = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum IpFilterMode {
    Allow = 1,
    Deny = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IpFilter {
    pub mode: IpFilterMode,
    pub prefix: IpFilterPrefix,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IpFilterPrefix {
    IPv4Prefix(IPv4Prefix),
    IPv6Prefix(IPv6Prefix),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PortForward {
    pub protocol: PortForwardProtocol,
    pub host_port: Port,
    pub container_port: Port,
    pub ip_filter: Vec<IpFilter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentTarget {
    pub deployment_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OwnSpace {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetworkingConfig {
    pub mode: NetworkingMode,
    pub port_forwarding: Vec<PortForward>,
    pub connects_to: Vec<NetworkingConfigConnectsTo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NetworkingConfigConnectsTo {
    DeploymentTarget(DeploymentTarget),
    OwnSpace(OwnSpace),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerSpec {
    pub container: Container,
    pub upgrade_strategy: ContainerSpecUpgradeStrategy,
    pub networking: NetworkingConfig,
    pub service_account: Option<ServiceAccountRef>,
    pub uses_host_mounts: bool,
    pub source_ref: SourceRef,
    pub artifact_sha256: Option<[u8; 32]>,
    pub input_signature: Option<[u8; 64]>,
    pub input_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerSpecUpgradeStrategy {
    Recreate(Recreate),
    Rollover(Rollover),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DedicatedNodesScheduling {
    pub nodes: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DynamicScheduling {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Scheduling {
    pub running: bool,
    pub placement: SchedulingPlacement,
    pub restart_generation: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SchedulingPlacement {
    DedicatedNodesScheduling(DedicatedNodesScheduling),
    DynamicScheduling(DynamicScheduling),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentAddress {
    pub deployment_id: u64,
    pub space_id: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentVolume {
    pub deployment_id: u64,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentDependencies {
    pub secrets: Vec<SecretRef>,
    pub plain_values: Vec<PlainValueRef>,
    pub assets: Vec<AssetRef>,
    pub addresses: Vec<DeploymentAddress>,
    pub volumes: Vec<DeploymentVolume>,
}
