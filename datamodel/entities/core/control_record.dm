/// One immutable decision in the tenant's core history. The engine assigns
/// id like any other create. The statement sequence determines the epoch.
/// A verifier can check the statements and signatures from pinned genesis
/// without reading ordinary events. Keep that evidence across compaction.
type ControlRecord@R42 {
    id@1: u64 [key]
    statement@2: ControlStatement
    signatures@3: []ControlSignature
    laws value {
        signed@1 where statement.parent is ControlSuccessor {
            assert signatures.len() >= 1
        }
        founding@2 where statement.parent is ControlGenesis {
            assert statement.sequence == 1
        }
        successor@3 where statement.parent is ControlSuccessor p {
            assert statement.sequence > 1
            assert p.resume_from.epoch == statement.sequence - 1
        }
        distinct_members@4 {
            assert all s in statement.standbys : s.node_id != statement.leader.node_id
        }
        member_order@5 {
            prose "Order standbys by strictly increasing node ID. Each primary member has a distinct signing key."
        }
    }
    laws instance {
        immutable_record@6 on update {
            forbid true
        }
        retained@7 on delete {
            forbid true
        }
    }
    laws entity {
        one_per_epoch@8 {
            unique (statement.sequence)
        }
    }
    laws global {
        chain@9 on create {
            prose "Genesis is the first core event of block 1. Each successor names the preceding statement hash and increments its sequence by one. Its record is the first core event of the first block of the new epoch. Only one control change may occur in a block."
        }
        exact_parent@10 on create where after.statement.parent is ControlSuccessor {
            prose "Resume from the exact accepted tenant block named by resume_from. Check both complete stream head digests and, for a VerifiedWrites parent, the previous leader's seal signature. The next block has sequence resume_from.block_seq + 1. The selected prefix must include the preceding control record. A continuing leader must extend its current head."
        }
        members@11 on create {
            prose "On acceptance the leader and each standby must be active members with the stated Node.signing_public_key. A new control-only node may be admitted by the same operation. A successor may promote only a standby in the preceding statement. A continuing node keeps its key."
        }
        primary_material@12 on create {
            prose "The leader and standbys host the keeper and need all retained PrimaryMaster and Keeper versions and the primary share of every live TDH2a pair. Reconcile on membership or material changes. Control membership alone gives no custody assignment."
        }
        voter_identity@13 on create {
            prose "Bind every voter to an enrolled worker's node ID and signing public key when adopting the policy. Remove a voter from the policy before evicting its node. Detached verification uses the keys in the preceding policy."
        }
        write_trust@14 on create {
            prose "TrustedPrimary relies on primary authentication and access checks. VerifiedWrites requires author proofs for independent core writes and a leader signature on each seal. Both modes retain all hashes, control authorisation and custody proofs. On upgrade accept existing live permanent keys as the baseline and invalidate temporary write authority. Read sessions survive."
        }
    }
    laws access {
        genesis@1 {
            prose "Authenticate genesis against the pinned tenant identity and founding root signing key. A pinned TrustedPrimary genesis may omit the root signature. The genesis statement hash is the tenant ID."
        }
        preceding_policy@2 {
            prose "Verify every signature over the same statement hash. For a successor resolve signers and powers exclusively from the preceding policy. Reject duplicate signers and count each signing key at most once. Only the preceding control root may replace the policy, including its root key."
        }
        authority@3 {
            prose "Outside a worker promotion, require the control root or one authority covering the complete change. A delegated signer needs promote to change leader and manage_standbys to add or remove members. These powers cannot edit workloads, appoint custodians or change ordinary tenant access."
        }
        workers@4 {
            prose "A promotion quorum can authorise only an exchange of the leader and an existing standby. Preserve all members, their keys and the entire policy. Sum weights of distinct valid voters from the preceding policy and require at least required_weight. Never combine a partial worker quorum with an authority signature."
        }
    }
}

/// Hash the canonical statement in tag order with SHA-256, prefixed by
/// the UTF-8 domain OpenDeploy/control/v1. All signers sign this digest.
/// Neither the assigned record ID nor the set of signatures enters it.
type ControlStatement {
    sequence@1: PositiveU64
    parent@2: oneof {
        type ControlGenesis {
            /// Fresh randomness distinguishes tenants with identical founders.
            nonce@1: [32]u8
            /// SHA-256 of OpenDeploy/initial-root/v1 and the canonical initial RootKey.
            root_commitment@2: [32]u8
        }@1
        type ControlSuccessor {
            previous_hash@1: [32]u8
            resume_from@2: BlockReference
        }@2
    }
    leader@3: ControlMember
    standbys@4: []ControlMember
    policy@5: ControlPolicy
}

/// Exact signed history boundary. Each digest covers the canonical
/// block.StreamHead including write_seq, the chain hash and state_root.
type BlockReference {
    epoch@1: PositiveU64
    block_seq@2: PositiveU64
    core_head_hash@3: [32]u8
    reported_head_hash@4: [32]u8
}

/// The key lets a detached verifier authenticate the member. The node ID
/// locates the corresponding core record. Addresses can change independently.
type ControlMember {
    node_id@1: Node.id
    signing_public_key@2: NonEmptyBytes
}

type ControlPolicy@C58 {
    /// The founder derives this key independently of recovery wrapping.
    root_signing_public_key@1: NonEmptyBytes
    authorities@2: []type ControlAuthority@C59 {
        id@1: PositiveU64
        signing_public_key@2: NonEmptyBytes
        promote@3: bool
        manage_standbys@4: bool
        laws value {
            delegated_power@1 {
                assert promote || manage_standbys
            }
        }
    }
    /// Absent initially. This expresses authorisation only. Election rounds
    /// and agreement on a single successor are outside the stored record.
    promotion_quorum@3: ?type PromotionQuorum@C60 {
        voters@1: []type WeightedVoter {
            member@1: ControlMember
            weight@2: PositiveU32
        }
        required_weight@2: PositiveU64
        laws value {
            reachable@1 {
                assert voters.len() >= 1
            }
            distinct_voters@2 {
                prose "Order voters by strictly increasing node ID. Use distinct signing keys. The sum of weights must cover required_weight."
            }
        }
    }
    /// Applies from the first block of this epoch, including its seal.
    /// Only the preceding control root may change this choice.
    write_trust@4: enum WriteTrust {
        TrustedPrimary@1 | VerifiedWrites@2
    }
    laws value {
        distinct_authorities@1 {
            prose "Order authorities by strictly increasing ID. Each uses a different signing key from the root, every other authority and every voter."
        }
    }
}

type ControlSignature {
    /// Node.id identifies a voter in the preceding quorum.
    signer@1: oneof {
        type ControlRootSigner {
        }@1
        type ControlAuthoritySigner {
            authority_id@1: PositiveU64
        }@2
        Node.id@3
    }
    signature@2: NonEmptyBytes
}
