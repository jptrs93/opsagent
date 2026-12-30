// @generated from datamodel/entities/core/authz_grant_template.dm. Do not edit.

use super::{ClusterRules, Identifier, SpaceNumber, SpaceRules};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterGrantTemplate {
    pub id: u64,
    pub name: Identifier,
    pub builtin: ClusterTemplateBuiltin,
    pub spec: ClusterRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceGrantTemplate {
    pub id: u64,
    pub space_id: Option<SpaceNumber>,
    pub name: Identifier,
    pub builtin: SpaceTemplateBuiltin,
    pub spec: SpaceRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ClusterTemplateBuiltin {
    None = 1,
    ClusterAdmin = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SpaceTemplateBuiltin {
    None = 1,
    SpaceAdmin = 2,
}
