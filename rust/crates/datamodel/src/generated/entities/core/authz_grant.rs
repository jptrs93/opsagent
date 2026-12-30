// @generated from datamodel/entities/core/authz_grant.dm. Do not edit.

use super::{
    AuthzDeploymentValues, AuthzServiceAccountValues, AuthzSourceValues, ClusterRules, Identifier,
    SpaceNumber, SpaceRules,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzExactUsers {
    pub users: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzAllUsers {
    pub excluding: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzExactServiceAccounts {
    pub service_accounts: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzExactClusterServiceAccounts {
    pub service_accounts: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterGrantTerms {
    pub grant: ClusterGrantTermsGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterGrantTermsGrant {
    ClusterRules(ClusterRules),
    ClusterGrantTemplateId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceGrantTerms {
    pub grant: SpaceGrantTermsGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceGrantTermsGrant {
    SpaceRules(SpaceRules),
    SpaceTemplateBinding(SpaceTemplateBinding),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceTemplateBinding {
    pub template_id: u64,
    pub deployments: Option<AuthzDeploymentValues>,
    pub service_accounts: Option<AuthzServiceAccountValues>,
    pub sources: Option<AuthzSourceValues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SuggestedGrant {
    pub suggestion: SuggestedGrantSuggestion,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SuggestedGrantSuggestion {
    ClusterGrantTerms(ClusterGrantTerms),
    SuggestedSpaceGrant(SuggestedSpaceGrant),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterGrant {
    pub id: u64,
    pub name: Option<Identifier>,
    pub disabled: bool,
    pub builtin: ClusterGrantBuiltin,
    pub subjects: ClusterGrantSubjects,
    pub terms: ClusterGrantTerms,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClusterGrantSubjects {
    AuthzExactUsers(AuthzExactUsers),
    AuthzAllUsers(AuthzAllUsers),
    AuthzExactClusterServiceAccounts(AuthzExactClusterServiceAccounts),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceGrant {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub name: Option<Identifier>,
    pub disabled: bool,
    pub subjects: SpaceGrantSubjects,
    pub terms: SpaceGrantTerms,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceGrantSubjects {
    AuthzExactUsers(AuthzExactUsers),
    AuthzAllUsers(AuthzAllUsers),
    AuthzExactServiceAccounts(AuthzExactServiceAccounts),
    AuthzExactClusterServiceAccounts(AuthzExactClusterServiceAccounts),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SuggestedSpaceGrant {
    pub space_id: SpaceNumber,
    pub terms: SpaceGrantTerms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ClusterGrantBuiltin {
    None = 1,
    UserVisibility = 2,
}
