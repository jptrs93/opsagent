// @generated from datamodel/wire/block_frame.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::entities::reported;
use crate::generated::{materialised, projections};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ViewerMessage {
    pub heartbeat: bool,
    pub block_seq: i64,
    pub block: Option<BlockFrame>,
    pub backup_status: Option<BackupStatus>,
    pub ingress_diagnostics: Option<IngressDiagnosticList>,
    pub secrets_status: Option<SecretsStatus>,
    pub node_access: Option<NodeAccessList>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BackupStatus {
    pub configured: bool,
    pub running: bool,
    pub in_sync: bool,
    pub last_sync_at: Option<i64>,
    pub error: String,
    pub asset_pending: u32,
    pub asset_target_s3: bool,
    pub asset_error: String,
    pub asset_keep_local: bool,
    pub db_size_bytes: u64,
    pub local_block_seq: i64,
    pub remote_block_seq: i64,
    pub format: u32,
    pub other_formats: Vec<u32>,
    pub files: u32,
    pub last_compaction_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressDiagnosticList {
    pub items: Vec<IngressDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressDiagnostic {
    pub deployment_id: u64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretsStatus {
    pub unlocked: bool,
    pub guard_version: Option<core::PositiveU32>,
    pub cluster_ca_fingerprint: Option<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessList {
    pub items: Vec<NodeAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccess {
    pub node_id: u64,
    pub run_deployment_spaces: Vec<core::SpaceNumber>,
    pub leader: bool,
    pub standby: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockFrame {
    pub block: materialised::BlockMeta,
    pub core: Option<CoreFrame>,
    pub reported: Option<ReportedFrame>,
    pub log_size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreFrame {
    pub changes: Vec<CoreStateChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedFrame {
    pub changes: Vec<ReportedStateChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreStateChange {
    pub path: Vec<u64>,
    pub removed: bool,
    pub leaf: Option<CoreStateLeaf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedStateChange {
    pub path: Vec<u64>,
    pub removed: bool,
    pub leaf: Option<ReportedStateLeaf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreStateLeaf {
    pub value: CoreStateLeafValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreStateLeafValue {
    SystemConfigWrapper(projections::Wrapper<core::SystemConfig>),
    NodeWrapper(projections::Wrapper<core::Node>),
    NetworkPolicyWrapper(projections::Wrapper<core::NetworkPolicy>),
    SpaceDomainPolicyWrapper(projections::Wrapper<core::SpaceDomainPolicy>),
    NodeAccessPolicyWrapper(projections::Wrapper<core::NodeAccessPolicy>),
    AuthzGrantTemplateWrapper(projections::Wrapper<core::AuthzGrantTemplate>),
    AuthzGrantWrapper(projections::Wrapper<core::AuthzGrant>),
    NixStoreGenerationWrapper(projections::Wrapper<core::NixStoreGeneration>),
    AcmeIssuanceAttemptWrapper(projections::Wrapper<core::AcmeIssuanceAttempt>),
    SpaceWrapper(projections::Wrapper<core::Space>),
    OptionalDeploymentWrapper(projections::Wrapper<Option<core::Deployment>>),
    InstanceWrapper(projections::Wrapper<core::Instance>),
    SecretWrapper(projections::Wrapper<core::Secret>),
    PlainValueWrapper(projections::Wrapper<core::PlainValue>),
    VaultDirectoryWrapper(projections::Wrapper<core::VaultDirectory>),
    AssetViewWrapper(projections::Wrapper<projections::AssetView>),
    AssetDirectoryWrapper(projections::Wrapper<core::AssetDirectory>),
    UserWrapper(projections::Wrapper<core::User>),
    AgentSessionWrapper(projections::Wrapper<reported::AgentSession>),
    UserSessionWrapper(projections::Wrapper<reported::UserSession>),
    U64(u64),
    String(String),
    UserInviteWrapper(projections::Wrapper<core::UserInvite>),
    UserRecoveryWrapper(projections::Wrapper<core::UserRecovery>),
    ListDescriptor(ListDescriptor),
    CoreEntityCounts(projections::CoreEntityCounts),
    DeploymentCounts(projections::DeploymentCounts),
    InstanceCounts(projections::InstanceCounts),
    NodeCounts(projections::NodeCounts),
    ValueCounts(projections::ValueCounts),
    ReconcilingEntityCounts(projections::ReconcilingEntityCounts),
    NodeInviteWrapper(projections::Wrapper<core::NodeInvite>),
    NodeProfileWrapper(projections::Wrapper<core::NodeProfile>),
    ServiceAccountWrapper(projections::Wrapper<core::ServiceAccount>),
    AgentSessionInviteWrapper(projections::Wrapper<core::AgentSessionInvite>),
    IngressWrapper(projections::Wrapper<core::Ingress>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedStateLeaf {
    pub value: ReportedStateLeafValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReportedStateLeafValue {
    InstanceStatus(reported::InstanceStatus),
    NodeObservedStatus(reported::NodeObservedStatus),
    U64(u64),
    ListDescriptor(ListDescriptor),
    ReportedEntityCounts(projections::ReportedEntityCounts),
    InstanceStatusCounts(projections::InstanceStatusCounts),
    NodeStatusCounts(projections::NodeStatusCounts),
    NodeReportedStatus(reported::NodeReportedStatus),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListDescriptor {
    pub count: u64,
}
