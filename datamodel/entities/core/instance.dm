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
        // The node has no room for the instance. It holds nothing and no
        // node receives it.
        Pending@5
        transitions {
            start -> RunServing | RunStandby | Pending
            Pending -> RunServing | RunStandby | Finalized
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
    // The resource a Pending instance waits for.
    pending_resource@7: ?enum PendingResource {
        Memory@1
        Cpu@2
        NvidiaGpu@3
    }
    // How a Finalized instance ended.
    ending@8: ?enum InstanceEnding {
        // Its node reported that the runner stopped.
        Confirmed@1
        // It was Pending and never ran.
        NeverPlaced@2
        // Its node was evicted before it reported a stop.
        NodeEvicted@3
    }
    laws value {
        pending_states_its_resource@3 {
            prose "pending_resource is present exactly when state is Pending"
        }
        final_states_its_ending@4 {
            prose "ending is present exactly when state is Finalized"
        }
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
