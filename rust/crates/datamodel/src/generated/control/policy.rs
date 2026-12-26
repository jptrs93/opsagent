// @generated from datamodel/control/policy.dm. Do not edit.

use super::{BlockReference, CustodyScopeId};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootSigning {
    pub signers: Vec<u32>,
    pub threshold: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ControlPermission {
    Promote = 1,
    ManageStandbys = 2,
    ManageCustodyEntitlements = 3,
    ManageDistributors = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlGrant {
    pub id: u32,
    pub principal_id: u32,
    pub permissions: Vec<ControlPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LeaderAssignment {
    pub principal_id: u32,
    pub resume_from: Option<BlockReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StandbyAssignment {
    pub id: u32,
    pub principal_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DistributorAssignment {
    pub id: u32,
    pub principal_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodyEntitlement {
    pub id: u32,
    pub principal_id: u32,
    pub selectors: Vec<CustodyEntitlementSelectors>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodyEntitlementSelectors {
    AllSpaces(AllSpaces),
    ExactScope(ExactScope),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum VerificationLevel {
    Projection = 1,
    Redacted = 2,
    Entities = 3,
    AuthenticatedReplay = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VerificationPolicy {
    pub write_trust: WriteTrust,
    pub worker_minimum: VerificationLevel,
    pub custodian_minimum: VerificationLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterIdentity {
    pub cluster_ca_fingerprint: [u8; 32],
    pub nonce: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AllSpaces {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExactScope {
    pub scope: CustodyScopeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum WriteTrust {
    TrustedLeader = 1,
    VerifiedWrites = 2,
}
