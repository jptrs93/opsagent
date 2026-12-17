import "entities/core"
import "entities/reported"

/// The principal responsible for a write. The proof identifies its signing key.
enum AuthorKind {
    /// Includes agents acting for the user.
    User@1
    /// Includes the leader issuing read sessions and system consequences.
    Node@2
    RootKey@3
    UserInvite@4
    UserRecovery@5
    NodeInvite@6
    ServiceAccount@7
    /// Requests a pending agent session.
    AgentSessionInvite@8
}

/// Events are ordered within each stream. A write affecting both streams
/// repeats its header and proof in each, with only that stream's mutations.
/// Both parts commit atomically. There is no order between streams.
type StreamBlock@C1 {
    events@1: []type WriteEvent@C2 {
        header@1: type EventHeader@C3 {
            author_kind@1: AuthorKind
            /// Principal ID. RootKey uses 0 at genesis. Link redemption names
            /// the invite or recovery here and its copy key in wire.WriteProof.
            author@2: u64
            /// Public session handle. Core verification uses signing records.
            session@3: ?oneof {
                reported.UserSession.id@1
                reported.AgentSession.id@2
                core.InstanceSession.id@3
            }
            /// Author clock in Unix milliseconds.
            author_time@4: i64
            /// Full Client, Cluster or System operation ID. Zero means unspecified.
            operation_id@5: u32
            laws value {
                session_of_a_user@1 {
                    forbid author_kind != User && author_kind != ServiceAccount && session is present
                }
                session_of_its_kind@2 {
                    prose "A user acting through a session names their UserSession or AgentSession. A service account must name its InstanceSession."
                }
            }
        }
        mutations@2: []type Mutation@C4 {
            header@1: type MutationHeader@C5 {
                /// Global entity tag.
                entity_type@1: u32
                kind@2: enum MutationKind {
                    Create@1
                    Update@2
                    Delete@3
                    Clone@4
                }
                entity_id@3: u64
                /// Create and Clone start at 1. Update and Delete add 1.
                version@4: u32
                source_id@5: u64
                laws value {
                    fields_of_a_kind@1 {
                        forbid kind != Clone && source_id != 0
                        forbid kind == Clone && source_id == 0
                    }
                }
            }
            /// Native entity encoding, absent on delete. See StoredMutationBody.
            body@2: type MutationBody {
                payload@1: ?bytes
            }
            laws value {
                payload_of_a_change@1 {
                    forbid header.kind == Delete && body.payload is present
                    forbid header.kind != Delete && body.payload is absent
                }
            }
        }
        /// In VerifiedWrites, independent core writes normally carry an
        /// encoded wire.WriteProof over the header and proposed core changes.
        /// Check ID assignments and other acceptance changes, then restore
        /// the proposal as defined by protocols.AuthoredWrite to verify it.
        /// TrustedPrimary permits unsigned ordinary writes. ControlRecord
        /// carries its own signatures. Leader consequences rely on the seal.
        /// Cluster.AcquireCustody carries the node's raw Ed25519 signature
        /// over the proposed contribution. The next core event must be the
        /// matching System.AcquireCustody for that reservation, with no proof.
        signature@3: ?core.NonEmptyBytes
        laws value {
            mutations_match_operation@1 {
                assert (header.operation_id == 196626) == (mutations.len() == 0)
            }
            retention_author@2 where header.operation_id == 196626 || header.operation_id == 196627 {
                assert header.author_kind == Node && signature is present
            }
            managed_retention_update@3 {
                prose "System.SetManagedRetention (196627) requires a ManagedHost cluster and one leader-signed core update to SystemConfig."
            }
        }
    }
    laws value {
        events_not_empty@1 {
            assert events.len() >= 1
        }
    }
}

/// An absent stream keeps its previous head. H denotes
/// SHA-256 over concatenated inputs. Encode records in canonical tag order.
/// M = H(H(mutation header), accepted body commitment)
/// E = H(H(event header), M..., H(signature bytes or empty))
/// hash = H(previous hash, stream tag, block_seq, time, E...)
/// Hash the stream tag as big-endian u32 (core 3, reported 4) and epoch,
/// block sequence and time as big-endian 64-bit integers.
type StreamHead {
    /// Advances once per event in this stream.
    write_seq@1: u64
    hash@2: [32]u8
    /// Commits to retained versions, write metadata, next IDs and prune
    /// counts. Projections have no separate root.
    state_root@3: [32]u8
}

/// One tenant block. The active ControlStatement determines write trust.
type Block@R1 {
    block_seq@1: core.PositiveU64 [key]
    /// Active ControlStatement sequence.
    epoch@2: u64
    core@3: ?StreamBlock
    reported@4: ?StreamBlock
    /// Leader acceptance time in Unix milliseconds for all events.
    time@5: i64
    seal@6: type BlockSeal {
        core@1: StreamHead
        reported@2: StreamHead
        /// Leader Ed25519 signature over
        /// H(tenant ID, epoch, block_seq, H(core head), H(reported head)).
        /// The founding statement hash identifies the tenant. VerifiedWrites
        /// requires the signature. TrustedPrimary permits empty bytes.
        signature@3: bytes
    }
    laws value {
        writes_a_stream@1 {
            assert core is present || reported is present
        }
        prune_block@2 {
            prose "A prune block contains only one leader-signed System.Prune (196626) per stream. Both headers match and author_time equals block time. Apply the pair once against the preceding state."
        }
        control_boundary@3 {
            prose "System.ApplyControl must be the first core event of each epoch and occur only there. RootKey 0 opens epoch 1 in block 1. The incoming leader opens each successor epoch. Check the exact parent and authorisation under the previous policy. The incoming policy governs this block."
        }
        apply_control@4 {
            prose "System.ApplyControl creates one ControlRecord. Match member IDs and keys after assignment, admit or remove control-only nodes and remove departed replicas' machine slots. On upgrade to VerifiedWrites, revoke all unrevoked user and agent signing keys at block time and delete all instance sessions. Keep permanent credentials and read sessions."
        }
    }
}

/// A signed resume point reuses the preceding leader's seal signature.
type SignedBlockReference {
    reference@1: core.BlockReference
    signature@2: core.NonEmptyBytes
}

/// Delete omits the body. Otherwise store the native payload or both
/// partitions, even when empty. Preserve tags, shared ancestors, optional
/// presence and union cases. Keep each list, array or map on one side.
/// Commit H(MutationBody) for a whole record and H(empty) for delete.
/// For a split record let V be MutationBody containing unredacted.
/// Commit H("OpenDeploy/parts/v2", H(V), commitments...). The first
/// commitment is H(redacted), even when the redacted partition is empty.
/// A custodial Secret adds H(varint(key_id)), H(encrypted_value) and
/// wrap_hash. The redacted partition includes the keeper seal.
/// CustodialKeyRecovery adds H(encoded wrapped_private_key) for Standard
/// or H(encoded wrapped_custodian_share) then H(encoded wrapped_primary_share)
/// for TDH2a. Other records add no further commitments.
type StoredMutationBody@C7 {
    payload@1: ?bytes
    redacted@2: ?bytes
    unredacted@3: ?bytes
    laws value {
        complete_pair@1 {
            forbid redacted is absent && unredacted is present
            forbid redacted is present && unredacted is absent
            forbid payload is present && redacted is present
        }
    }
}
