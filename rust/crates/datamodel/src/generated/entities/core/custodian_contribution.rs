// @generated from datamodel/entities/core/custodian_contribution.dm. Do not edit.

use super::{CustodySuite, NonEmptyBytes, PositiveU64, ShareProof, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodianContribution {
    pub id: u64,
    pub offer: MintOffer,
    pub custodian_point: [u8; 32],
    pub proof: ShareProof,
    pub recovery_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MintOffer {
    pub terms: MintTerms,
    pub signature: Option<NonEmptyBytes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MintTerms {
    pub cluster: [u8; 32],
    pub leader: u64,
    pub leadership_epoch: u64,
    pub assignment_id: u64,
    pub suite: CustodySuite,
    pub key_id: u64,
    pub space_id: Option<SpaceNumber>,
    pub key_epoch: PositiveU64,
    pub root_id: u64,
    pub recovery_key_hash: [u8; 32],
    pub primary_point: Option<[u8; 32]>,
    pub attempt: [u8; 32],
}
