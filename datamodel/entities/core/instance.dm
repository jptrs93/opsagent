type Instance@R2 {
    id@1: u64 [key]
    node_id@2: Node.id
    instance_ordinal@3: u32
    state@4: enum InstanceTarget@E3 {
        RunServing@1
        Terminate@2
        Finalized@3
        RunStandby@4
        RunDraining@5
        /// The node has no room for the instance. It holds nothing and no
        /// node receives it.
        Pending@6
        transitions {
            start -> RunServing | RunStandby | Pending
            Pending -> RunServing | RunStandby | Finalized
            RunStandby -> RunServing | Terminate | Finalized
            RunServing -> RunDraining | Terminate | Finalized
            RunDraining -> Terminate | Finalized
            Terminate -> Finalized
        }
    }
    /// A deployment and one of its versions. A stopped deployment may be
    /// deleted while an instance of it has not ended, and the instance keeps
    /// naming it: the two global laws below say what holds of this field.
    deployment@5: type DeploymentRef@C13 {
        deployment_id@1: Deployment.id
        version@2: PositiveU32
    }
    /// The resource a Pending instance waits for.
    pending_resource@6: ?enum PendingResource { Memory@1 | Cpu@2 | NvidiaGpu@3 }
    /// How a Finalized instance ended.
    ending@7: ?enum InstanceEnding {
        /// Its node reported that the runner stopped.
        Confirmed@1
        /// It was Pending and never ran.
        NeverPlaced@2
        /// Its node was evicted before it reported a stop.
        NodeEvicted@3
    }
    laws value {
        pending_states_its_resource@1 {
            prose "pending_resource is present exactly when state is Pending."
        }
        final_states_its_ending@2 {
            prose "ending is present exactly when state is Finalized."
        }
    }
    laws instance {
        fixed_after_creation@3 on update {
            immutable (node_id, instance_ordinal, deployment)
        }
    }
    laws entity {
        serving_slot@4 where state == RunServing {
            unique (deployment.deployment_id, instance_ordinal)
        }
    }
    laws global {
        deployment_live_at_creation@5 on create {
            prose "Creating an Instance requires its Deployment to exist and to hold the version that the instance names."
        }
        eligible_host@8 on change {
            prose "When creating an assignment or starting a Pending instance, use the declared dedicated node or select an eligible active worker for dynamic placement. Check node policy, listener conflicts and host port claims. Insufficient capacity permits only Pending. Reassignment creates a new instance."
        }
        available_source@7 on change {
            prose "On creation and when leaving Pending to run, require a source currently available to the deployment space. Withdrawal prevents a new start even from a cached artifact. It does not prevent draining or termination."
        }
        deployment_version_resolvable@6 {
            prose "The version that an Instance which is not Finalized names can be read: of its deployment, or of that deployment as it was before its deletion."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing an Instance requires deployment.view on its Deployment."
        }
    }
}
