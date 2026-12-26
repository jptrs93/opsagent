// @generated from datamodel/entities/core/authz.dm. Do not edit.

use super::{PositiveU32, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzRule {
    pub effect: AuthzRuleEffect,
    pub kind: AuthzRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzRuleKind {
    AuthzDeploymentRule(AuthzDeploymentRule),
    AuthzSecretRule(AuthzSecretRule),
    AuthzPlainValueRule(AuthzPlainValueRule),
    AuthzAssetRule(AuthzAssetRule),
    AuthzNetworkPolicyRule(AuthzNetworkPolicyRule),
    AuthzServiceAccountRule(AuthzServiceAccountRule),
    AuthzNodeRule(AuthzNodeRule),
    AuthzSpaceRule(AuthzSpaceRule),
    AuthzNodeAccessPolicyRule(AuthzNodeAccessPolicyRule),
    AuthzSpaceDomainPolicyRule(AuthzSpaceDomainPolicyRule),
    AuthzClusterRule(AuthzClusterRule),
    AuthzUserRule(AuthzUserRule),
    AuthzAccessRule(AuthzAccessRule),
    AuthzCustodyRule(AuthzCustodyRule),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateRule {
    pub effect: AuthzTemplateRuleEffect,
    pub kind: AuthzTemplateRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateRuleKind {
    AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule),
    AuthzSecretTemplateRule(AuthzSecretTemplateRule),
    AuthzPlainValueTemplateRule(AuthzPlainValueTemplateRule),
    AuthzAssetTemplateRule(AuthzAssetTemplateRule),
    AuthzNetworkPolicyRule(AuthzNetworkPolicyRule),
    AuthzServiceAccountTemplateRule(AuthzServiceAccountTemplateRule),
    AuthzNodeRule(AuthzNodeRule),
    AuthzSpaceRule(AuthzSpaceRule),
    AuthzNodeAccessPolicyRule(AuthzNodeAccessPolicyRule),
    AuthzSpaceDomainPolicyRule(AuthzSpaceDomainPolicyRule),
    AuthzClusterRule(AuthzClusterRule),
    AuthzUserRule(AuthzUserRule),
    AuthzAccessRule(AuthzAccessRule),
    AuthzCustodyTemplateRule(AuthzCustodyTemplateRule),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAllow {
    pub delegation_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeny {
    pub delegated_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzRules {
    pub rules: Vec<AuthzRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeploymentRule {
    pub permissions: Vec<AuthzDeploymentPermission>,
    pub scope: AuthzDeploymentRuleScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzDeploymentRuleScope {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
    AuthzDeploymentValues(AuthzDeploymentValues),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSecretRule {
    pub permissions: Vec<AuthzSecretPermission>,
    pub spaces: AuthzSecretRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzSecretRuleSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzCustodyRule {
    pub permissions: Vec<AuthzCustodyPermission>,
    pub spaces: AuthzCustodyRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzCustodyRuleSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
    AuthzClusterScope(AuthzClusterScope),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuthzClusterScope {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzPlainValueRule {
    pub permissions: Vec<AuthzPlainValuePermission>,
    pub spaces: AuthzPlainValueRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzPlainValueRuleSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAssetRule {
    pub permissions: Vec<AuthzAssetPermission>,
    pub spaces: AuthzAssetRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzAssetRuleSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzNetworkPolicyRule {
    pub permissions: Vec<AuthzNetworkPolicyPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzServiceAccountRule {
    pub permissions: Vec<AuthzServiceAccountPermission>,
    pub service_accounts: AuthzServiceAccountRuleServiceAccounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzServiceAccountRuleServiceAccounts {
    AuthzServiceAccountValues(AuthzServiceAccountValues),
    AuthzAllServiceAccounts(AuthzAllServiceAccounts),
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
pub struct AuthzSpaceDomainPolicyRule {
    pub permissions: Vec<AuthzSpaceDomainPolicyPermission>,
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
pub struct AuthzAccessRule {
    pub permissions: Vec<AuthzAccessPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeploymentTemplateRule {
    pub permissions: Vec<AuthzDeploymentPermission>,
    pub scope: AuthzDeploymentTemplateRuleScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzDeploymentTemplateRuleScope {
    AuthzArgument(AuthzArgument),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
    AuthzDeploymentValues(AuthzDeploymentValues),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSecretTemplateRule {
    pub permissions: Vec<AuthzSecretPermission>,
    pub spaces: AuthzSecretTemplateRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzSecretTemplateRuleSpaces {
    AuthzArgument(AuthzArgument),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzCustodyTemplateRule {
    pub permissions: Vec<AuthzCustodyPermission>,
    pub spaces: AuthzCustodyTemplateRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzCustodyTemplateRuleSpaces {
    AuthzArgument(AuthzArgument),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
    AuthzClusterScope(AuthzClusterScope),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzPlainValueTemplateRule {
    pub permissions: Vec<AuthzPlainValuePermission>,
    pub spaces: AuthzPlainValueTemplateRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzPlainValueTemplateRuleSpaces {
    AuthzArgument(AuthzArgument),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAssetTemplateRule {
    pub permissions: Vec<AuthzAssetPermission>,
    pub spaces: AuthzAssetTemplateRuleSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzAssetTemplateRuleSpaces {
    AuthzArgument(AuthzArgument),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzServiceAccountTemplateRule {
    pub permissions: Vec<AuthzServiceAccountPermission>,
    pub service_accounts: AuthzServiceAccountTemplateRuleServiceAccounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzServiceAccountTemplateRuleServiceAccounts {
    AuthzArgument(AuthzArgument),
    AuthzServiceAccountValues(AuthzServiceAccountValues),
    AuthzAllServiceAccounts(AuthzAllServiceAccounts),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzArgument {
    pub argument_id: PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuthzAllSpaces {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuthzAllServiceAccounts {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceValues {
    pub values: Vec<SpaceNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzDeploymentValues {
    pub values: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzServiceAccountValues {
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
pub enum AuthzSpaceDomainPolicyPermission {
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
pub enum AuthzAccessPermission {
    View = 1,
    Write = 2,
}
