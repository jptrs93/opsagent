// @generated from datamodel/entities/core/agent_signing_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSigningKey {
    pub id: u64,
    pub user_key_id: Option<u64>,
    pub public_key: [u8; 32],
    pub lifetime: i64,
    pub user_id: u64,
    pub status: AgentSigningKeyStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AgentSigningKeyStatus {
    AwaitingCollection = 1,
    Active = 2,
    Revoked = 3,
}
