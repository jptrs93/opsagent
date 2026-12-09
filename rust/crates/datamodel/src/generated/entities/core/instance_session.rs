// @generated from datamodel/entities/core/instance_session.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSession {
    pub id: u64,
    pub service_account_id: u64,
    pub instance_id: u64,
    pub node_id: u64,
    pub secret_hash: [u8; 32],
}
