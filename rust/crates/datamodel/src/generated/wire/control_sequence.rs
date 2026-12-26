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
