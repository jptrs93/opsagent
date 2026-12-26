// @generated from datamodel/entities/core/custodian_contribution.dm. Do not edit.

use super::{CustodySuite, LeaderAndStandbys, PositiveU64, ShareProof, WrappingKeyRef};

use crate::generated::control;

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
    pub signature: [u8; 64],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MintTerms {
    pub cluster: [u8; 32],
    pub leader: u32,
    pub leadership_epoch: control::EntityVersion,
    pub holder: MintTermsHolder,
    pub suite: CustodySuite,
    pub key_id: u64,
    pub scope: control::CustodyScopeId,
    pub key_epoch: PositiveU64,
    pub recovery_recipient: WrappingKeyRef,
    pub recovery_key_hash: [u8; 32],
    pub leader_point: Option<[u8; 32]>,
    pub attempt: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MintTermsHolder {
    CustodyEntitlementId(u32),
    LeaderAndStandbys(LeaderAndStandbys),
}
