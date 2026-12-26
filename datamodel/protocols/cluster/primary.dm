import "control"

/// The prospective leader supplies the changes of the decision that makes
/// it the leader and, in VerifiedWrites, the former leader's seal signature
/// for the block that the new LeaderAssignment resumes from. In
/// TrustedLeader approvers must obtain the accepted head independently.
/// Only successors have a proposal. Each approver returns a
/// control.ControlSignature over the control head of the decision alone.
type ControlProposal {
    /// The sequence number the decision takes: one above the control head
    /// it was prepared on.
    control_seq@1: control.EntityVersion
    changes@2: control.ControlChanges
    /// Empty when the block resumed from was sealed in TrustedLeader.
    resume_signature@3: bytes
}

protocol Cluster@2 {
    /// A standby derives its required inventory from accepted history.
    /// RetryAfter is in milliseconds. A new attempt uses a fresh recipient.
    /// Persist each item before reporting it through Cluster.NodeReport.
    operation AcquirePrimaryMaterial@26 {
        messages {
            Request@1: KeyRequest
            Material@2: KeyTransfer
            RetryAfter@6: u32
            Refused@7: Failure
        }

        transitions {
            start on client.Request -> Checking
            Checking on server.Material -> end
            Checking on server.RetryAfter -> end
            Checking on server.Refused -> end
        }

        laws access {
            standby@1 {
                prose "The author is a member node bound to the principal of the live StandbyAssignment that the request names. Only the node of the leader supplies material. Verify the request signature and that the request names the current control head before sending. Both sides recheck the control state and the item before use or installation. A grant or an entitlement alone gives no access."
            }
            guard@2 {
                prose "For a guard version supply only an existing retained key. The standby checks it against GuardKey.commitment and keeps it in its local store under its machine key, which never leaves the machine. Nothing enters core."
            }
            share@3 {
                prose "For a live TDH2a pair supply only its existing leader share. Verify it against leader_point and persist it locally by pair ID. Never create a pair or recovery copy for this transfer. Standard has no leader shares. Never transfer the share of an entitled custodian on this operation."
            }
            leader_scope@5 {
                prose "For an established key of the leader scope supply what the leader and the standbys hold: the private key under Standard, the custodian share of its pair under TDH2a. The standby checks it against the public key of the key or the custodian point of the pair."
            }
            retirement@4 {
                prose "Stop serving a principal whose StandbyAssignment a decision deleted, and a retired item, immediately on accepting the change. Discard outstanding transfers and erase obsolete local material. Loss of connectivity alone changes no authority."
            }
        }
    }
}
