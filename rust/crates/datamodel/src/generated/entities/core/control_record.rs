// @generated from datamodel/entities/core/control_record.dm. Do not edit.

use super::{NonEmptyBytes, PositiveU32, PositiveU64};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlRecord {
    pub id: u64,
    pub statement: ControlStatement,
    pub signatures: Vec<ControlSignature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlStatement {
    pub sequence: PositiveU64,
    pub parent: ControlStatementParent,
    pub leader: ControlMember,
    pub standbys: Vec<ControlMember>,
    pub policy: ControlPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlStatementParent {
    ControlGenesis(ControlGenesis),
    ControlSuccessor(ControlSuccessor),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockReference {
    pub epoch: PositiveU64,
    pub block_seq: PositiveU64,
    pub core_head_hash: [u8; 32],
    pub reported_head_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlMember {
    pub node_id: u64,
    pub signing_public_key: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlPolicy {
    pub root_signing_public_key: NonEmptyBytes,
    pub authorities: Vec<ControlAuthority>,
    pub promotion_quorum: Option<PromotionQuorum>,
    pub write_trust: WriteTrust,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlSignature {
    pub signer: ControlSignatureSigner,
    pub signature: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlSignatureSigner {
    ControlRootSigner(ControlRootSigner),
    ControlAuthoritySigner(ControlAuthoritySigner),
    NodeId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlGenesis {
    pub nonce: [u8; 32],
    pub root_commitment: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlSuccessor {
    pub previous_hash: [u8; 32],
    pub resume_from: BlockReference,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlAuthority {
    pub id: PositiveU64,
    pub signing_public_key: NonEmptyBytes,
    pub promote: bool,
    pub manage_standbys: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WeightedVoter {
    pub member: ControlMember,
    pub weight: PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PromotionQuorum {
    pub voters: Vec<WeightedVoter>,
    pub required_weight: PositiveU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum WriteTrust {
    TrustedPrimary = 1,
    VerifiedWrites = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlRootSigner {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlAuthoritySigner {
    pub authority_id: PositiveU64,
}
