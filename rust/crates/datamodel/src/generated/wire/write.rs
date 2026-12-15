// @generated from datamodel/wire/write.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OperationError {
    pub rejection: OperationErrorRejection,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OperationErrorRejection {
    Malformed(Malformed),
    RuleRejection(RuleRejection),
    AccessRejection(AccessRejection),
    Stale(Stale),
    LawViolations(LawViolations),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum LawLevel {
    Value = 1,
    Instance = 2,
    Entity = 3,
    Global = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum LawOwnerKind {
    Root = 1,
    Child = 2,
    Mat = 3,
    Scalar = 4,
    Enum = 5,
    Group = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum LawKind {
    Written = 1,
    Key = 2,
    Exists = 3,
    Transitions = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LawIdentity {
    pub module: u32,
    pub level: LawLevel,
    pub owner: LawOwnerKind,
    pub owner_n: u32,
    pub kind: LawKind,
    pub n: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Path {
    pub steps: Vec<PathStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PathStep {
    pub kind: PathStepKind,
    pub n: u64,
    pub key: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum PathStepKind {
    Field = 1,
    Index = 2,
    MapKey = 3,
    Alternative = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Violation {
    pub law: LawIdentity,
    pub paths: Vec<Path>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationPaths {
    pub mutation: u32,
    pub paths: Vec<Path>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Malformed {
    pub reason: MalformedReason,
    pub at: Vec<MutationPaths>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum MalformedReason {
    OperationUnknown = 1,
    NoMutations = 2,
    Header = 3,
    Body = 4,
    EntityTwice = 5,
    ValueType = 6,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuleRejection {
    pub operation_id: u32,
    pub rule: OperationRule,
    pub mutations: Vec<u32>,
    pub entities: Vec<EntityRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum OperationRule {
    NotWritable = 1,
    BuiltinStated = 2,
    VolumeIdStated = 3,
    Unchanged = 4,
    AssetContentNotStored = 5,
    NodeFieldsFixed = 6,
    NodeStatusChange = 7,
    DeploymentNotStopped = 8,
    NodeInviteForm = 9,
    NodeHasDeployments = 10,
    NodeSoftware = 11,
    AgentSessionInviteForm = 12,
    MoveShape = 20,
    MoveSameSpace = 21,
    MoveReferrersDiffer = 22,
    MoveMutationsDiffer = 23,
    MoveToSystemSecret = 24,
    MoveNotStopped = 26,
    MoveReferrerPinsOldVersion = 27,
    MoveNamedBySettings = 28,
    MoveContentNotLocal = 29,
    MoveOfSystemSecret = 30,
    SettingsLargeAssetsNotLocal = 42,
    SecretsLocked = 43,
    SettingsWebCertificate = 44,
    SettingsListeners = 45,
    StatusVersionsNotInOrder = 60,
    AcmeFailureShape = 70,
    AcmeFailureChangesMore = 71,
    AcmeReportShape = 80,
    AcmeReportChangesMore = 81,
    AcmeReportRetryTooLate = 82,
    AcmeCertificateShape = 90,
    AcmeCertificateChangesMore = 91,
    AcmeCertificateInvalid = 92,
    NodeEnrollmentShape = 100,
    NodeEnrollmentForm = 101,
    NodeEnrollmentInviteClosed = 102,
    NodeEnrollmentUnderlayFamily = 103,
    SecretValueShape = 110,
    SecretPlacementShape = 120,
    ViewedUpdatesShape = 130,
    ViewedUpdateChangesMore = 131,
    ViewedUpdateForm = 132,
    AgentSessionRequestExpired = 133,
    UserApprovalShape = 140,
    UserApprovalChangesMore = 141,
    NodeReportShape = 150,
    NodeReportChangesMore = 151,
    NodeReportForm = 152,
    NodeReportUnderlayFamily = 153,
    NodeStatusShape = 160,
    NodeStatusForm = 161,
    InstanceSessionShape = 170,
    InstanceSessionAccount = 171,
    AgentSessionRequestShape = 180,
    AgentSessionRequestForm = 181,
    AgentSessionRequestInviteClosed = 182,
    AgentSessionRequestPending = 183,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntityRef {
    pub entity_type: u32,
    pub entity_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessRejection {
    pub items: Vec<AccessRejectionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessRejectionItem {
    pub mutation: u32,
    pub paths: Vec<Path>,
    pub permission: AccessRejectionItemPermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AccessRejectionItemPermission {
    AuthzDeploymentPermission(core::AuthzDeploymentPermission),
    AuthzSecretPermission(core::AuthzSecretPermission),
    AuthzPlainValuePermission(core::AuthzPlainValuePermission),
    AuthzAssetPermission(core::AuthzAssetPermission),
    AuthzNetworkPolicyPermission(core::AuthzNetworkPolicyPermission),
    AuthzServiceAccountPermission(core::AuthzServiceAccountPermission),
    AuthzNodePermission(core::AuthzNodePermission),
    AuthzSpacePermission(core::AuthzSpacePermission),
    AuthzNodeAccessPolicyPermission(core::AuthzNodeAccessPolicyPermission),
    AuthzSpaceDomainPolicyPermission(core::AuthzSpaceDomainPolicyPermission),
    AuthzClusterPermission(core::AuthzClusterPermission),
    AuthzUserPermission(core::AuthzUserPermission),
    AuthzAccessPermission(core::AuthzAccessPermission),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stale {
    pub mutations: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LawViolations {
    pub mutations: Vec<MutationViolations>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationViolations {
    pub violations: Vec<Violation>,
}
