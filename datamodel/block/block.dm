import "entities/core"
import "entities/reported"

/// The Rust implementation and the limits of its signing and verification
/// are described in docs/engineering/block-log-appender.md. Open design
/// questions are in docs/future-work/event-log-storage.md.
///
/// The log of a tenant is a sequence of blocks. The design is stated for one
/// tenant. How the blocks of several tenants share one write is in
/// outer_block.dm and is a practicality of the managed service.
///
/// - A logical block contains its events and complete seal. The planned
/// disk encoding keeps every signature and records full heads at genesis,
/// every tenth tenant block and leadership boundaries. See
/// docs/future-work/event-log-storage.md. The signed input is unchanged.
/// - The streams are fixed by the protocol, so each is a field. A stream the
/// block does not write is absent from the block and present in the seal.
/// - Derive the tenant ID from the founding ControlStatement hash.
/// Supply it as an input to seal verification even for a detached seal.
/// - The streams are core and reported. ControlRecord belongs to core.
/// Its independently signed statements form a chain within that stream.
/// The first core event of an epoch carries the control change. Check
/// the statement under the preceding policy before using the incoming
/// leader's key to check this block. Genesis uses the pinned founder.
/// The control signatures survive extraction from the enclosing event.
/// - An event is a header, its mutations and the author's signature. A
/// mutation is a header and a body. The header of a mutation names the
/// entity and the change. The body holds the entity.
/// - The hash of a stream uses three levels of canonical commitments.
/// mutation hash   H(H(header), body commitment)
/// event hash      H(H(header), the hash of each mutation, H(signature))
/// stream hash     H(the stream hash before the block, the tag of the
/// stream's field, block_seq, the time of the block,
/// the hash of each event)
/// H is SHA-256. Hash headers, bodies and heads in canonical tag order.
/// The stream tag is big-endian u32. Sequences, epoch and time are
/// big-endian 64-bit integers. For an unsplit body commit H(body).
/// For a split body commit H("OpenDeploy/parts/v2", H(visible body),
/// ordered 32-byte parts). The visible body is MutationBody with the
/// unredacted encoding as its payload. Part 0 is H(redacted encoding)
/// even when that encoding is empty. This applies to both streams.
/// Both full and redacted readers compute the same accepted commitment.
/// - Additional parts are deterministic evidence for acceptance. A
/// custodial Secret appends H(varint(key_id)), H(encrypted_value) and
/// wrap_hash. The author's custody digest binds those three with the
/// unassigned placement. Part 0 also covers the keeper seal at acceptance.
/// A primary Secret has only part 0. CustodialKeyRecovery appends
/// H(canonical wrapped_private_key) for Standard or the ordered hashes of
/// wrapped_custodian_share and wrapped_primary_share for TDH2a.
/// - A SecretMove assigns the new ID in unredacted dependency slots
/// and Ingress certificate pins. Restore that ID to the position-zero
/// placeholder 2^52 to compute the author digest. Private secret uses
/// carry only indexes. The hidden partition digest stays unchanged.
/// A signature that is absent is hashed as the empty byte string. The
/// chain covers each event through the commitments above.
/// - A block states the leader's clock once, and that is the time of every
/// write of the block. The header of an event states no time of the leader.
/// - The event header includes the full operation ID under the hash and
/// signature. An external write uses its protocol operation ID. System
/// writes use wire.SystemOperation in the System partition. Private call
/// IDs and message tags never identify events.
/// - A holder that is sent the hash of a body in place of the body checks
/// the chain the same way using wire.CoreStreamFrame.
/// - A signature is hashed apart from what it signs, so a holder that no
/// longer keeps one keeps its hash and checks the chain the same way. It is
/// what proves the author of a write. A fold does not read it. When a
/// holder may drop it is not defined.
/// - The events of a stream are in the order they were written. Within a
/// block the streams have no order between them. The bytes of a stream block
/// depend on its stream alone.
/// - System.Prune has a signed event with zero mutations in each stream.
/// Both write sequences advance even when no version is removed. The
/// sealed block number identifies the prune. See materialised/retention.dm.
/// - The issuer's signed EntityWrites create of a UserInviteKey,
/// UserRecoveryKey or NodeInviteKey is an independent event. A later redemption names
/// the parent as author and the assigned copy key ID in WriteProof.
/// - A successful mint has two adjacent core events. The assigned node
/// authors Cluster.AcquireCustody with one CustodianContribution create.
/// The leader authors System.AcquireCustody establishing that pending key,
/// its recovery and the first pair for TDH2a. Verify the events against
/// the same reservation and reject the block if either event is missing
/// or mismatched. Each uses its own WriteEvent.signature. The block seal
/// covers both. Later joins do not repeat the mint.
/// - An event holds no request id. Mutation versions prevent repeats.
/// An update or a delete states the version it makes, and the entity is no
/// longer at the version before once the first attempt was applied. A create
/// makes version 1.
/// - AuthorKind identifies the authority behind each event. A user
/// invite authors the create of a user who follows it,
/// and a recovery authors the new credentials of its user. An event of a
/// user names the session it was made in. A write made outside a session,
/// such as a sign-in, names none.
/// - The author of a write made with a root key is the id of that root key
/// (core.RootKey). Root-authored genesis events use id 0. The founding
/// leader authors its own system events in that block as a node.
/// - A read bearer is separate from a signing key. In authenticated replay
/// wire.WriteProof identifies the key and binds the operation to this cluster.
/// A combined sign-in names the read session created in that write.
/// - A mutation is a create, an update, a delete or a clone. A clone is a
/// create that names the entity it is made from.
/// - For signed core writes the author signs the event header and the
/// ordered commitments to the proposal. Use zero for leader-allocated IDs
/// and positional references only where the operation permits them. See
/// protocols.AuthoredWrite. Verify the allocation and restore the authored
/// form before checking the signature. The log commits to the accepted
/// mutations with their assigned IDs. A state tree leaf holds no signature.
/// - A stream block does not state its write_seq. The first event of a stream
/// block takes the number after the head of the stream in the seal of the
/// block before, and each event takes the next. The last number is the head
/// in the seal of this block.
/// - The hash of a head is over the log of its stream: every event, in order.
/// The state root of a head is over the state of its stream after the block:
/// retained versions and their metadata, next IDs and counts of pruned
/// entities and versions. The provisional Rust scheme combines a digest
/// per type, independent of viewer and node paths. Minimum materialised state
/// specifies which information must exist to recompute these roots.
/// - The node projection tree is not under the seal. The node that
/// distributes it builds it from core state, and it has no root.
/// - A block that does not write a stream leaves its head unchanged.
/// Redacted subscribers receive its seal and an empty core event list
/// when the block writes only reported data.
/// - The signed value is a hash over two levels: the tenant id, epoch and
/// block_seq, and the hash of each head. A holder of one stream checks the
/// signature with its own head and the hash of each other head.
/// Who can author a write. A node covers the primary: the primary is a node
/// that the current ControlStatement names as leader.
enum AuthorKind {
    User@1
    Node@2
    RootKey@3
    UserInvite@4
    UserRecovery@5
    NodeInvite@6
    ServiceAccount@7
    AgentSessionInvite@8
}

