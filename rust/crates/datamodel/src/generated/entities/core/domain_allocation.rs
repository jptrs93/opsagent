// @generated from datamodel/entities/core/domain_allocation.dm. Do not edit.

use super::{DomainPattern, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DomainAllocation {
    pub id: u64,
    pub space_id: SpaceNumber,
    pub domains: Vec<DomainPattern>,
}
