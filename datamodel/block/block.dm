import "control"
import "entities/core"
import "entities/reported"

/// The author of the write. The proof identifies its signing key.
enum AuthorKind {
    /// A user acting in person.
    User@1
    /// A worker acting on its operational record.
    Node@2
    /// The root signing authority. Founding writes use author ID 0.
    Root@3
    UserInvite@4
    UserRecovery@5
    NodeInvite@6
    SpaceServiceAccount@7
    /// Requests a pending agent session.
    AgentSessionInvite@8
    /// An agent acting for the user named by author.
    Agent@9
    /// A participant acting under an assignment or entitlement.
    ControlPrincipal@10
    ClusterServiceAccount@11
}

/// One accepted write, recorded once in global order. Keep all mutations
/// in their original order, including those in the other partition.
type WriteEvent@C2 {
    header@1: EventHeader
    mutations@2: []StoredMutation
    /// In VerifiedWrites, independent core writes normally carry an
    /// encoded wire.WriteProof over the header and every proposed mutation.
    /// Check ID assignments and other acceptance changes, then restore
    /// the proposal as defined by protocols.ProposedWrite to verify it.
    /// Root writes carry an encoded core.RootWriteProof showing that
    /// the current root signing threshold was met.
    /// TrustedLeader permits unsigned ordinary writes. A ControlWrite
    /// carries its own signatures. Leader consequences rely on the seal.
    /// Cluster.AcquireCustody carries the node's raw Ed25519 signature
    /// over the proposed contribution. The next write in this block must be the
    /// matching System.AcquireCustody for that reservation, with no proof.
    signature@3: ?core.NonEmptyBytes
    laws value {
        mutations_match_operation@1 {
            assert (header.operation_id == 196626) == (mutations.len() == 0)
        }
        retention_author@2 where header.operation_id == 196626 || header.operation_id == 196627 {
            assert header.author_kind == ControlPrincipal && signature is present
        }
        managed_retention_update@3 {
            prose "System.SetManagedRetention (196627) requires a ManagedHost cluster and one leader-signed core update to SystemConfig."
        }
    }
}

/// Copy every field of an accepted ProposalHeader, including the
/// operation ID. Leader-generated events can omit the nonce.
type EventHeader@C3 {
    author_kind@1: AuthorKind
    /// Author ID. Root names the control_seq whose root signers approve
    /// the write, and 0 at genesis. Link redemption names
    /// the invite or recovery here and its copy key in wire.WriteProof.
    author@2: u64
    /// Workload session or historical read-session handle.
    session@3: ?oneof {
        reported.UserSession.id@1
        reported.AgentSession.id@2
        core.InstanceSession.id@3
    }
    /// Author clock in Unix milliseconds.
    author_time@4: i64
    /// Full Client, Cluster or System operation ID. Zero means unspecified.
    operation_id@5: u32
    /// Present on signed and unsigned proposals. Leader-generated
    /// writes without a submitted proposal omit it.
    nonce@6: ?[8]u8
    laws value {
        session_of_a_user@1 {
            forbid author_kind != User && author_kind != SpaceServiceAccount && author_kind != ClusterServiceAccount && session is present
        }
        session_of_its_kind@2 {
            prose "New user and agent proposals omit the session. A service account names its InstanceSession."
        }
    }
}

/// The logical change after acceptance. The header carries the final
/// entity ID and the entity carries the same key. All references have
/// been resolved. The block codec represents this as EncodedMutation.
type StoredMutation@C4 {
    header@1: MutationHeader
    body@2: MutationBody
    laws value {
        payload_of_a_change@1 {
            forbid header.kind == Delete && body.payload is present
            forbid header.kind != Delete && body.payload is absent
        }
        resolved_ids@2 {
            prose "For a leader-allocated create or clone, header.entity_id and the entity key must both equal the assigned ID. Every reference to an earlier mutation must carry the resolved ID of its target."
        }
    }
}

