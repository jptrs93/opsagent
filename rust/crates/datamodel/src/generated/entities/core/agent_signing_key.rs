// @generated from datamodel/entities/core/agent_signing_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentSigningKey {
    pub id: u64,
    pub agent_session_id: u64,
    pub user_key_id: u64,
    pub public_key: [u8; 32],
    pub expires_at: i64,
    pub user_id: u64,
    pub activated_at: Option<i64>,
    pub revoked_at: Option<i64>,
}
