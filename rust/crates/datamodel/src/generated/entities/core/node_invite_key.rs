// @generated from datamodel/entities/core/node_invite_key.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeInviteKey {
    pub id: u64,
    pub invite_id: u64,
    pub issuer_signing_key_id: u64,
    pub public_key: [u8; 32],
    pub ca_fingerprint: [u8; 32],
}
