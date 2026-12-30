// @generated from the module entities/core of datamodel/model.root. Do not edit.

mod acme_issuance_attempt;
mod agent_session_invite;
mod agent_session_invite_key;
mod agent_signing_key;
mod asset;
mod asset_content;
mod asset_directory;
mod asset_placement;
mod authz;
mod authz_grant;
mod authz_grant_template;
mod control_write;
mod custodial_key;
mod custodial_key_recovery;
mod custodian_contribution;
mod custodian_pair;
mod deployment;
mod domain_allocation;
mod guard_key;
mod guard_key_recovery;
mod ingress;
mod instance;
mod instance_session;
mod network_policy;
mod nix_store_generation;
mod node;
mod node_access_policy;
mod node_invite;
mod node_invite_key;
mod node_profile;
mod participant_connectivity;
mod plain_value;
mod plain_value_placement;
mod principal_inventory;
mod root_bundle;
mod scalars;
mod secret;
mod secret_placement;
mod service_account;
mod source;
mod space;
mod supporting;
mod system_config;
mod user;
mod user_invite;
mod user_invite_key;
mod user_key;
mod user_profile;
mod user_recovery;
mod user_recovery_key;
mod user_signing_key;
mod vault_directory;

pub use acme_issuance_attempt::{
    AcmeChallengeAnswer, AcmeChallengeReadyReport, AcmeFailureReason, AcmeIssuanceAttempt,
    AcmeIssuanceFailure, AcmeIssuanceState, AcmeIssuedCertificate,
};
pub use agent_session_invite::{
    AgentSessionInvite, AgentSessionInviteStatus, LogicalAgentSessionInvite,
};
pub use agent_session_invite_key::AgentSessionInviteKey;
pub use agent_signing_key::{AgentSigningKey, AgentSigningKeyStatus};
pub use asset::Asset;
pub use asset_content::{
    AssetArchive, AssetContent, AssetContentState, Attached, Deleting, LogicalAssetContent,
    Unclaimed, UploadSessionKind,
};
pub use asset_directory::{AssetDirectory, LogicalAssetDirectory};
pub use asset_placement::{AssetPlacement, LogicalAssetPlacement};
pub use authz::{
    AuthzAllSpaces, AuthzAllow, AuthzAssetPermission, AuthzAssetRule, AuthzClusterAccessPermission,
    AuthzClusterAccessRule, AuthzClusterCustodyPermission, AuthzClusterCustodyRule,
    AuthzClusterPermission, AuthzClusterRule, AuthzClusterServiceAccountPermission,
    AuthzClusterServiceAccountRule, AuthzClusterServiceAccountValues, AuthzClusterSourcePermission,
    AuthzClusterSourceRule, AuthzCustodyPermission, AuthzCustodyRule, AuthzDeny,
    AuthzDeploymentPermission, AuthzDeploymentRule, AuthzDeploymentValues,
    AuthzDomainAllocationPermission, AuthzDomainAllocationRule, AuthzNetworkPolicyPermission,
    AuthzNetworkPolicyRule, AuthzNodeAccessPolicyPermission, AuthzNodeAccessPolicyRule,
    AuthzNodePermission, AuthzNodeRule, AuthzPlainValuePermission, AuthzPlainValueRule,
    AuthzSecretPermission, AuthzSecretRule, AuthzServiceAccountPermission, AuthzServiceAccountRule,
    AuthzServiceAccountValues, AuthzSourcePermission, AuthzSourceRule, AuthzSourceValues,
    AuthzSpaceAccessPermission, AuthzSpaceAccessRule, AuthzSpaceAdministrationPermission,
    AuthzSpaceAdministrationRule, AuthzSpacePermission, AuthzSpaceRule, AuthzSpaceSourcePermission,
    AuthzSpaceSourceRule, AuthzSpaceValues, AuthzUserPermission, AuthzUserRule, ClusterRule,
    ClusterRuleEffect, ClusterRuleKind, ClusterRules, SpaceRule, SpaceRuleEffect, SpaceRuleKind,
    SpaceRules,
};
pub use authz_grant::{
    AuthzAllUsers, AuthzExactClusterServiceAccounts, AuthzExactServiceAccounts, AuthzExactUsers,
    ClusterGrant, ClusterGrantBuiltin, ClusterGrantSubjects, ClusterGrantTerms,
    ClusterGrantTermsGrant, SpaceGrant, SpaceGrantSubjects, SpaceGrantTerms, SpaceGrantTermsGrant,
    SpaceTemplateBinding, SuggestedGrant, SuggestedGrantSuggestion, SuggestedSpaceGrant,
};
pub use authz_grant_template::{
    ClusterGrantTemplate, ClusterTemplateBuiltin, SpaceGrantTemplate, SpaceTemplateBuiltin,
};
pub use control_write::ControlWrite;
pub use custodial_key::{CustodialKey, CustodialKeyState, Established, Pending};
pub use custodial_key_recovery::{
    CustodialKeyRecovery, CustodialKeyRecoveryMaterial, LogicalCustodialKeyRecovery, Standard,
    Threshold,
};
pub use custodian_contribution::{CustodianContribution, MintOffer, MintTerms, MintTermsHolder};
pub use custodian_pair::{CustodianPair, CustodianPairHolder, LeaderAndStandbys, ShareProof};
pub use deployment::{
    AddressEnv, AssetEnv, AssetMount, AtPath, Container, ContainerReadinessSignal,
    ContainerResources, ContainerRuntime, ContainerRuntimeDefaultVolume, ContainerRuntimeEnvVars,
    ContainerSource, ContainerSpec, ContainerSpecUpgradeStrategy, CrossDeploymentMount,
    DedicatedNodesScheduling, DefaultPath, Deployment, DeploymentAddress, DeploymentDependencies,
    DeploymentSpec, DeploymentTarget, DeploymentVolume, DeviceRequest, DynamicScheduling,
    HostMount, IpFilter, IpFilterMode, IpFilterPrefix, LiteralEnv, LogicalDeployment,
    NetworkingConfig, NetworkingConfigConnectsTo, NetworkingMode, NixImageBuild, NoVolume,
    OwnAddressEnv, OwnSpace, PlainValueEnv, PortForward, PortForwardProtocol, Recreate,
    RemoteImage, Rollover, Scheduling, SchedulingPlacement, SecretEnv,
};
pub use domain_allocation::DomainAllocation;
pub use guard_key::GuardKey;
pub use guard_key_recovery::{GuardKeyRecovery, LogicalGuardKeyRecovery};
pub use ingress::{
    AcmeCertSource, AcmeChallenge, AnyNode, HttpBackendProtocol, HttpsConfig,
    HttpsConfigCertSource, HttpsRoute, Ingress, IngressConfig, IngressListen,
    IngressListenAddresses, IngressListenNode, IngressTarget, SecretCertSource, SpecificNode,
    TlsPassthroughConfig,
};
pub use instance::{DeploymentRef, Instance, InstanceEnding, InstanceTarget, PendingResource};
pub use instance_session::{InstanceSession, LogicalInstanceSession};
pub use network_policy::{
    DeploymentPeer, NetPortMatch, NetProtocol, NetworkPolicy, NetworkPolicyAction,
    NetworkPolicyPeer, NetworkPolicyPeerTarget, PortRange, SpacePeer,
};
pub use nix_store_generation::NixStoreGeneration;
pub use node::{
    ContainerCapability, CpuArchitecture, InlineNodeProfile, LogicalNode, Node, NodeCapabilities,
    NodeCapacity, NodeDevice, NodeLifecycleStatus, NodeOperator, NodeProfileChoice,
    NodeProfileReference, NodeRelease, NodeReported, NodeReportedHostAddresses,
    NodeReportedUnderlayAddress, NodeSignatureScheme, NodeSigningKey, ProxyRelease, RunningRelease,
};
pub use node_access_policy::{
    AllNodePermissions, AllNodes, ExactNodePermissions, ExactNodes, NodeAccessBuiltin,
    NodeAccessEffect, NodeAccessPolicy, NodeAccessPolicyNodes, NodeAccessRule, NodeAccessSelector,
    NodeAccessSelectorPermissions, NodeAccessSelectorSpaces, NodePermission,
};
pub use node_invite::{LogicalNodeInvite, NodeInvite, NodeInviteStatus};
pub use node_invite_key::NodeInviteKey;
pub use node_profile::{
    AuthorizedKey, LogicalNodeProfile, NodeProfile, SshAccess, SshKeysMode, SshServer, Sudo,
};
pub use participant_connectivity::ParticipantConnectivity;
pub use plain_value::{LogicalPlainValue, PlainValue};
pub use plain_value_placement::{LogicalPlainValuePlacement, PlainValuePlacement};
pub use principal_inventory::{KeyMaterialStatus, LogicalPrincipalInventory, PrincipalInventory};
pub use root_bundle::{
    RootBundle, RootBundleFile, RootSignature, RootWriteProof, SealedCopy, WrappingKeyRef,
};
pub use scalars::{
    AccountName, AcmeKeyAuthorization, AcmeToken, ContainerPath, DeploymentName, DeviceId,
    DeviceModel, DomainPattern, EnvKey, FileName, HostPath, Hostname, Identifier, ImageReference,
    Label, Name, NixCommit, NixTarget, NonEmptyBytes, NonEmptyString, Port, PositiveU32,
    PositiveU64, SingletonId, SoftwareVersion, SpaceNumber,
};
pub use secret::{CustodialSealed, GuardSeal, LogicalSecret, Secret, SystemSecretPurpose};
pub use secret_placement::{LogicalSecretPlacement, SecretPlacement};
pub use service_account::{
    ClusterServiceAccount, ServiceAccountRef, ServiceAccountRefAccount, SpaceServiceAccount,
};
pub use source::{
    PinnedInput, SignedInput, Source, SourceImage, SourceOrigin, SourceRef, SourceRepository,
    SourceVerification,
};
pub use space::Space;
pub use supporting::{
    AssetRef, DeviceKind, FilePermission, IPv4Address, IPv4Prefix, IPv6Address, IPv6Prefix,
    PlainValueRef, SecretRef,
};
pub use system_config::{
    Acme, AnyAddress, ArchiveOff, ArchiveOn, ArchiveOnStore, AuthSettings, BackupOff, BackupOn,
    BoolSetting, BoolSettingValue, CertificateSecret, ClusterListener, ClusterSettings,
    ClusterSettingsArchive, ClusterSettingsAssets, ClusterSettingsHost, CustodySuite, Days,
    Discovery, ExternalMember, ExternalPublic, Forever, HostStore, ListenAddress,
    ListenAddressAddress, LocalCa, LogicalSystemConfig, ManagedHost, PlainHttp, PublicEndpoint,
    PublicListener, PublicListenerTls, Retention, RetentionKeep, RetentionPolicy, Routing,
    S3Target, SelfHosted, SelfHostedBackup, StringSetting, StringSettingValue, SystemConfig,
};
pub use user::{LogicalUser, User, UserStatus};
pub use user_invite::{LogicalUserInvite, UserInvite, UserInviteStatus};
pub use user_invite_key::UserInviteKey;
pub use user_key::{
    ExternalSigningKey, P256SigningKey, UserKey, UserKeyMaterial, UserKeyStatus, WebAuthnKey,
};
pub use user_profile::{LogicalUserProfile, UserProfile};
pub use user_recovery::{UserRecovery, UserRecoveryStatus};
pub use user_recovery_key::UserRecoveryKey;
pub use user_signing_key::{UserSigningKey, UserSigningKeyStatus};
pub use vault_directory::{LogicalVaultDirectory, VaultDirectory};
