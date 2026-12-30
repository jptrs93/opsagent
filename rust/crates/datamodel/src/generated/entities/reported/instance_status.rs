// @generated from datamodel/entities/reported/instance_status.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceStatus {
    pub redacted: crate::partitions::redacted::InstanceStatus,
    pub unredacted: crate::partitions::unredacted::InstanceStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalInstanceStatus {
    pub instance_id: u64,
    pub updated_at: i64,
    pub preparer: Option<PreparerStatus>,
    pub runner: Option<RunnerStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum InputsStatus {
    Resolving = 1,
    Ready = 2,
    Failed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ImageStatus {
    Building = 1,
    Pulling = 2,
    Downloading = 3,
    Ready = 4,
    Failed = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PreparerStatus {
    pub artifact: Option<core::ImageReference>,
    pub inputs: InputsStatus,
    pub image: Option<ImageStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum RunningStatus {
    NoDeployment = 1,
    Running = 2,
    Stopped = 3,
    Starting = 4,
    Crashed = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum CrashReason {
    NetworkRecoveryFailed = 1,
    NetworkPublishFailed = 2,
    ReadinessListenerFailed = 3,
    ReadinessTimedOut = 4,
    StartFailed = 5,
    OomKilled = 6,
    NodeOutOfMemory = 7,
    DeviceUnavailable = 8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunnerStatus {
    pub running_pid: Option<core::PositiveU32>,
    pub running_artifact: Option<core::ImageReference>,
    pub status: RunningStatus,
    pub number_of_restarts: u32,
    pub last_restart_at: Option<i64>,
    pub exit_code: Option<i32>,
    pub crash_reason: Option<CrashReason>,
    pub devices: Vec<core::DeviceId>,
}
