// @generated from datamodel/materialised/core_state_tree.dm. Do not edit.

use super::WriteMetadata;
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wrapper<T> {
    pub metadata: WriteMetadata,
    pub value: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreStateTree {
    pub cluster: ClusterState,
    pub spaces: Vec<SpaceState>,
    pub users: Vec<Wrapper<core::User>>,
    pub sessions: Vec<UserSessions>,
    pub counts: CoreCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterState {
    pub system_config: Wrapper<core::SystemConfig>,
    pub nodes: Vec<Wrapper<core::Node>>,
    pub network_policies: Vec<Wrapper<core::NetworkPolicy>>,
    pub space_domain_policies: Vec<Wrapper<core::SpaceDomainPolicy>>,
    pub node_access_policies: Vec<Wrapper<core::NodeAccessPolicy>>,
    pub grant_templates: Vec<Wrapper<core::AuthzGrantTemplate>>,
    pub grants: Vec<Wrapper<core::AuthzGrant>>,
    pub nix_store_resets: Vec<Wrapper<core::NixStoreReset>>,
    pub keyslots: Vec<Wrapper<core::SecretKeyslot>>,
    pub root_keys: Vec<Wrapper<core::RootKey>>,
    pub acme: Vec<AcmeHostnameState>,
    pub user_invites: Vec<Wrapper<core::UserInvite>>,
    pub user_recoveries: Vec<Wrapper<core::UserRecovery>>,
    pub node_invites: Vec<Wrapper<core::NodeInvite>>,
    pub node_profiles: Vec<Wrapper<core::NodeProfile>>,
    pub service_accounts: Vec<Wrapper<core::ServiceAccount>>,
    pub instance_sessions: Vec<Wrapper<core::InstanceSession>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeHostnameState {
    pub hostname: String,
    pub attempts: Vec<Wrapper<core::AcmeIssuanceAttempt>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceState {
    pub space: Wrapper<core::Space>,
    pub deployments: Vec<DeploymentState>,
    pub secrets: Vec<SecretState>,
    pub plain_values: Vec<PlainValueState>,
    pub vault_directories: Vec<Wrapper<core::VaultDirectory>>,
    pub assets: Vec<AssetState>,
    pub asset_directories: Vec<Wrapper<core::AssetDirectory>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentState {
    pub id: u64,
    pub versions: Vec<Wrapper<Option<core::Deployment>>>,
    pub instances: Vec<Wrapper<core::Instance>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretState {
    pub id: u64,
    pub versions: Vec<Wrapper<core::Secret>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlainValueState {
    pub id: u64,
    pub versions: Vec<Wrapper<core::PlainValue>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetState {
    pub id: u64,
    pub versions: Vec<Wrapper<core::Asset>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserSessions {
    pub user_id: u64,
    pub agent_sessions: Vec<Wrapper<core::AgentSession>>,
    pub user_sessions: Vec<Wrapper<core::UserSession>>,
    pub agent_session_invites: Vec<Wrapper<core::AgentSessionInvite>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreCounts {
    pub deployments: DeploymentCounts,
    pub instances: InstanceCounts,
    pub nodes: NodeCounts,
    pub secrets: ValueCounts,
    pub plain_values: ValueCounts,
    pub assets: ValueCounts,
    pub network_policies: ReconcilingEntityCounts,
    pub spaces: ReconcilingEntityCounts,
    pub users: CoreEntityCounts,
    pub vault_directories: CoreEntityCounts,
    pub asset_directories: CoreEntityCounts,
    pub grant_templates: ReconcilingEntityCounts,
    pub grants: ReconcilingEntityCounts,
    pub system_config: ReconcilingEntityCounts,
    pub agent_sessions: CoreEntityCounts,
    pub user_sessions: CoreEntityCounts,
    pub nix_store_resets: ReconcilingEntityCounts,
    pub keyslots: CoreEntityCounts,
    pub space_domain_policies: ReconcilingEntityCounts,
    pub node_access_policies: ReconcilingEntityCounts,
    pub acme_attempts: CoreEntityCounts,
    pub user_invites: CoreEntityCounts,
    pub user_recoveries: CoreEntityCounts,
    pub node_invites: CoreEntityCounts,
    pub node_profiles: CoreEntityCounts,
    pub service_accounts: CoreEntityCounts,
    pub instance_sessions: CoreEntityCounts,
    pub root_keys: CoreEntityCounts,
    pub agent_session_invites: CoreEntityCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentCounts {
    pub total: u64,
    pub reconciling: u64,
    pub deleted: u64,
    pub pruned: u64,
    pub versions_total: u64,
    pub versions_reconciling: u64,
    pub versions_deleted: u64,
    pub versions_pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceCounts {
    pub total: u64,
    pub reconciling: u64,
    pub finalised: u64,
    pub deleted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeCounts {
    pub total: u64,
    pub reconciling: u64,
    pub evicted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ValueCounts {
    pub total: u64,
    pub reconciling: u64,
    pub pruned: u64,
    pub versions_total: u64,
    pub versions_reconciling: u64,
    pub versions_pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReconcilingEntityCounts {
    pub total: u64,
    pub reconciling: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreEntityCounts {
    pub total: u64,
    pub pruned: u64,
}
