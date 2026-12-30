// @generated from datamodel/entities/core/instance_session.dm. Do not edit.

use super::ServiceAccountRef;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSession {
    pub redacted: crate::partitions::redacted::InstanceSession,
    pub unredacted: crate::partitions::unredacted::InstanceSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalInstanceSession {
    pub id: u64,
    pub service_account: ServiceAccountRef,
    pub instance_id: u64,
    pub node_id: u64,
    pub secret_hash: [u8; 32],
    pub signing_public_key: Option<[u8; 32]>,
}
