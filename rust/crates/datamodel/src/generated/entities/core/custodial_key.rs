// @generated from datamodel/entities/core/custodial_key.dm. Do not edit.

use super::{PositiveU64, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodialKey {
    pub id: u64,
    pub space_id: Option<SpaceNumber>,
    pub epoch: PositiveU64,
    pub state: CustodialKeyState,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodialKeyState {
    Pending(Pending),
    Established(Established),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pending {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Established {
    pub public_key: [u8; 32],
}
