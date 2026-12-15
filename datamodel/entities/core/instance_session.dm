/// A container generates a secret and gives its node the SHA-256 digest.
/// The node submits that digest in Cluster.InstanceSession. The instance
/// must belong to the node, target RunServing, RunStandby or RunDraining
/// and pin a deployment version that names the service account.
///
/// The container combines the assigned ID with its secret as "s_<id>.<secret>".
/// Sessions expire after 12 hours on the primary clock. An existing session
/// remains usable during Terminate and ends at Finalized. Removing the node,
/// instance or service account also ends the session. These IDs therefore
/// allow deletion of their targets. No viewer receives the session.
type InstanceSession@R34 {
    id@1: u64 [key]
    service_account_id@2: u64
    instance_id@3: u64
    node_id@4: u64
    secret_hash@5: [32]u8
    laws value {
        names_its_parts@1 {
            forbid service_account_id == 0 || instance_id == 0 || node_id == 0
        }
    }
    laws instance {
        never_updated@2 on update {
            forbid true
        }
        never_deleted@3 on delete {
            forbid true
        }
    }
}
