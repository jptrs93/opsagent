import "control"

/// The control sequence in the core log. Each version holds one decision:
/// its ordered changes and the signatures that authorise it. The version
/// is control_seq. The control state is the result of applying the
/// changes of every version in order under the laws of the control
/// module. Neither the preceding control head nor the resulting state
/// is stored: each reader derives both.
///
/// The root is the signers of control.RootSigning. A grantee is a
/// principal with a control.ControlGrant. The preceding state is the
/// control state before the decision, the resulting state the one after
/// it. A decision changes root signing when it updates control.RootSigning
/// or the principal of a signer of the resulting control.RootSigning.
///
/// The leader applies a decision through System.ApplyControl as the first
/// write of a block, and the same write holds the operational effects of
/// the decision. The proposed and the stored payload are the same bytes. A
/// verifier checks the decisions and their signatures from the pinned
/// cluster ID, or from a pinned control.ControlCheckpoint, without reading
/// any other write. The place of a decision in its block is a law of
/// block.Block.
type ControlWrite@R53 [singleton] {
    changes@1: control.ControlChanges
    signatures@2: []control.ControlSignature
    laws value {
        distinct_signers@6 {
            assert all s in signatures : (count t in signatures where t.role == s.role && t.principal_id == s.principal_id) == 1
        }
        one_grantee@7 where any s in signatures : s.role == Grantee {
            assert signatures.len() == 1
        }
        authorising_signature@8 where signatures.len() >= 1 {
            assert any s in signatures : s.role == Root || s.role == Grantee
        }
        delegated_changes@12 where any s in signatures : s.role == Grantee {
            assert all m in changes.mutations : m.header.entity_type in [Leader, Standby, Distributor, Entitlement] || m.header.entity_type == Principal && m.header.kind == Create
        }
    }
    laws instance {
        retained@4 on delete {
            forbid true
        }
        unsigned_genesis@13 on create {
            assert after.signatures.len() == 0
        }
        signed_successor@14 on update {
            assert after.signatures.len() >= 1
        }
    }
    laws global {
        replay@9 {
            prose "Each version applies to the control state of the version before it and yields a control state that satisfies the laws of the control module. The stored changes are the changes that the signers signed."
        }
        leadership@10 on update {
            prose "A decision that updates control.LeaderAssignment opens a new leadership epoch. The incoming leader records it as the only write in the first block of that epoch. The resume_from of that update names the last block of the preceding epoch with its final write and both branch heads."
        }
        commitment@11 {
            prose "The control head of a version is the SHA-256 digest of OpenDeploy/control/v2, the control head of the version before it, control_seq as a big-endian u32, the canonical encoding of changes and the state digest: the SHA-256 digest of OpenDeploy/control-state/v1 and the canonical encoding of the resulting control.ControlState. Version 1 takes 32 zero bytes for the head before it, and its control head is the cluster ID that the verifier pinned."
        }
        retention@15 {
            prose "Every version and its signatures outlive pruning and compaction."
        }
        effects@16 {
            prose "A present changes.effects is the SHA-256 digest of OpenDeploy/control-effects/v1, the big-endian u64 count of the mutations that follow the ControlWrite mutation in its write and the accepted hash of each in order."
        }
    }
    laws access {
        valid_signatures@1 on update {
            prose "Each signature verifies over the control head of its version: a Root or Grantee signature under the signing key of its principal in the preceding state, an IncomingRoot signature under the signing key of its principal in the resulting state."
        }
        root_signature_needs_signer@2 on update {
            prose "A Root signature requires its principal to be a signer of the preceding control.RootSigning."
        }
        root@3 on update {
            prose "A decision with no Grantee signature requires Root signatures of at least the threshold of the preceding control.RootSigning. The root authorises every decision that the state laws allow, with no grant and without the consent of a grantee."
        }
        incoming_needs_root_change@4 on update {
            prose "An IncomingRoot signature requires a decision that changes root signing."
        }
        incoming_needs_signer@5 on update {
            prose "An IncomingRoot signature requires its principal to be a signer of the resulting control.RootSigning."
        }
        incoming_root@6 on update {
            prose "A decision that changes root signing requires IncomingRoot signatures of at least the threshold of the resulting control.RootSigning. They count towards no other threshold."
        }
        grantee_needs_grant@7 on update {
            prose "A Grantee signature requires a control.ControlGrant of its principal in the preceding state. The permissions of that grant are the whole authority of the grantee: an assignment or entitlement adds none, and no permission lets a grantee delegate."
        }
        promotion@8 on update {
            prose "A grantee updating control.LeaderAssignment requires Promote and a standby assignment of the incoming leader in the preceding state. Promote covers that update, the delete of that standby assignment and the create of a standby assignment for the outgoing leader."
        }
        standby_needs_permission@9 on update {
            prose "A grantee creating or deleting a standby assignment that Promote does not cover requires ManageStandbys. So does a grantee updating control.LeaderAssignment without creating a standby assignment for the outgoing leader."
        }
        distributor_needs_permission@10 on update {
            prose "A grantee creating or deleting a distributor assignment requires ManageDistributors."
        }
        entitlement_needs_permission@11 on update {
            prose "A grantee creating, updating or deleting a custody entitlement requires ManageCustodyEntitlements."
        }
        new_principal@12 on update {
            prose "A grantee creating a principal requires, in the same decision, a create that its permissions cover of a standby assignment, distributor assignment or custody entitlement for that principal."
        }
        apply_control@13 on change {
            prose "Writing ControlWrite requires System.ApplyControl. The author is Root with ID 0 at genesis and otherwise the node bound to the principal that the resulting LeaderAssignment names. The write carries no proposal signature and no nonce."
        }
    }
}

