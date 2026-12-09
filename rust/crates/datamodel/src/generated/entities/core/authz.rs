// @generated from datamodel/entities/core/authz.dm. Do not edit.

use super::{PositiveU32, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzRule {
    pub effect: AuthzRuleEffect,
    pub selector: AuthzSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateRule {
    pub effect: AuthzTemplateRuleEffect,
    pub selector: AuthzTemplateSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateRuleEffect {
    AuthzAllow(AuthzAllow),
    AuthzDeny(AuthzDeny),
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
pub struct AuthzSelector {
    pub permissions: AuthzPermissionSelector,
    pub spaces: AuthzSpaceSelector,
    pub entity_types: AuthzEntityTypeSelector,
    pub entity_refs: AuthzEntityRefSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzTemplateSelector {
    pub permissions: AuthzTemplateSelectorPermissions,
    pub spaces: AuthzTemplateSelectorSpaces,
    pub entity_types: AuthzTemplateSelectorEntityTypes,
    pub entity_refs: AuthzTemplateSelectorEntityRefs,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateSelectorPermissions {
    AuthzArgument(AuthzArgument),
    AuthzPermissionSelector(AuthzPermissionSelector),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateSelectorSpaces {
    AuthzArgument(AuthzArgument),
    AuthzSpaceSelector(AuthzSpaceSelector),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateSelectorEntityTypes {
    AuthzArgument(AuthzArgument),
    AuthzEntityTypeSelector(AuthzEntityTypeSelector),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzTemplateSelectorEntityRefs {
    AuthzArgument(AuthzArgument),
    AuthzEntityRefSelector(AuthzEntityRefSelector),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzArgument {
    pub argument_id: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzPermissionSelector {
    pub exact_verbs: Option<Vec<AuthzVerb>>,
    pub all_verbs_excluding: Option<Vec<AuthzVerb>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceSelector {
    pub exact_spaces: Option<Vec<SpaceNumber>>,
    pub all_spaces_excluding: Option<Vec<SpaceNumber>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzEntityTypeSelector {
    pub exact_entity_types: Option<Vec<AuthzEntityKind>>,
    pub all_entity_types_excluding: Option<Vec<AuthzEntityKind>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzEntityRefSelector {
    pub exact_entity_refs: Option<Vec<AuthzEntityRef>>,
    pub all_entity_refs_excluding: Option<Vec<AuthzEntityRef>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzPermissionValues {
    pub values: Vec<AuthzVerb>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzSpaceValues {
    pub values: Vec<SpaceNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzEntityValues {
    pub values: Vec<AuthzEntityKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzReferenceValues {
    pub values: Vec<AuthzEntityRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzVerb {
    Create = 1,
    Update = 2,
    Delete = 3,
    View = 4,
    ViewLogs = 5,
    Reveal = 6,
    UseHostMounts = 7,
    UseHostNetwork = 8,
    UsePrivilegedPorts = 9,
    RunAs = 10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthzEntityKind {
    Space = 1,
    Deployment = 2,
    Secret = 3,
    PlainValue = 4,
    Asset = 5,
    Node = 6,
    Cluster = 7,
    User = 8,
    Access = 9,
    DomainPolicy = 10,
    ServiceAccount = 11,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthzEntityRef {
    pub target: AuthzEntityRefTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AuthzEntityRefTarget {
    DeploymentId(u64),
    ServiceAccountId(u64),
}
