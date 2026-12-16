// @generated from datamodel/entities/core/custody_assignment.dm. Do not edit.

use super::SpaceNumber;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodyAssignment {
    pub id: u64,
    pub holder: CustodyAssignmentHolder,
    pub spaces: CustodyAssignmentSpaces,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodyAssignmentHolder {
    NodeId(u64),
    UserId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodyAssignmentSpaces {
    AllSpaces(AllSpaces),
    ExactSpaces(ExactSpaces),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AllSpaces {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExactSpaces {
    pub ids: Vec<SpaceNumber>,
}
