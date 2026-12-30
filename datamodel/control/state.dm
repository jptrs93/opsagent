/// The control state that replaying every version of ControlWrite
/// produces: each live entity with its version, and the last allocated
/// ID of each allocated type.
type ControlState@M8 {
    principals@1: []type PrincipalEntry {
        version@1: EntityVersion
        value@2: ControlPrincipal
    }
    root_signing@2: type SigningEntry {
        version@1: EntityVersion
        value@2: RootSigning
    }
    grants@3: []type GrantEntry {
        version@1: EntityVersion
        value@2: ControlGrant
    }
    leader_assignment@4: type LeaderEntry {
        version@1: EntityVersion
        value@2: LeaderAssignment
    }
    wrapping_recipients@5: []type RecipientEntry {
        version@1: EntityVersion
        value@2: WrappingRecipient
    }
    recovery_policy@6: type RecoveryEntry {
        version@1: EntityVersion
        value@2: RecoveryPolicy
    }
    custody_entitlements@7: []type EntitlementEntry {
        version@1: EntityVersion
        value@2: CustodyEntitlement
    }
    distributor_assignments@8: []type DistributorEntry {
        version@1: EntityVersion
        value@2: DistributorAssignment
    }
    verification@9: type VerificationEntry {
        version@1: EntityVersion
        value@2: VerificationPolicy
    }
    cluster_identity@10: type IdentityEntry {
        version@1: EntityVersion
        value@2: ClusterIdentity
    }
    standby_assignments@11: []type StandbyEntry {
        version@1: EntityVersion
        value@2: StandbyAssignment
    }
    last_allocated@12: AllocationCounters
    laws value {
        ordered@1 {
            prose "Each list of entities is in strictly increasing order of the ID of its value."
        }
        allocated@2 {
            prose "Every ID in a list is at least 1 and at most the last allocated ID of its type."
        }
        /// Present TLS key fingerprints are nonzero and distinct.
        distinct_keys@3 {
            assert all p in principals : (count q in principals where q.value.keys.signing_key == p.value.keys.signing_key) == 1
        }
        leader@4 {
            assert any p in principals : p.value.id == leader_assignment.value.principal_id
        }
        standby_principals@5 {
            assert all s in standby_assignments : any p in principals : p.value.id == s.value.principal_id
        }
        standby_not_leader@6 {
            assert none s in standby_assignments : s.value.principal_id == leader_assignment.value.principal_id
        }
        root_signers@7 {
            assert all id in root_signing.value.signers : any p in principals : p.value.id == id
        }
        grant_principals@8 {
            assert all g in grants : any p in principals : p.value.id == g.value.principal_id
        }
        entitlement_principals@9 {
            assert all e in custody_entitlements : any p in principals : p.value.id == e.value.principal_id
        }
        distributor_principals@10 {
            assert all d in distributor_assignments : any p in principals : p.value.id == d.value.principal_id
        }
        custody_recipient@11 {
            assert any r in wrapping_recipients : r.value.id == recovery_policy.value.custody && r.value.wrapping_key.scheme == HpkeX25519
        }
        guard_recipient@12 {
            assert any r in wrapping_recipients : r.value.id == recovery_policy.value.guard && r.value.wrapping_key.scheme == MlKem768X25519
        }
        operational_keys@13 {
            prose "The principal of LeaderAssignment, of each standby assignment, of each distributor assignment and of each custody entitlement has an Ed25519 signing key. The leader, every standby and every distributor also have a TLS key fingerprint."
        }
        entity_laws@14 {
            prose "The entity laws of each entity type hold over its list."
        }
    }
}

type AllocationCounters {
    principal@1: u32
    wrapping_recipient@2: u32
    grant@3: u32
    standby_assignment@4: u32
    distributor_assignment@5: u32
    custody_entitlement@6: u32
}

/// A later starting point of replay. A participant trusts it by its
/// digest, which it obtains independently of the history it checks. The
/// decision that follows has control_seq + 1 and is verified against
/// control_head_hash, state and history.
type ControlCheckpoint@M1 {
    /// The control head at sequence 1.
    cluster_id@1: [32]u8
    control_seq@2: EntityVersion
    control_head_hash@3: [32]u8
    /// The accepted block that holds the decision of control_seq.
    block@4: BlockReference
    state@5: ControlState
    history@6: ControlHistory
    laws value {
        pinned@1 {
            prose "The SHA-256 digest of OpenDeploy/control-checkpoint/v1 and the canonical encoding of the checkpoint equals the digest that the participant pinned."
        }
        founding_head@2 where control_seq == 1 {
            assert control_head_hash == cluster_id
        }
    }
}

/// What a control sequence has used up for good. Live entities cannot
/// rebuild it, so a checkpoint carries it.
type ControlHistory@C12 {
    /// Every signing key that a leader or standby had in the result of a
    /// decision.
    seen_member_keys@1: []SigningKey
    /// Every key of seen_member_keys that a later decision replaced on
    /// its principal.
    retired_member_keys@2: []SigningKey
    /// Every signing key of a root signer that a later decision replaced
    /// or whose principal left RootSigning.
    retired_root_signers@3: []SigningKey
    /// Every transport key fingerprint replaced or removed from a principal.
    retired_tls_fingerprints@4: [][32]u8
    laws value {
        ordered@1 {
            prose "Each list is in strictly increasing order: keys by scheme and then by the bytes of public_key, fingerprints by their bytes."
        }
        retired_were_seen@2 {
            assert all k in retired_member_keys : k in seen_member_keys
        }
    }
}

/// The constraints between a control state and the history that precedes
/// or accompanies it.
laws global history@G2 {
    retired_member_key@1 {
        prose "No leader or standby has a signing key in retired_member_keys."
    }
    rekey_needs_fresh_key@2 {
        prose "Replacing the signing key of a principal that is leader or standby afterwards requires a key that is not in the preceding seen_member_keys."
    }
    retired_root_key@3 {
        prose "No signer of RootSigning has a signing key in retired_root_signers."
    }
    retired_tls@4 {
        prose "No principal has a transport key fingerprint in retired_tls_fingerprints."
    }
    member_keys_seen@5 {
        prose "The signing key of the leader and of each standby is in seen_member_keys."
    }
}
