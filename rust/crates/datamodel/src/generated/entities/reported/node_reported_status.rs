// @generated from datamodel/entities/reported/node_reported_status.dm. Do not edit.

use super::{PreparerStatus, RunnerStatus};

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeReportedStatus {
    pub redacted: crate::partitions::redacted::NodeReportedStatus,
    pub unredacted: crate::partitions::unredacted::NodeReportedStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNodeReportedStatus {
    pub node_id: u64,
    pub node_version: core::PositiveU32,
    pub missing_accounts: Vec<core::AccountName>,
    pub failures: ReconcileFailures,
    pub proxy: Option<ProxyStatus>,
    pub runtime_versions: RuntimeVersions,
    pub nvidia_driver_version: Option<core::SoftwareVersion>,
    pub nvidia_container_toolkit_version: Option<core::SoftwareVersion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ReleaseFailure {
    Unknown = 1,
    NotFound = 2,
    DownloadFailed = 3,
    HashMismatch = 4,
    VersionMismatch = 5,
    InstallFailed = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ProxyFailure {
    Unknown = 1,
    NotFound = 2,
    DownloadFailed = 3,
    HashMismatch = 4,
    InstallFailed = 5,
    ImageFailed = 6,
    Crashed = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ProfileSshFailure {
    Unknown = 1,
    NoMainConfig = 2,
    NoInclude = 3,
    WriteFailed = 4,
    CheckFailed = 5,
    Overridden = 6,
    ReloadFailed = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ProfileSudoFailure {
    Unknown = 1,
    NoMainConfig = 2,
    NoInclude = 3,
    WriteFailed = 4,
    CheckFailed = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum DependenciesFailure {
    Unknown = 1,
    DownloadFailed = 2,
    HashMismatch = 3,
    InstallFailed = 4,
    StartFailed = 5,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReconcileFailures {
    pub release: Option<ReleaseFailure>,
    pub proxy: Option<ProxyFailure>,
    pub profile_ssh: Option<ProfileSshFailure>,
    pub profile_sudo: Option<ProfileSudoFailure>,
    pub dependencies: Option<DependenciesFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProxyStatus {
    pub version: core::SoftwareVersion,
    pub preparer: Option<PreparerStatus>,
    pub runner: Option<RunnerStatus>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuntimeVersions {
    pub containerd: Option<core::SoftwareVersion>,
    pub runc: Option<core::SoftwareVersion>,
}
