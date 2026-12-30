// @generated from datamodel/control/mutation.dm. Do not edit.

use super::{
    ClusterIdentity, ControlGrant, ControlPrincipal, CustodyEntitlement, DistributorAssignment,
    LeaderAssignment, RecoveryPolicy, RootSigning, StandbyAssignment, VerificationPolicy,
    WrappingRecipient,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityVersion(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ControlEntityType {
    Principal = 1001,
    Recipient = 1003,
    Grant = 1004,
    Leader = 1005,
    Standby = 1006,
    Distributor = 1007,
    Entitlement = 1008,
    Signing = 1009,
    Recovery = 1010,
    Verification = 1011,
    Identity = 1012,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlMutationHeader {
    pub entity_type: ControlEntityType,
    pub kind: ControlMutationKind,
    pub entity_id: u32,
    pub version: EntityVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlMutation {
    pub header: ControlMutationHeader,
    pub body: Option<ControlMutationBody>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlMutationBody {
    ControlPrincipal(ControlPrincipal),
    WrappingRecipient(WrappingRecipient),
    ControlGrant(ControlGrant),
    LeaderAssignment(LeaderAssignment),
    StandbyAssignment(StandbyAssignment),
    DistributorAssignment(DistributorAssignment),
    CustodyEntitlement(CustodyEntitlement),
    RootSigning(RootSigning),
    RecoveryPolicy(RecoveryPolicy),
    VerificationPolicy(VerificationPolicy),
    ClusterIdentity(ClusterIdentity),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ControlMutationKind {
    Create = 1,
    Update = 2,
    Delete = 3,
}
