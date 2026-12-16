// @generated from datamodel/entities/core/authz_grant.dm. Do not edit.

use super::{
    AuthzDeploymentValues, AuthzRules, AuthzServiceAccountValues, AuthzSpaceValues, Identifier,
    PositiveU32,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzGrant {
    pub id: u64,
    pub name: Option<Identifier>,
    pub disabled: bool,
    pub builtin: AuthzGrantBuiltin,
    pub users: AuthzGrantUsers,
    pub grant: AuthzGrantGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzGrantUsers {
    AuthzExactUsers(AuthzExactUsers),
    AuthzAllUsers(AuthzAllUsers),
    AuthzExactServiceAccounts(AuthzExactServiceAccounts),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzGrantGrant {
    AuthzRules(AuthzRules),
    AuthzTemplateGrant(AuthzTemplateGrant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzGrantBuiltin {
    None = 1,
    UserVisibility = 2,
}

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
pub struct AuthzArgumentBinding {
    pub argument_id: PositiveU32,
    pub values: AuthzArgumentBindingValues,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzArgumentBindingValues {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzDeploymentValues(AuthzDeploymentValues),
    AuthzServiceAccountValues(AuthzServiceAccountValues),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateGrant {
    pub template_id: u64,
    pub args: Vec<AuthzArgumentBinding>,
}
