// @generated from datamodel/entities/core/custodian_pair.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodianPair {
    pub id: u64,
    pub key_id: u64,
    pub holder: CustodianPairHolder,
    pub custodian_point: [u8; 32],
    pub leader_point: [u8; 32],
    pub custodian_proof: ShareProof,
    pub leader_proof: ShareProof,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodianPairHolder {
    CustodyEntitlementId(u32),
    LeaderAndStandbys(LeaderAndStandbys),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LeaderAndStandbys {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareProof {
    pub challenge: [u8; 32],
    pub response: [u8; 32],
    pub second_response: Option<[u8; 32]>,
}
