// @generated from datamodel/entities/core/instance.dm. Do not edit.

use super::PositiveU32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Instance {
    pub id: u64,
    pub node_id: u64,
    pub instance_ordinal: u32,
    pub state: InstanceTarget,
    pub deployment: DeploymentRef,
    pub pending_resource: Option<PendingResource>,
    pub ending: Option<InstanceEnding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum InstanceTarget {
    RunServing = 0,
    Terminate = 1,
    Finalized = 2,
    RunStandby = 3,
    RunDraining = 4,
    Pending = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentRef {
    pub deployment_id: u64,
    pub version: PositiveU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum PendingResource {
    Memory = 1,
    Cpu = 2,
    NvidiaGpu = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum InstanceEnding {
    Confirmed = 1,
    NeverPlaced = 2,
    NodeEvicted = 3,
}
