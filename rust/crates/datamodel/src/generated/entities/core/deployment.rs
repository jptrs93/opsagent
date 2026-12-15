// @generated from datamodel/entities/core/deployment.dm. Do not edit.

use super::{
    AssetRef, ContainerPath, DeviceKind, EnvKey, FilePermission, HostPath, Hostname, IPv4Prefix,
    IPv6Prefix, NixCommit, NixTarget, NonEmptyString, PlainValueRef, Port, PositiveU32,
    PositiveU64, SecretRef, SpaceNumber,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Deployment {
    pub id: u64,
    pub name: NonEmptyString,
    pub space_id: SpaceNumber,
    pub spec: DeploymentSpec,
    pub scheduling: Scheduling,
    pub volume_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentSpec {
    pub workload: DeploymentSpecWorkload,
    pub networking: NetworkingConfig,
    pub service_account: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeploymentSpecWorkload {
    ContainerSpec(ContainerSpec),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerSpec {
    pub source: ContainerSpecSource,
    pub runtime: ContainerRuntime,
    pub upgrade_strategy: ContainerSpecUpgradeStrategy,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerSpecSource {
    NixImageBuild(NixImageBuild),
    RemoteImage(RemoteImage),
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
pub struct ContainerRuntime {
    pub user: Option<NonEmptyString>,
    pub env_vars: BTreeMap<EnvKey, ContainerRuntimeEnvVars>,
    pub override_command: Vec<String>,
    pub override_working_dir: Option<NonEmptyString>,
    pub default_volume: DefaultVolumeMount,
    pub cross_deployment_mounts: Vec<CrossDeploymentMount>,
    pub host_mounts: Vec<HostMount>,
    pub asset_mounts: Vec<AssetMount>,
    pub dev_shm_size_kb: Option<PositiveU32>,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LiteralEnv {
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretEnv {
    pub secret: SecretRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValueEnv {
    pub plain_value: PlainValueRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetEnv {
    pub asset: AssetRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddressEnv {
    pub deployment_id: u64,
    pub space_id: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DefaultVolumeMount {
    pub container_path: String,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CrossDeploymentMount {
    pub deployment_id: u64,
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
    pub asset: AssetRef,
    pub container_path: ContainerPath,
    pub permission: FilePermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerResources {
    pub memory_bytes: Option<PositiveU64>,
    pub cpu_millis: Option<PositiveU32>,
    pub cpu_limit_millis: Option<PositiveU32>,
    pub devices: Vec<DeviceRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceRequest {
    pub kind: DeviceKind,
    pub count: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContainerSpecUpgradeStrategy {
    Recreate(Recreate),
    Rollover(Rollover),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Recreate {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rollover {
    pub readiness_signal: Option<ContainerReadinessSignal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerReadinessSignal {
    pub timeout_seconds: Option<PositiveU32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetworkingConfig {
    pub mode: NetworkingMode,
    pub port_forwarding: Vec<PortForward>,
    pub ingress: Vec<Ingress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NetworkingMode {
    Virtual = 1,
    Host = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PortForward {
    pub protocol: PortForwardProtocol,
    pub host_port: Port,
    pub container_port: Port,
    pub ip_filter: Vec<IpFilter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum PortForwardProtocol {
    Tcp = 1,
    Udp = 2,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum IpFilterMode {
    Allow = 1,
    Deny = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ingress {
    pub hostname: Hostname,
    pub listen: Vec<IngressListen>,
    pub config: IngressConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressConfig {
    TlsPassthroughConfig(TlsPassthroughConfig),
    HttpsConfig(HttpsConfig),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressListen {
    pub node: Option<IngressListenNode>,
    pub addresses: Vec<IngressListenAddresses>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressListenNode {
    AnyNode(AnyNode),
    SpecificNode(SpecificNode),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressListenAddresses {
    IPv4Prefix(IPv4Prefix),
    IPv6Prefix(IPv6Prefix),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnyNode {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpecificNode {
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TlsPassthroughConfig {
    pub host_port: Option<Port>,
    pub container_port: Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsConfig {
    pub container_port: Port,
    pub path_prefix: String,
    pub strip_prefix: bool,
    pub backend_protocol: HttpBackendProtocol,
    pub max_request_body_bytes: Option<PositiveU64>,
    pub flush_interval_ms: Option<PositiveU32>,
    pub cert_source: Option<HttpsConfigCertSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HttpsConfigCertSource {
    AcmeCertSource(AcmeCertSource),
    SecretCertSource(SecretCertSource),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum HttpBackendProtocol {
    H2c = 1,
    Http1 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeCertSource {
    pub challenge: AcmeChallenge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AcmeChallenge {
    Http01 = 1,
    TlsAlpn01 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretCertSource {
    pub secret: SecretRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Scheduling {
    pub running: bool,
    pub placement: SchedulingPlacement,
    pub restart_generation: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SchedulingPlacement {
    DedicatedNodesScheduling(DedicatedNodesScheduling),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DedicatedNodesScheduling {
    pub nodes: Vec<u64>,
}
