// @generated from datamodel/entities/core/custodian_pair.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodianPair {
    pub id: u64,
    pub key_id: u64,
    pub assignment_id: u64,
    pub custodian_point: [u8; 32],
    pub primary_point: [u8; 32],
    pub custodian_proof: ShareProof,
    pub primary_proof: ShareProof,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareProof {
    pub challenge: [u8; 32],
    pub response: [u8; 32],
    pub second_response: Option<[u8; 32]>,
}
