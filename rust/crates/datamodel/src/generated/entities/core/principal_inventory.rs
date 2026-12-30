// @generated from datamodel/entities/core/principal_inventory.dm. Do not edit.

use crate::generated::control;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrincipalInventory {
    pub redacted: crate::partitions::redacted::PrincipalInventory,
    pub unredacted: crate::partitions::unredacted::PrincipalInventory,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalPrincipalInventory {
    pub id: u64,
    pub principal_id: u32,
    pub signing_key: control::SigningKey,
    pub material: KeyMaterialStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyMaterialStatus {
    pub guard_keys: Vec<u64>,
    pub private_keys: Vec<u64>,
    pub leader_shares: Vec<u64>,
    pub custodian_shares: Vec<u64>,
}
