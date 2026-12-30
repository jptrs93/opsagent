// @generated from datamodel/entities/core/service_account.dm. Do not edit.

use super::{Label, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceServiceAccount {
    pub id: u64,
    pub name: Label,
    pub space_id: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServiceAccountRef {
    pub account: ServiceAccountRefAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ServiceAccountRefAccount {
    SpaceServiceAccountId(u64),
    ClusterServiceAccountId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterServiceAccount {
    pub id: u64,
    pub name: Label,
}
