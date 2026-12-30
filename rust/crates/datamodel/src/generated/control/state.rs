// @generated from datamodel/control/state.dm. Do not edit.

use super::{
    BlockReference, ClusterIdentity, ControlGrant, ControlPrincipal, CustodyEntitlement,
    DistributorAssignment, EntityVersion, LeaderAssignment, RecoveryPolicy, RootSigning,
    SigningKey, StandbyAssignment, VerificationPolicy, WrappingRecipient,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlState {
    pub principals: Vec<PrincipalEntry>,
    pub root_signing: SigningEntry,
    pub grants: Vec<GrantEntry>,
    pub leader_assignment: LeaderEntry,
    pub wrapping_recipients: Vec<RecipientEntry>,
    pub recovery_policy: RecoveryEntry,
    pub custody_entitlements: Vec<EntitlementEntry>,
    pub distributor_assignments: Vec<DistributorEntry>,
    pub verification: VerificationEntry,
    pub cluster_identity: IdentityEntry,
    pub standby_assignments: Vec<StandbyEntry>,
    pub last_allocated: AllocationCounters,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AllocationCounters {
    pub principal: u32,
    pub wrapping_recipient: u32,
    pub grant: u32,
    pub standby_assignment: u32,
    pub distributor_assignment: u32,
    pub custody_entitlement: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlCheckpoint {
    pub cluster_id: [u8; 32],
    pub control_seq: EntityVersion,
    pub control_head_hash: [u8; 32],
    pub block: BlockReference,
    pub state: ControlState,
    pub history: ControlHistory,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlHistory {
    pub seen_member_keys: Vec<SigningKey>,
    pub retired_member_keys: Vec<SigningKey>,
    pub retired_root_signers: Vec<SigningKey>,
    pub retired_tls_fingerprints: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrincipalEntry {
    pub version: EntityVersion,
    pub value: ControlPrincipal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SigningEntry {
    pub version: EntityVersion,
    pub value: RootSigning,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GrantEntry {
    pub version: EntityVersion,
    pub value: ControlGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LeaderEntry {
    pub version: EntityVersion,
    pub value: LeaderAssignment,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecipientEntry {
    pub version: EntityVersion,
    pub value: WrappingRecipient,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecoveryEntry {
    pub version: EntityVersion,
    pub value: RecoveryPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntitlementEntry {
    pub version: EntityVersion,
    pub value: CustodyEntitlement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DistributorEntry {
    pub version: EntityVersion,
    pub value: DistributorAssignment,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VerificationEntry {
    pub version: EntityVersion,
    pub value: VerificationPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdentityEntry {
    pub version: EntityVersion,
    pub value: ClusterIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StandbyEntry {
    pub version: EntityVersion,
    pub value: StandbyAssignment,
}
