// @generated from datamodel/entities/core/space_domain_policy.dm. Do not edit.

use super::{AuthzAllSpaces, AuthzSpaceValues, DomainPattern, Name};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainPolicy {
    pub id: u64,
    pub name: Name,
    pub disabled: bool,
    pub rule: SpaceDomainRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SpaceDomainEffect {
    Allow = 1,
    Deny = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExactDomains {
    pub domains: Vec<DomainPattern>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AllDomains {
    pub excluding: Vec<DomainPattern>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainSelector {
    pub spaces: SpaceDomainSelectorSpaces,
    pub domains: SpaceDomainSelectorDomains,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceDomainSelectorSpaces {
    AuthzSpaceValues(AuthzSpaceValues),
    AuthzAllSpaces(AuthzAllSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SpaceDomainSelectorDomains {
    ExactDomains(ExactDomains),
    AllDomains(AllDomains),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDomainRule {
    pub effect: SpaceDomainEffect,
    pub selector: SpaceDomainSelector,
}
