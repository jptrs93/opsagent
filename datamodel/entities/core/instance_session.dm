/// A container generates a secret and gives its node the SHA-256 digest.
/// The node submits that digest in Cluster.InstanceSession. The instance
/// must belong to the node, target RunServing, RunStandby or RunDraining
/// and pin a deployment version that names the service account.
///
/// The container combines the assigned ID with its secret as "s_<id>.<secret>".
/// Sessions expire after 12 hours on the primary clock. An existing session
/// remains usable during Terminate and ends at Finalized. Evicting the node
/// or deleting the service account ends the session. A historical session does
/// not prevent deletion of its service account. No viewer receives the session.
type InstanceSession@R33 {
    id@1: u64 [key]
    service_account_id@2: ServiceAccount.id
    instance_id@3: Instance.id
    node_id@4: Node.id
    secret_hash@5: [32]u8 [redact]
    /// Ed25519 write key supplied by the instance and endorsed by its node.
    /// Required for new sessions. Older records may lack a key.
    signing_public_key@6: ?[32]u8
    laws instance {
        never_updated@1 on update {
            forbid true
        }
        end_on_upgrade@2 on delete {
            prose "Only System.ApplyControl entering VerifiedWrites can delete an instance session."
        }
    }
}
