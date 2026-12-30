// @generated from datamodel/entities/core/node_access_policy.dm. Do not edit.

use super::{AuthzAllSpaces, AuthzSpaceValues, Name};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessPolicy {
    pub id: u64,
    pub name: Name,
    pub disabled: bool,
    pub builtin: NodeAccessBuiltin,
    pub nodes: NodeAccessPolicyNodes,
    pub rule: NodeAccessRule,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeAccessPolicyNodes {
    ExactNodes(ExactNodes),
    AllNodes(AllNodes),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeAccessBuiltin {
    Default = 1,
    None = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExactNodes {
    pub nodes: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AllNodes {
    pub excluding: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeAccessEffect {
    Allow = 1,
    Deny = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodePermission {
    RunDeployments = 1,
    UseHostMounts = 2,
    UseHostNetwork = 3,
    UsePrivilegedPorts = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExactNodePermissions {
    pub permissions: Vec<NodePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AllNodePermissions {
    pub excluding: Vec<NodePermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessSelector {
    pub permissions: NodeAccessSelectorPermissions,
    pub spaces: NodeAccessSelectorSpaces,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeAccessSelectorPermissions {
    ExactNodePermissions(ExactNodePermissions),
    AllNodePermissions(AllNodePermissions),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeAccessSelectorSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessRule {
    pub effect: NodeAccessEffect,
    pub selector: NodeAccessSelector,
}
