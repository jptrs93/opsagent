// @generated from datamodel/entities/core/authz_grant_template.dm. Do not edit.

use super::{AuthzTemplateRule, Identifier, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzGrantTemplate {
    pub id: u64,
    pub name: Identifier,
    pub builtin: bool,
    pub spec: AuthzGrantTemplateSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzGrantTemplateSpec {
    pub arguments: Vec<AuthzTemplateArgument>,
    pub rules: Vec<AuthzTemplateRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateArgument {
    pub id: PositiveU32,
    pub name: Identifier,
    pub kind: AuthzArgumentKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzArgumentKind {
    Permission = 1,
    Space = 2,
    EntityType = 3,
    EntityRef = 4,
}
