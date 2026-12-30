// @generated from datamodel/control/scope.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodyScopeId {
    pub kind: CustodyScopeIdKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodyScopeIdKind {
    SpaceScope(SpaceScope),
    IngressScope(IngressScope),
    LeaderScope(LeaderScope),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceScope {
    pub id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IngressScope {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LeaderScope {}
