type Instance@2 root {
    id@1: u64 [key]
    node_id@2: Node.id [mutable = false]
    instance_ordinal@3: u32 [mutable = false]
    state@4: enum InstanceTarget {
        RunServing@0
        Terminate@1
        Finalized@2
        RunStandby@3
        RunDraining@4
        transitions {
            start -> RunServing | RunStandby
            RunStandby -> RunServing | Terminate | Finalized
            RunServing -> RunDraining | Terminate | Finalized
            RunDraining -> Terminate | Finalized
            Terminate -> Finalized
        }
    }
    deployment@6: type DeploymentRef {
        deployment_id@1: Deployment.id
        version@2: u32 [min = 1]
    } [mutable = false]
    laws {
        serving_slot where state == RunServing {
            unique (deployment.deployment_id, instance_ordinal)
        }
    }
}
