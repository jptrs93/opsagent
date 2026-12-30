// @generated from datamodel/entities/core/system_config.dm. Do not edit.

use super::{IPv4Address, IPv6Address, PlainValueRef, Port, PositiveU32, SecretRef, SingletonId};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SystemConfig {
    pub redacted: crate::partitions::redacted::SystemConfig,
    pub unredacted: crate::partitions::unredacted::SystemConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalSystemConfig {
    pub id: SingletonId,
    pub settings: ClusterSettings,
    pub network_ula_prefix: [u8; 6],
    pub custody_suite: CustodySuite,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RetentionPolicy {
    pub configuration: Retention,
    pub instances: Retention,
    pub statuses: Retention,
    pub logs: Retention,
    pub metrics: Retention,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Retention {
    pub keep: RetentionKeep,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RetentionKeep {
    Forever(Forever),
    Days(Days),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum CustodySuite {
    Standard = 1,
    Tdh2a = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListenAddress {
    pub address: ListenAddressAddress,
    pub port: Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ListenAddressAddress {
    AnyAddress(AnyAddress),
    IPv4Address(IPv4Address),
    IPv6Address(IPv6Address),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostStore {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct S3Target {
    pub access_key_id: StringSetting,
    pub secret_access_key: Option<SecretRef>,
    pub bucket: StringSetting,
    pub path: StringSetting,
    pub region: StringSetting,
    pub endpoint: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StringSetting {
    pub value: StringSettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StringSettingValue {
    String(String),
    PlainValueRef(PlainValueRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoolSetting {
    pub value: BoolSettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BoolSettingValue {
    Bool(bool),
    PlainValueRef(PlainValueRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Discovery {
    pub routing: Routing,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PublicEndpoint {
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Routing {
    pub public: Option<ExternalPublic>,
    pub member: Option<ExternalMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthSettings {
    pub public_origin: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArchiveOff {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArchiveOn {
    pub store: ArchiveOnStore,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArchiveOnStore {
    HostStore(HostStore),
    S3Target(S3Target),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ManagedHost {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlainHttp {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalCa {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CertificateSecret {
    pub bundle: SecretRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Acme {
    pub email: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PublicListener {
    pub listen: ListenAddress,
    pub hostnames: StringSetting,
    pub tls: PublicListenerTls,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PublicListenerTls {
    PlainHttp(PlainHttp),
    LocalCa(LocalCa),
    CertificateSecret(CertificateSecret),
    Acme(Acme),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterListener {
    pub listen: ListenAddress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BackupOff {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BackupOn {
    pub target: S3Target,
    pub assets_path: StringSetting,
    pub archive_path: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelfHosted {
    pub public: PublicListener,
    pub cluster: ClusterListener,
    pub backup: SelfHostedBackup,
    pub keep_local_copy: BoolSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SelfHostedBackup {
    BackupOff(BackupOff),
    BackupOn(BackupOn),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterSettings {
    pub assets: ClusterSettingsAssets,
    pub auth: AuthSettings,
    pub archive: ClusterSettingsArchive,
    pub host: ClusterSettingsHost,
    pub retention: RetentionPolicy,
    pub discovery: Option<Discovery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterSettingsAssets {
    HostStore(HostStore),
    S3Target(S3Target),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterSettingsArchive {
    ArchiveOff(ArchiveOff),
    ArchiveOn(ArchiveOn),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterSettingsHost {
    ManagedHost(ManagedHost),
    SelfHosted(SelfHosted),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Forever {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Days {
    pub days: PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnyAddress {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExternalPublic {
    pub endpoints: Vec<PublicEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExternalMember {
    pub endpoints: Vec<String>,
}
