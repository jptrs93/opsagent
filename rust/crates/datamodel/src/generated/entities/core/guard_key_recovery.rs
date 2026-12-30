// @generated from datamodel/entities/core/guard_key_recovery.dm. Do not edit.

use super::{SealedCopy, WrappingKeyRef};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GuardKeyRecovery {
    pub redacted: crate::partitions::redacted::GuardKeyRecovery,
    pub unredacted: crate::partitions::unredacted::GuardKeyRecovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalGuardKeyRecovery {
    pub id: u64,
    pub guard_key_id: u64,
    pub recipient: WrappingKeyRef,
    pub wrap: SealedCopy,
}
