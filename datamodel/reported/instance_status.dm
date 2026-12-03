import "core"

type InstanceStatus@16 root {
    instance_id@1: core.Instance.id [key]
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
        running_pid@2: ?u32 [min = 1]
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
    }
    laws {
        clock_monotonic on update {
            assert after.updated_at >= before.updated_at
        }
    }
}