/// What a control decision changes outside control. The leader derives every
/// effect from the preceding state and the decision and writes it in the
/// same System.ApplyControl write, after the ControlWrite mutation. A full
/// verifier rebuilds the list and compares. The host supplies three things
/// that the state cannot derive: the node record of an admitted member, the
/// keys of the node of a replaced leader and the seals of a new cluster CA.
laws global control_effects@G6 {
    complete@1 {
        prose "The mutations that follow the ControlWrite mutation in its write are exactly the effects that the laws of this group require, in the order of these laws and within one law in ascending order of the ID of the entity written. A Node that two of these laws update is written once, at the place of the first of them. Either the whole write is accepted or none of it."
    }
    bind_node@2 {
        prose "A decision that creates a ControlPrincipal with the signing key of a Node that is MemberActive or MemberDraining updates that node to name the principal in principal_id, unless the node is bound to a principal that the decision does not delete. Such a node stays bound to its principal."
    }
    unbind_node@3 {
        prose "A decision that deletes a ControlPrincipal updates the Node bound to it to state no principal_id."
    }
    rekey_node@4 {
        prose "A decision that replaces the signing key of a ControlPrincipal updates the Node bound to that principal to the same signing key, unless the decision carries changes.effects and the principal is the one that the resulting LeaderAssignment names."
    }
    leader_replacement@5 {
        prose "A decision that carries changes.effects updates the Node bound to the principal that the resulting LeaderAssignment names to the new signing key of that principal, a reported.tls_key_fingerprint that no node has, a new reported.wg_public_key and no reported.key_material. Where the host supplies the pairs of the incoming machine under Tdh2a, the write also deletes every live CustodianPair and creates those pairs."
    }
    admit_node@6 {
        prose "A decision after which the LeaderAssignment or a StandbyAssignment names a principal that no Node is bound to creates one MemberActive Node with the signing key of that principal and that principal in principal_id. The node has no capability, except the node of the leader that the founding decision admits."
    }
    departure_rotation@7 {
        prose "A decision after which a principal of the preceding LeaderAssignment or of a preceding StandbyAssignment holds neither creates the next pending GuardKey unless a GuardKey is pending, and the next pending CustodialKey of the leader scope unless the latest one is Pending."
    }
    departure_eviction@8 {
        prose "A decision after which a principal of the preceding LeaderAssignment or of a preceding StandbyAssignment holds neither updates the Node bound to it to MemberEvicted with no reported.key_material when that node has no capability."
    }
    lost_scope_standard@9 {
        prose "Under Standard a decision that deletes a CustodyEntitlement, or updates it so that it no longer covers a scope it covered, creates the next pending CustodialKey of each scope lost whose latest key is Established."
    }
    lost_scope_tdh2a@10 {
        prose "Under Tdh2a a decision that deletes a CustodyEntitlement, or updates it so that it no longer covers a scope it covered, deletes every CustodianPair that names the entitlement and a key of a scope lost."
    }
    trust_upgrade@11 {
        prose "A decision that changes VerificationPolicy.write_trust to VerifiedWrites revokes every UserSigningKey and AgentSigningKey that is not revoked and deletes every InstanceSession."
    }
    cluster_ca@12 {
        prose "A decision that changes ClusterIdentity.cluster_ca_fingerprint updates the four internal TLS secrets, the cluster CA certificate and key and the leader certificate and key, each to a new seal. The public key of the new CA certificate hashes to the fingerprint."
    }
    recovery_change@13 {
        prose "A decision that changes RecoveryPolicy or a WrappingRecipient has no effect. No recovery copy is created or deleted by its write."
    }
}
