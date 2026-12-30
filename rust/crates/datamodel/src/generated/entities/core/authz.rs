// @generated from datamodel/entities/core/authz.dm. Do not edit.

use super::SpaceNumber;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAllow {
    pub delegation_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeny {
    pub delegated_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterRule {
    pub effect: ClusterRuleEffect,
    pub kind: ClusterRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterRuleKind {
    AuthzNodeRule(AuthzNodeRule),
    AuthzSpaceRule(AuthzSpaceRule),
    AuthzNodeAccessPolicyRule(AuthzNodeAccessPolicyRule),
    AuthzDomainAllocationRule(AuthzDomainAllocationRule),
    AuthzClusterRule(AuthzClusterRule),
    AuthzUserRule(AuthzUserRule),
    AuthzClusterAccessRule(AuthzClusterAccessRule),
    AuthzClusterCustodyRule(AuthzClusterCustodyRule),
    AuthzClusterSourceRule(AuthzClusterSourceRule),
    AuthzSpaceAdministrationRule(AuthzSpaceAdministrationRule),
    AuthzClusterServiceAccountRule(AuthzClusterServiceAccountRule),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterRules {
    pub rules: Vec<ClusterRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceRule {
    pub effect: SpaceRuleEffect,
    pub kind: SpaceRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceRuleKind {
    AuthzDeploymentRule(AuthzDeploymentRule),
    AuthzSecretRule(AuthzSecretRule),
    AuthzPlainValueRule(AuthzPlainValueRule),
    AuthzAssetRule(AuthzAssetRule),
    AuthzNetworkPolicyRule(AuthzNetworkPolicyRule),
    AuthzServiceAccountRule(AuthzServiceAccountRule),
    AuthzCustodyRule(AuthzCustodyRule),
    AuthzSpaceAccessRule(AuthzSpaceAccessRule),
    AuthzSpaceSourceRule(AuthzSpaceSourceRule),
    AuthzSourceRule(AuthzSourceRule),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceRules {
    pub rules: Vec<SpaceRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeploymentRule {
    pub permissions: Vec<AuthzDeploymentPermission>,
    pub targets: Option<AuthzDeploymentValues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSecretRule {
    pub permissions: Vec<AuthzSecretPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzPlainValueRule {
    pub permissions: Vec<AuthzPlainValuePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAssetRule {
    pub permissions: Vec<AuthzAssetPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzNetworkPolicyRule {
    pub permissions: Vec<AuthzNetworkPolicyPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterServiceAccountRule {
    pub permissions: Vec<AuthzClusterServiceAccountPermission>,
    pub targets: Option<AuthzClusterServiceAccountValues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzServiceAccountRule {
    pub permissions: Vec<AuthzServiceAccountPermission>,
    pub targets: Option<AuthzServiceAccountValues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzNodeRule {
    pub permissions: Vec<AuthzNodePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceRule {
    pub permissions: Vec<AuthzSpacePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzNodeAccessPolicyRule {
    pub permissions: Vec<AuthzNodeAccessPolicyPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDomainAllocationRule {
    pub permissions: Vec<AuthzDomainAllocationPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterRule {
    pub permissions: Vec<AuthzClusterPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzUserRule {
    pub permissions: Vec<AuthzUserPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterAccessRule {
    pub permissions: Vec<AuthzClusterAccessPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzCustodyRule {
    pub permissions: Vec<AuthzCustodyPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceAccessRule {
    pub permissions: Vec<AuthzSpaceAccessPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterCustodyRule {
    pub permissions: Vec<AuthzClusterCustodyPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterSourceRule {
    pub permissions: Vec<AuthzClusterSourcePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceSourceRule {
    pub permissions: Vec<AuthzSpaceSourcePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSourceRule {
    pub permissions: Vec<AuthzSourcePermission>,
    pub targets: Option<AuthzSourceValues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceAdministrationRule {
    pub permissions: Vec<AuthzSpaceAdministrationPermission>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuthzAllSpaces {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceValues {
    pub values: Vec<SpaceNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeploymentValues {
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzClusterServiceAccountValues {
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzServiceAccountValues {
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSourceValues {
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzDeploymentPermission {
    View = 1,
    ViewLogs = 2,
    Write = 3,
    Delete = 4,
    UseHostMounts = 5,
    UseHostNetwork = 6,
    UsePrivilegedPorts = 7,
    ManageIngress = 8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSecretPermission {
    View = 1,
    Reveal = 2,
    Write = 3,
    Delete = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzCustodyPermission {
    Rotate = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzPlainValuePermission {
    View = 1,
    Write = 2,
    Delete = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzAssetPermission {
    View = 1,
    Write = 2,
    Delete = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzNetworkPolicyPermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzClusterServiceAccountPermission {
    View = 1,
    Manage = 2,
    RunAs = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzServiceAccountPermission {
    View = 1,
    Manage = 2,
    RunAs = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzNodePermission {
    View = 1,
    ViewLogs = 2,
    Enrol = 3,
    Update = 4,
    Evict = 5,
    Upgrade = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSpacePermission {
    Manage = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzNodeAccessPolicyPermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzDomainAllocationPermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzClusterPermission {
    View = 1,
    Configure = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzUserPermission {
    View = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzClusterAccessPermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSpaceAccessPermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzClusterCustodyPermission {
    Rotate = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzClusterSourcePermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSpaceSourcePermission {
    View = 1,
    Manage = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSourcePermission {
    Use = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzSpaceAdministrationPermission {
    Recover = 1,
}
