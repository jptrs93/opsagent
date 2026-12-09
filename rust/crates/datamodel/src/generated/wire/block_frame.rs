// @generated from datamodel/wire/block_frame.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::entities::reported;
use crate::generated::materialised;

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
    pub root_key_configured: bool,
    pub root_key_rotation_due: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessList {
    pub items: Vec<NodeAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccess {
    pub node_id: u64,
    pub run_deployment_spaces: Vec<core::SpaceNumber>,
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
    SystemConfigWrapper(materialised::Wrapper<core::SystemConfig>),
    NodeWrapper(materialised::Wrapper<core::Node>),
    NetworkPolicyWrapper(materialised::Wrapper<core::NetworkPolicy>),
    SpaceDomainPolicyWrapper(materialised::Wrapper<core::SpaceDomainPolicy>),
    NodeAccessPolicyWrapper(materialised::Wrapper<core::NodeAccessPolicy>),
    AuthzGrantTemplateWrapper(materialised::Wrapper<core::AuthzGrantTemplate>),
    AuthzGrantWrapper(materialised::Wrapper<core::AuthzGrant>),
    NixStoreResetWrapper(materialised::Wrapper<core::NixStoreReset>),
    SecretKeyslotWrapper(materialised::Wrapper<core::SecretKeyslot>),
    RootKeyWrapper(materialised::Wrapper<core::RootKey>),
    AcmeIssuanceAttemptWrapper(materialised::Wrapper<core::AcmeIssuanceAttempt>),
    SpaceWrapper(materialised::Wrapper<core::Space>),
    OptionalDeploymentWrapper(materialised::Wrapper<Option<core::Deployment>>),
    InstanceWrapper(materialised::Wrapper<core::Instance>),
    SecretWrapper(materialised::Wrapper<core::Secret>),
    PlainValueWrapper(materialised::Wrapper<core::PlainValue>),
    VaultDirectoryWrapper(materialised::Wrapper<core::VaultDirectory>),
    AssetWrapper(materialised::Wrapper<core::Asset>),
    AssetDirectoryWrapper(materialised::Wrapper<core::AssetDirectory>),
    UserWrapper(materialised::Wrapper<core::User>),
    AgentSessionWrapper(materialised::Wrapper<core::AgentSession>),
    UserSessionWrapper(materialised::Wrapper<core::UserSession>),
    U64(u64),
    String(String),
    UserInviteWrapper(materialised::Wrapper<core::UserInvite>),
    UserRecoveryWrapper(materialised::Wrapper<core::UserRecovery>),
    ListDescriptor(ListDescriptor),
    CoreEntityCounts(materialised::CoreEntityCounts),
    DeploymentCounts(materialised::DeploymentCounts),
    InstanceCounts(materialised::InstanceCounts),
    NodeCounts(materialised::NodeCounts),
    ValueCounts(materialised::ValueCounts),
    ReconcilingEntityCounts(materialised::ReconcilingEntityCounts),
    NodeInviteWrapper(materialised::Wrapper<core::NodeInvite>),
    NodeProfileWrapper(materialised::Wrapper<core::NodeProfile>),
    ServiceAccountWrapper(materialised::Wrapper<core::ServiceAccount>),
    InstanceSessionWrapper(materialised::Wrapper<core::InstanceSession>),
    AgentSessionInviteWrapper(materialised::Wrapper<core::AgentSessionInvite>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedStateLeaf {
    pub value: ReportedStateLeafValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReportedStateLeafValue {
    InstanceStatus(reported::InstanceStatus),
    NodeObservedStatus(reported::NodeObservedStatus),
    LogChunk(reported::LogChunk),
    DeploymentMetricsChunk(reported::DeploymentMetricsChunk),
    NodeMetricsChunk(reported::NodeMetricsChunk),
    U64(u64),
    ListDescriptor(ListDescriptor),
    ReportedEntityCounts(materialised::ReportedEntityCounts),
    InstanceStatusCounts(materialised::InstanceStatusCounts),
    NodeStatusCounts(materialised::NodeStatusCounts),
    NodeReportedStatus(reported::NodeReportedStatus),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListDescriptor {
    pub count: u64,
}
