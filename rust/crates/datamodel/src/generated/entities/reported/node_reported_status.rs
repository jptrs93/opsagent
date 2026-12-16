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
    pub profile: Option<AppliedProfile>,
    pub failures: Vec<ReconcileFailure>,
    pub proxy: Option<ProxyStatus>,
    pub runtime_versions: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppliedProfile {
    pub profile_id: u64,
    pub version: u64,
    pub missing_accounts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ReconcilePart {
    Agent = 1,
    Proxy = 2,
    ProfileSsh = 3,
    ProfileSudo = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReconcileFailure {
    pub part: ReconcilePart,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProxyStatus {
    pub version: String,
    pub preparer: Option<PreparerStatus>,
    pub runner: Option<RunnerStatus>,
}