/// Physical encoding of one StoredMutation in a block. A delete carries
/// only the header. Every other mutation carries full, encoded according
/// to Appendix E. Tag 3 is reserved for an alternative patch body and
/// is invalid in block format 5.
type EncodedMutation {
    reserve @3
    header@1: MutationHeader
    full@2: ?bytes
}

/// Proposed and stored mutations share this header structure. For a
/// leader-allocated create or clone, entity_id is zero in the proposal
/// and the assigned ID in the block. Only a clone names an original in source_id.
type MutationHeader@C5 {
    /// Global entity tag.
    entity_type@1: u32
    kind@2: MutationKind
    entity_id@3: u64
    /// Create and Clone start at 1. Update and Delete add 1.
    version@4: u32
    source_id@5: u64
    laws value {
        clone_kind_has_source_set@1 {
            forbid kind != Clone && source_id != 0 || kind == Clone && source_id == 0
        }
    }
}

enum MutationKind { Create@1 | Update@2 | Delete@3 | Clone@4 }

/// The complete entity at this stage of the write, absent on delete.
/// Proposals encode this record directly. Blocks use EncodedMutation.
/// Redacted delivery uses wire.CoreMutation.
type MutationBody@C7 {
    payload@1: ?bytes
    laws value {
        complete_pair@1 {
            prose "A present payload must contain either the complete unsplit record or both partitions of a split record, as determined by the entity type. Preserve empty partitions."
        }
    }
}

/// A branch head commits to its ordered history and its materialised state.
/// For the branch tag (core 3 or reported 4), select writes affecting it.
/// Each selected write contributes its global position and the hash of
/// the entire event, including the other partition in a mixed write.
/// The history hash covers the previous hash, branch tag, block number,
/// time and ordered contributions. See §8 of the protocol for the bytes.
/// An untouched branch keeps its previous head.
type StreamHead {
    hash@2: [32]u8
    /// Commits to retained versions, write metadata, next IDs and prune
    /// counts. Projections have no separate root.
    state_root@3: [32]u8
}

/// One tenant block. The control state in force determines write trust
/// and the key of the seal: the state that results from a
/// System.ApplyControl as its first write, or else the state of the block
/// before it.
type Block@R1 {
    block_seq@1: core.PositiveU64 [key]
    /// The leadership epoch: the version of LeaderAssignment in force.
    epoch@2: u64
    /// Global write order. The first position is seal.write_seq - writes.len() + 1.
    writes@3: []WriteEvent
    /// Leader acceptance time in Unix milliseconds for all events.
    time@5: i64
    seal@6: type BlockSeal {
        core@1: StreamHead
        reported@2: StreamHead
        /// Leader Ed25519 signature over
        /// H(tenant ID, epoch, block_seq, write_seq, H(core head), H(reported head)).
        /// The cluster ID identifies the tenant. VerifiedWrites requires the
        /// signature, and so does the block of a decision that replaces the
        /// signing key of the leader. TrustedLeader otherwise permits empty
        /// bytes.
        signature@3: bytes
        /// Last accepted write. Advance once per write, including a mixed write.
        write_seq@4: u64
    }
    laws value {
        writes_present@1 {
            assert writes.len() >= 1
        }
        prune_block@2 {
            prose "A prune block contains exactly one leader-signed System.Prune (196626) with no mutations. Its author_time equals block time. It affects both branches."
        }
        control_boundary@3 {
            prose "A block holds at most one System.ApplyControl, always as its first write. Block 1 has epoch 1 and begins with the System.ApplyControl of Root 0. A System.ApplyControl that updates control.LeaderAssignment must be the only write in its block and advances the epoch by one. All other blocks after genesis keep the epoch of the preceding block."
        }
        apply_control@4 {
            prose "The first mutation of a System.ApplyControl creates or updates ControlWrite, and no other write holds a mutation of it. The control state that results governs the rest of the block and its seal. The decision is authorised under the control state before it."
        }
    }
}

/// A signed resume point reuses the preceding leader's seal signature.
/// The reference states no epoch: the seal digest takes the epoch of the
/// block that the reference names.
type SignedBlockReference {
    reference@1: control.BlockReference
    signature@2: core.NonEmptyBytes
}