type StreamBlock@C1 {
    events@1: []type WriteEvent@C2 {
        header@1: type EventHeader@C3 {
            author_kind@1: AuthorKind
            /// the id of the user, the node, the root key, the invite, the
            /// recovery or the service account. 0 for the root key of the
            /// genesis block
            author@2: u64
            session@3: ?oneof {
                reported.UserSession.id@1
                reported.AgentSession.id@2
                core.InstanceSession.id@3
            }
            /// the author's clock at the write
            author_time@4: i64
            /// the operation that authored this event. 0 means unspecified
            operation_id@5: u32
            laws value {
                session_of_a_user@1 {
                    forbid author_kind != User && author_kind != ServiceAccount && session is present
                }
                session_of_its_kind@2 {
                    prose "A user states a user session or an agent session, and a service account states the session of an instance."
                }
            }
        }
        mutations@2: []type Mutation@C4 {
            header@1: type MutationHeader@C5 {
                /// the root tag of the entity in this stream
                entity_type@1: u32
                kind@2: enum MutationKind {
                    Create@1
                    Update@2
                    Delete@3
                    Clone@4
                }
                entity_id@3: u64
                /// the version the write makes: 1 in a create or a clone.
                /// Required in both streams.
                version@4: u32
                source_id@5: u64
                laws value {
                    fields_of_a_kind@1 {
                        forbid kind != Clone && source_id != 0
                        forbid kind == Clone && source_id == 0
                    }
                }
            }
            /// The request payload contains the native entity record.
            /// A split record already contains the two mandatory fields
            /// of StoredMutationBody. Storage uses those bytes directly.
            /// A complete reader checks shared structure before use.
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
        /// the author's, over the event. Absent until writes are signed
        signature@3: ?core.NonEmptyBytes
        laws value {
            mutations_match_operation@1 {
                assert (header.operation_id == 196626) == (mutations.len() == 0)
            }
            retention_author@2 where header.operation_id == 196626 || header.operation_id == 196627 {
                assert header.author_kind == Node && signature is present
            }
            managed_retention_update@3 {
                prose "System.SetManagedRetention (196627) is a core event signed by the current leader with exactly one mutation, an update of SystemConfig on a ManagedHost cluster."
            }
        }
    }
    laws value {
        events_not_empty@1 {
            assert events.len() >= 1
        }
    }
}

/// Where one stream is after a block.
type StreamHead {
    write_seq@1: u64
    hash@2: [32]u8
    state_root@3: [32]u8
}

type Block@R1 {
    block_seq@1: core.PositiveU64 [key]
    /// The sequence of the ControlStatement governing this block.
    epoch@2: u64
    core@3: ?StreamBlock
    reported@4: ?StreamBlock
    /// the leader's clock at the block, epoch ms. It is under the hash of
    /// each stream the block writes
    time@5: i64
    seal@6: type BlockSeal {
        core@1: StreamHead
        reported@2: StreamHead
        signature@3: core.NonEmptyBytes
    }
    laws value {
        writes_a_stream@1 {
            assert core is present || reported is present
        }
        prune_block@2 {
            prose "If any event is System.Prune (196626), each stream must contain exactly one event, System.Prune signed by the current leader. Both have the same header with author_time equal to block time. Apply the pair once, atomically, against the preceding state. Only a new sealed block can commit another prune."
        }
        control_boundary@3 {
            prose "Block 1 opens epoch 1 with the root-authored founding control record. Each successor epoch opens with System.ApplyControl by the incoming leader, carrying the independently authorised ControlRecord. Verify the exact parent named in the statement. All other blocks retain the preceding epoch and contain no control change."
        }
        apply_control@4 {
            prose "ApplyControl creates exactly one ControlRecord. Its only permitted additional effects are the corresponding control-only node admissions and removals and the removal of departed replicas' machine slots. Match all signed node IDs and keys exactly after ID assignment."
        }
    }
}

/// Detached evidence for a candidate's proposed resume point. This
/// reuses the previous leader's block seal signature with the tenant ID
/// and the four fields of the reference as its original signing inputs.
type SignedBlockReference {
    reference@1: core.BlockReference
    signature@2: core.NonEmptyBytes
}

/// Physical encoding of Mutation.body inside a block. Delete has no
/// body. A type with no hidden fields uses payload. All other values use
/// both partition fields, even when either has a zero-length encoding.
/// Encode each as an ordinary record using the original tags. Retain
/// ancestor records, optional presence and union selection on both
/// sides of a split branch. Merge requires matching presence and cases.
/// A list, array or map remains entirely on one side.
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
