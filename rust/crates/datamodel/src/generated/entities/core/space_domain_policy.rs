// @generated from datamodel/entities/core/space_domain_policy.dm. Do not edit.

use super::{AuthzSpaceSelector, DomainPattern, Name};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainPolicy {
    pub id: u64,
    pub name: Name,
    pub disabled: bool,
    pub rule: SpaceDomainRule,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainRule {
    pub effect: SpaceDomainRuleEffect,
    pub selector: SpaceDomainSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceDomainRuleEffect {
    SpaceDomainAllow(SpaceDomainAllow),
    SpaceDomainDeny(SpaceDomainDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainAllow {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainDeny {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainSelector {
    pub spaces: AuthzSpaceSelector,
    pub domains: DomainSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DomainSelector {
    pub exact_domains: Option<Vec<DomainPattern>>,
    pub all_domains_excluding: Option<Vec<DomainPattern>>,
}
