// @generated from datamodel/entities/core/node_access_policy.dm. Do not edit.

use super::{AuthzSpaceSelector, Name};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessPolicy {
    pub id: u64,
    pub name: Name,
    pub disabled: bool,
    pub builtin: NodeAccessBuiltin,
    pub nodes: NodeSelector,
    pub rule: NodeAccessRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodeAccessBuiltin {
    None = 0,
    Default = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeSelector {
    pub exact_nodes: Option<Vec<u64>>,
    pub all_nodes_excluding: Option<Vec<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessRule {
    pub effect: NodeAccessRuleEffect,
    pub selector: NodeAccessSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeAccessRuleEffect {
    NodeAccessAllow(NodeAccessAllow),
    NodeAccessDeny(NodeAccessDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessAllow {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessDeny {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAccessSelector {
    pub permissions: NodePermissionSelector,
    pub spaces: AuthzSpaceSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodePermissionSelector {
    pub exact_permissions: Option<Vec<NodePermission>>,
    pub all_permissions_excluding: Option<Vec<NodePermission>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NodePermission {
    RunDeployments = 1,
}
