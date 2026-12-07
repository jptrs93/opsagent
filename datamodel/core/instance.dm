type Instance@R2 {
    id@1: u64 [key]
    node_id@2: Node.id
    instance_ordinal@3: u32
    state@4: enum InstanceTarget@E3 {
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
    deployment@6: type DeploymentRef@C22 {
        deployment_id@1: Deployment.id
        version@2: PositiveU32
    }
    laws instance {
        fixed_after_creation@1 on update {
            immutable (node_id, instance_ordinal, deployment)
        }
    }
    laws entity {
        serving_slot@2 where state == RunServing {
            unique (deployment.deployment_id, instance_ordinal)
        }
    }
}
