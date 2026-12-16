import "entities/core"

type InstanceStatus@R15 {
    instance_id@1: core.Instance.id [key]
    /// The time the node observed the status. It orders nothing: a status is
    /// a version of the statuses of its instance, and the write states it.
    updated_at@2: i64
    preparer@3: ?type PreparerStatus {
        artifact@1: string
        inputs@2: enum InputsStatus { Resolving@1 | Ready@2 | Failed@3 }
        image@3: ?enum ImageStatus {
            Building@1
            Pulling@2
            Downloading@3
            Ready@4
            Failed@5
        }
    } [redact]
    runner@4: ?type RunnerStatus {
        running_pid@1: ?core.PositiveU32 [redact]
        running_artifact@2: string [redact]
        status@3: enum RunningStatus {
            NoDeployment@1
            Running@2
            Stopped@3
            Starting@4
            Crashed@5
        }
        number_of_restarts@4: u32
        last_restart_at@5: ?i64
        network_diagnostics@6: []string [redact]
        exit_code@7: ?i32 [redact]
        /// Set on a crashed status that the agent caused, by ending the
        /// container itself or by failing to start it, and on one the kernel
        /// caused by an OOM kill. A container that exited on its own has
        /// none: exit_code says how it ended.
        crash_reason@8: ?enum CrashReason {
            NetworkRecoveryFailed@1
            NetworkPublishFailed@2
            ReadinessListenerFailed@3
            ReadinessTimedOut@4
            StartFailed@5
            /// the container passed its own memory limit
            OomKilled@6
            /// the kernel killed it because the node ran short
            NodeOutOfMemory@7
            /// the node could not give the container a device of its spec
            DeviceUnavailable@8
        } [redact]
        /// The ids of the devices of the node the run holds, as the capacity
        /// of the node states them.
        devices@9: []string [redact]
    }
    laws access {
        permissions@1 {
            prose "Viewing an InstanceStatus requires deployment.view on the Deployment of its instance."
        }
    }
}
