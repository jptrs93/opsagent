// @generated from datamodel/projections/viewer_reported.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceStatusCounts {
    pub total: u64,
    pub latest: u64,
    pub finalised: u64,
    pub deleted: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeStatusCounts {
    pub total: u64,
    pub latest: u64,
    pub pruned: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportedEntityCounts {
    pub total: u64,
    pub pruned: u64,
}
