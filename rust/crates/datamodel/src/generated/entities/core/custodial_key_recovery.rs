// @generated from datamodel/entities/core/custodial_key_recovery.dm. Do not edit.

use super::AsymmetricWrap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodialKeyRecovery {
    pub redacted: crate::partitions::redacted::CustodialKeyRecovery,
    pub unredacted: crate::partitions::unredacted::CustodialKeyRecovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalCustodialKeyRecovery {
    pub id: u64,
    pub key_id: u64,
    pub root_key_id: u64,
    pub material: CustodialKeyRecoveryMaterial,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodialKeyRecoveryMaterial {
    Standard(Standard),
    Threshold(Threshold),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Standard {
    pub wrapped_private_key: AsymmetricWrap,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Threshold {
    pub custodian_point: [u8; 32],
    pub primary_point: [u8; 32],
    pub wrapped_custodian_share: AsymmetricWrap,
    pub wrapped_primary_share: AsymmetricWrap,
}
