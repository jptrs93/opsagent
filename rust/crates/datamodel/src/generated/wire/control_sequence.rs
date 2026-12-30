// @generated from datamodel/wire/control_sequence.dm. Do not edit.

use crate::generated::{control, entities::core};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlSequence {
    pub checkpoint: Option<control::ControlCheckpoint>,
    pub first: control::EntityVersion,
    pub writes: Vec<core::ControlWrite>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CheckpointPin {
    pub control_seq: control::EntityVersion,
    pub digest: [u8; 32],
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterConnectivity {
    pub public: Vec<PublicEndpoint>,
    pub member: Vec<MemberEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MemberEndpoint {
    pub address: String,
    pub principal_id: Option<u32>,
}

pub use core::{ExternalMember, ExternalPublic, ParticipantConnectivity, PublicEndpoint, Routing};
