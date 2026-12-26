// @generated from datamodel/entities/core/custodial_key.dm. Do not edit.

use super::PositiveU64;

use crate::generated::control;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustodialKey {
    pub id: u64,
    pub scope: control::CustodyScopeId,
    pub epoch: PositiveU64,
    pub state: CustodialKeyState,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustodialKeyState {
    Pending(Pending),
    Established(Established),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pending {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Established {
    pub public_key: [u8; 32],
}
