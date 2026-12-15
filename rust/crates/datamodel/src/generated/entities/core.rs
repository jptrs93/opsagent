// @generated from the module entities/core of datamodel/model.root. Do not edit.

mod acme_issuance_attempt;
mod agent_session;
mod agent_session_invite;
mod asset;
mod asset_content;
mod asset_directory;
mod authz;
mod authz_grant;
mod authz_grant_template;
mod deployment;
mod instance;
mod instance_session;
mod network_policy;
mod nix_store_reset;
mod node;
mod node_access_policy;
mod node_invite;
mod node_profile;
mod plain_value;
mod root_key;
mod scalars;
mod secret;
mod secret_keyslot;
mod service_account;
mod space;
mod space_domain_policy;
mod supporting;
mod system_config;
mod user;
mod user_invite;
mod user_recovery;
mod user_session;
mod vault_directory;

pub use acme_issuance_attempt::{
    AcmeChallengeAnswer, AcmeChallengeReadyReport, AcmeIssuanceAttempt, AcmeIssuanceFailure,
    AcmeIssuanceState, AcmeIssuedCertificate,
};
pub use agent_session::{AgentSession, AgentSessionStatus, AgentToken};
pub use agent_session_invite::AgentSessionInvite;
pub use asset::{Asset, AssetFs};
pub use asset_content::*;
pub use asset_directory::AssetDirectory;
pub use authz::{
    AuthzAccessPermission, AuthzAccessRule, AuthzAllServiceAccounts, AuthzAllSpaces, AuthzAllow,
    AuthzArgument, AuthzAssetPermission, AuthzAssetRule, AuthzAssetRuleSpaces,
    AuthzAssetTemplateRule, AuthzAssetTemplateRuleSpaces, AuthzClusterPermission, AuthzClusterRule,
    AuthzDeny, AuthzDeploymentPermission, AuthzDeploymentRule, AuthzDeploymentRuleScope,
    AuthzDeploymentTemplateRule, AuthzDeploymentTemplateRuleScope, AuthzDeploymentValues,
    AuthzNetworkPolicyPermission, AuthzNetworkPolicyRule, AuthzNodeAccessPolicyPermission,
    AuthzNodeAccessPolicyRule, AuthzNodePermission, AuthzNodeRule, AuthzPlainValuePermission,
    AuthzPlainValueRule, AuthzPlainValueRuleSpaces, AuthzPlainValueTemplateRule,
    AuthzPlainValueTemplateRuleSpaces, AuthzRule, AuthzRuleEffect, AuthzRuleKind, AuthzRules,
    AuthzSecretPermission, AuthzSecretRule, AuthzSecretRuleSpaces, AuthzSecretTemplateRule,
    AuthzSecretTemplateRuleSpaces, AuthzServiceAccountPermission, AuthzServiceAccountRule,
    AuthzServiceAccountRuleServiceAccounts, AuthzServiceAccountTemplateRule,
    AuthzServiceAccountTemplateRuleServiceAccounts, AuthzServiceAccountValues,
    AuthzSpaceDomainPolicyPermission, AuthzSpaceDomainPolicyRule, AuthzSpacePermission,
    AuthzSpaceRule, AuthzSpaceValues, AuthzTemplateRule, AuthzTemplateRuleEffect,
    AuthzTemplateRuleKind, AuthzUserPermission, AuthzUserRule,
};
pub use authz_grant::{
    AuthzAllUsers, AuthzArgumentBinding, AuthzArgumentBindingValues, AuthzExactServiceAccounts,
    AuthzExactUsers, AuthzGrant, AuthzGrantBuiltin, AuthzGrantGrant, AuthzGrantUsers,
    AuthzTemplateGrant,
};
pub use authz_grant_template::{
    AuthzArgumentKind, AuthzGrantTemplate, AuthzGrantTemplateSpec, AuthzTemplateArgument,
};
pub use deployment::{
    AcmeCertSource, AcmeChallenge, AddressEnv, AnyNode, AssetEnv, AssetMount,
    ContainerReadinessSignal, ContainerResources, ContainerRuntime, ContainerRuntimeEnvVars,
    ContainerSpec, ContainerSpecSource, ContainerSpecUpgradeStrategy, CrossDeploymentMount,
    DedicatedNodesScheduling, DefaultVolumeMount, Deployment, DeploymentSpec,
    DeploymentSpecWorkload, DeviceRequest, HostMount, HttpBackendProtocol, HttpsConfig,
    HttpsConfigCertSource, Ingress, IngressConfig, IngressListen, IngressListenAddresses,
    IngressListenNode, IpFilter, IpFilterMode, IpFilterPrefix, LiteralEnv, NetworkingConfig,
    NetworkingMode, NixImageBuild, PlainValueEnv, PortForward, PortForwardProtocol, Recreate,
    RemoteImage, Rollover, Scheduling, SchedulingPlacement, SecretCertSource, SecretEnv,
    SpecificNode, TlsPassthroughConfig,
};
pub use instance::{DeploymentRef, Instance, InstanceEnding, InstanceTarget, PendingResource};
pub use instance_session::InstanceSession;
pub use network_policy::{
    DeploymentPeer, NetPortMatch, NetProtocol, NetworkPolicy, NetworkPolicyAction,
    NetworkPolicyPeer, NetworkPolicyPeerTarget, PortRange, SpacePeer,
};
pub use nix_store_reset::NixStoreReset;
pub use node::{
    CpuArchitecture, Node, NodeCapacity, NodeDevice, NodeLifecycleStatus, NodeOperator,
    NodeReported, NodeReportedHostAddresses, NodeReportedUnderlayAddress, NodeRole, NodeSoftware,
    RunningRelease, SoftwareRelease,
};
pub use node_access_policy::{
    AllNodePermissions, AllNodes, ExactNodePermissions, ExactNodes, NodeAccessBuiltin,
    NodeAccessEffect, NodeAccessPolicy, NodeAccessPolicyNodes, NodeAccessRule, NodeAccessSelector,
    NodeAccessSelectorPermissions, NodeAccessSelectorSpaces, NodePermission,
};
pub use node_invite::NodeInvite;
pub use node_profile::{AuthorizedKey, NodeProfile, SshAccess, SshKeysMode, SshServer, Sudo};
pub use plain_value::{PlainValue, PlainValueFs};
pub use root_key::RootKey;
pub use scalars::{
    ContainerPath, DomainPattern, EnvKey, FileName, HostPath, Hostname, Identifier, Label, Name,
    NixCommit, NixTarget, NonEmptyBytes, NonEmptyString, Port, PositiveU32, PositiveU64,
    SingletonId, SpaceNumber,
};
pub use secret::{SealedSecret, Secret, SecretFs};
pub use secret_keyslot::{FormerRootKey, MachineKey, SecretKeyslot, SecretKeyslotWrapping};
pub use service_account::ServiceAccount;
pub use space::Space;
pub use space_domain_policy::{
    AllDomains, ExactDomains, SpaceDomainEffect, SpaceDomainPolicy, SpaceDomainRule,
    SpaceDomainSelector, SpaceDomainSelectorDomains, SpaceDomainSelectorSpaces,
};
pub use supporting::{
    AssetRef, DeviceKind, FilePermission, IPv4Address, IPv4Prefix, IPv6Address, IPv6Prefix,
    PlainValueRef, SecretRef,
};
pub use system_config::{
    ArchiveSettings, AuthSettings, BackupSettings, BoolSetting, BoolSettingValue,
    ClusterListenSettings, ClusterSettings, HttpWebSettings, HttpsWebSettings, LargeAssetsSettings,
    RepoSettings, StringSetting, StringSettingValue, SystemConfig,
};
pub use user::{User, UserAuthentication, UserStatus, WebAuthnCredential};
pub use user_invite::{UserInvite, UserInviteGrants};
pub use user_recovery::UserRecovery;
pub use user_session::UserSession;
pub use vault_directory::VaultDirectory;
