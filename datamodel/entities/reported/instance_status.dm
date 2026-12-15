import "entities/core"

type InstanceStatus@R16 {
    instance_id@1: core.Instance.id [key]
    // The time the node observed the status. It orders nothing: a status is
    // a version of the statuses of its instance, and the write states it.
    updated_at@2: i64
    preparer@3: ?type PreparerStatus {
        artifact@2: string
        inputs@3: enum InputsStatus {
            Resolving@1
            Ready@2
            Failed@3
        }
        image@4: ?enum ImageStatus {
            Building@1
            Pulling@2
            Downloading@3
            Ready@4
            Failed@5
        }
    }
    runner@4: ?type RunnerStatus {
        running_pid@2: ?core.PositiveU32
        running_artifact@3: string
        status@4: enum RunningStatus {
            NoDeployment@1
            Running@2
            Stopped@3
            Starting@4
            Crashed@5
        }
        number_of_restarts@5: u32
        last_restart_at@6: ?i64
        network_diagnostics@7: []string
        exit_code@8: ?i32
        // Set on a crashed status that the agent caused, by ending the
        // container itself or by failing to start it, and on one the kernel
        // caused by an OOM kill. A container that exited on its own has
        // none: exit_code says how it ended.
        crash_reason@9: ?enum CrashReason {
            NetworkRecoveryFailed@1
            NetworkPublishFailed@2
            ReadinessListenerFailed@3
            ReadinessTimedOut@4
            StartFailed@5
            // the container passed its own memory limit
            OomKilled@6
            // the kernel killed it because the node ran short
            NodeOutOfMemory@7
            // the node could not give the container a device of its spec
            DeviceUnavailable@8
        }
        // The ids of the devices of the node the run holds, as the capacity
        // of the node states them.
        devices@10: []string
    }
    laws access {
        permissions@1 {
            prose "Viewing an InstanceStatus requires deployment.view on the Deployment of its instance."
        }
    }
}
