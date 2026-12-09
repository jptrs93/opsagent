// @generated from datamodel/entities/core/authz_grant.dm. Do not edit.

use super::{
    AuthzEntityValues, AuthzPermissionValues, AuthzReferenceValues, AuthzRule, AuthzSpaceValues,
    Identifier, PositiveU32,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzGrant {
    pub id: u64,
    pub name: Option<Identifier>,
    pub disabled: bool,
    pub builtin: AuthzGrantBuiltin,
    pub users: AuthzUserSelector,
    pub grant: AuthzGrantGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzGrantGrant {
    AuthzRule(AuthzRule),
    AuthzTemplateGrant(AuthzTemplateGrant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzGrantBuiltin {
    None = 0,
    UserVisibility = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzUserSelector {
    pub exact_users: Option<Vec<u64>>,
    pub all_users_excluding: Option<Vec<u64>>,
    pub exact_service_accounts: Option<Vec<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateGrant {
    pub template_id: u64,
    pub args: Vec<AuthzArgumentBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzArgumentBinding {
    pub argument_id: PositiveU32,
    pub values: AuthzArgumentBindingValues,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzArgumentBindingValues {
    AuthzPermissionValues(AuthzPermissionValues),
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzEntityValues(AuthzEntityValues),
    AuthzReferenceValues(AuthzReferenceValues),
}
