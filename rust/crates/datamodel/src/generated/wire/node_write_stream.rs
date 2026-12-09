// @generated from datamodel/wire/node_write_stream.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::entities::reported;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteStreamOpening {
    pub status_watermarks: Vec<StatusWatermark>,
    pub node_status_version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StatusWatermark {
    pub instance_id: u64,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StatusBatch {
    pub statuses: Vec<StatusVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StatusVersion {
    pub version: core::PositiveU32,
    pub status: reported::InstanceStatus,
}
