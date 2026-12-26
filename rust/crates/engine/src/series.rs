//! Entity tags from the model. The version key sorts by entity then version.
use datamodel::operations::EntityType;
use matstate::SeriesSpec;

pub const DEPLOYMENT: u32 = EntityType::Deployment as u32;
pub const INGRESS: u32 = EntityType::Ingress as u32;
pub const INSTANCE: u32 = EntityType::Instance as u32;
pub const NODE: u32 = EntityType::Node as u32;
pub const SECRET: u32 = EntityType::Secret as u32;
pub const PLAIN_VALUE: u32 = EntityType::PlainValue as u32;
pub const ASSET_CONTENT: u32 = EntityType::AssetContent as u32;
pub const ASSET: u32 = EntityType::Asset as u32;
pub const NETWORK_POLICY: u32 = EntityType::NetworkPolicy as u32;
pub const SPACE: u32 = EntityType::Space as u32;
pub const USER: u32 = EntityType::User as u32;
pub const VAULT_DIRECTORY: u32 = EntityType::VaultDirectory as u32;
pub const ASSET_DIRECTORY: u32 = EntityType::AssetDirectory as u32;
pub const GRANT_TEMPLATE: u32 = EntityType::AuthzGrantTemplate as u32;
pub const GRANT: u32 = EntityType::AuthzGrant as u32;
pub const SYSTEM_CONFIG: u32 = EntityType::SystemConfig as u32;
pub const INSTANCE_STATUS: u32 = EntityType::InstanceStatus as u32;
pub const NODE_OBSERVED_STATUS: u32 = EntityType::NodeObservedStatus as u32;
pub const AGENT_SESSION: u32 = EntityType::AgentSession as u32;
pub const USER_SESSION: u32 = EntityType::UserSession as u32;
pub const NIX_STORE_GENERATION: u32 = EntityType::NixStoreGeneration as u32;
pub const GUARD_KEY: u32 = EntityType::GuardKey as u32;
pub const SPACE_DOMAIN_POLICY: u32 = EntityType::SpaceDomainPolicy as u32;
pub const NODE_ACCESS_POLICY: u32 = EntityType::NodeAccessPolicy as u32;
pub const LOG_CHUNK: u32 = EntityType::LogChunk as u32;
pub const DEPLOYMENT_METRICS: u32 = EntityType::DeploymentMetricsChunk as u32;
pub const NODE_METRICS: u32 = EntityType::NodeMetricsChunk as u32;
pub const ACME_ISSUANCE: u32 = EntityType::AcmeIssuanceAttempt as u32;
pub const USER_INVITE: u32 = EntityType::UserInvite as u32;
pub const USER_RECOVERY: u32 = EntityType::UserRecovery as u32;
pub const NODE_INVITE: u32 = EntityType::NodeInvite as u32;
pub const NODE_PROFILE: u32 = EntityType::NodeProfile as u32;
pub const NODE_REPORTED_STATUS: u32 = EntityType::NodeReportedStatus as u32;
pub const SERVICE_ACCOUNT: u32 = EntityType::ServiceAccount as u32;
pub const INSTANCE_SESSION: u32 = EntityType::InstanceSession as u32;
pub const CUSTODIAL_KEY: u32 = EntityType::CustodialKey as u32;
pub const CUSTODIAN_PAIR: u32 = EntityType::CustodianPair as u32;
pub const CUSTODIAL_KEY_RECOVERY: u32 = EntityType::CustodialKeyRecovery as u32;
pub const GUARD_KEY_RECOVERY: u32 = EntityType::GuardKeyRecovery as u32;
pub const AGENT_INVITE: u32 = EntityType::AgentSessionInvite as u32;

pub fn series() -> [SeriesSpec; EntityType::ALL.len()] {
    EntityType::ALL.map(|t| SeriesSpec {
        id: t as u32,
        key_length: 12,
    })
}

pub fn reported(id: u32) -> bool {
    EntityType::is_reported(id)
}
pub const CONTROL_WRITE: u32 = EntityType::ControlWrite as u32;
pub const CUSTODIAN_CONTRIBUTION: u32 = EntityType::CustodianContribution as u32;
pub const USER_KEY: u32 = EntityType::UserKey as u32;
pub const USER_SIGNING_KEY: u32 = EntityType::UserSigningKey as u32;
pub const USER_INVITE_KEY: u32 = EntityType::UserInviteKey as u32;
pub const NODE_INVITE_KEY: u32 = EntityType::NodeInviteKey as u32;
pub const USER_RECOVERY_KEY: u32 = EntityType::UserRecoveryKey as u32;
pub const AGENT_INVITE_KEY: u32 = EntityType::AgentSessionInviteKey as u32;
pub const AGENT_SIGNING_KEY: u32 = EntityType::AgentSigningKey as u32;
