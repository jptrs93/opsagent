import "entities/core"

// Proposed. See docs/future-work/event-log-storage.md. Built on SQLite on
// 2026-12-02 without signatures and state roots, and with the epoch fixed at
// 1: docs/engineering/api.md (The write log) states what the built log holds.
//
// The log of a tenant is a sequence of blocks. The design is stated for one
// tenant. How the blocks of several tenants share one write is in
// outer_block.dm and is a practicality of the managed service.
//
// - A block is complete: its events and its seal.
// - The streams are fixed by the protocol, so each is a field. A stream the
//   block does not write is absent from the block and present in the seal.
// - The tenant is not a field of a block. The id of a tenant is the hash of
//   its first control entry. It is an input of the signed value and of
//   nothing else. It is there because one leader key signs for every tenant
//   of a shard, and a reader that holds a seal without the log has no chain
//   to tell one tenant's seal from another's.
// - The streams are core and reported. A session is an entity of core.
// - An event is a header, its mutations and the author's signature. A
//   mutation is a header and a body. The header of a mutation names the
//   entity and the change. The body holds the entity.
// - The hash of a stream is over three levels, each over bytes as stored:
//       mutation hash   H(H(header), H(body))
//       event hash      H(header, the hash of each mutation, H(signature))
//       stream hash     H(the stream hash before the block, the tag of the
//                         stream's field, block_seq, the time of the block,
//                         the hash of each event)
//   A signature that is absent is hashed as the empty byte string. The
//   built chain has this form since storage format 7.
// - A block states the leader's clock once, and that is the time of every
//   write of the block. The header of an event states no time of the leader.
//   Number 1 of the header was that time, stated in each event, until
//   storage format 7.
// - The event header includes the full operation ID under the hash and
//   signature. An external write uses its protocol operation ID. A private
//   or system write uses its own ID. Message tags never identify events.
// - A holder that is sent the hash of a body in place of the body checks
//   the chain the same way. The form in which it is sent is not defined.
// - A signature is hashed apart from what it signs, so a holder that no
//   longer keeps one keeps its hash and checks the chain the same way. It is
//   what proves the author of a write. A fold does not read it. When a
//   holder may drop it is not defined.
// - The events of a stream are in the order they were written. Within a
//   block the streams have no order between them. The bytes of a stream block
//   depend on its stream alone.
// - An event holds no request id. A repeat is refused by the request itself:
//   an update or a delete states the version it makes, and the entity is no
//   longer at the version before once the first attempt was applied. A create
//   makes version 1.
// - The author of an event is a user, a node, a root key, a user invite or
//   a user recovery. An invite authors the create of a user who follows it,
//   and a recovery authors the new credentials of its user. An event of a
//   user names the session it was made in. A write made outside a session,
//   such as a sign-in, names none.
// - The author of a write made with a root key is the id of that root key
//   (core.RootKey). The genesis block is authored by the kind RootKey with
//   id 0: it precedes the first root key.
// - An event made in a session is signed by the key of that session. The session is an entity of core and holds its public key,
//   so a holder of core checks the event against the session it names. An
//   event carries no certificate. The public key of a session is not a field
//   of the session entities yet. The reserved numbers (3 in an event, 5 in a
//   block, 3 in a seal) were the certificate of a session key and the
//   sessions stream, from when the sessions were a stream of their own.
//   Agreed on 2026-12-03: the session an event names is a write session,
//   created at the first write. A sign-in creates a read session, which is
//   outside core and signs nothing (see entities/core/user_session.dm). The key of a
//   write session need not be post-quantum.
// - A mutation is a create, an update, a delete or a clone. A clone is a
//   create that names the entity it is made from. The number 4 of the kind
//   was an append: a write that names no entity and states no version. No
//   entity is written that way, so the kind is not part of the model.
// - The author states the time of the write and signs it. Since 2026-12-03
//   the author signs the event, once: over the author, the session, the
//   author's time and the hash of the header and of the body of each
//   mutation. Every id that a create in the event assigns is replaced by the
//   position of that create wherever it occurs in the event. A consumer of
//   blocks checks it. A leaf of a state tree holds no signature. Until
//   2026-12-03 each mutation was signed over the version, the author's time
//   and the canonical encoding of the entity, and number 4 of a mutation was
//   that signature.
// - A stream block does not state its write_seq. The first event of a stream
//   block takes the number after the head of the stream in the seal of the
//   block before, and each event takes the next. The last number is the head
//   in the seal of this block.
// - The hash of a head is over the log of its stream: every event, in order.
//   The state root of a head is over the state of its stream after the block:
//   retained versions and their metadata, next IDs and counts of pruned
//   entities and versions. The provisional Rust scheme combines a digest
//   per type, independent of viewer and node paths. Minimum materialised state
//   specifies which information must exist to recompute these roots.
// - The node projection tree is not under the seal. The node that
//   distributes it builds it from core state, and it has no root.
// - A block that does not write a stream leaves the head of that stream as it
//   was. A holder of one stream skips a block that does not write it.
// - The signed value is a hash over two levels: the tenant id, epoch and
//   block_seq, and the hash of each head. A holder of one stream checks the
//   signature with its own head and the hash of each other head.

// Who can author a write. A node covers the primary: the primary is a node
// that the control entries give the right to write.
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
            reserve @1
            author_kind@2: AuthorKind
            // the id of the user, the node, the root key, the invite, the
            // recovery or the service account. 0 for the root key of the
            // genesis block
            author@3: u64
            session@4: ?(core.UserSession.id@1 | core.AgentSession.id@2 | core.InstanceSession.id@3)
            reserve @5
            // the author's clock at the write
            author_time@6: i64
            // the operation that authored this event. 0 means unspecified
            operation_id@7: u32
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
                // the tag of a root type of the core module
                entity_type@1: u32
                kind@2: enum MutationKind {
                    Create@1
                    Update@2
                    Delete@3
                    reserve @4
                    Clone@5
                }
                entity_id@3: u64
                // the version the write makes: 1 in a create or a clone.
                // Required in both streams.
                version@4: u32
                source_id@5: u64
                laws value {
                    fields_of_a_kind@1 {
                        forbid kind != Clone && source_id != 0
                        forbid kind == Clone && source_id == 0
                    }
                }
            }
            body@2: type MutationBody {
                reserve @2
                payload@1: ?bytes
            }
            reserve @3
            reserve @4
            laws value {
                payload_of_a_change@1 {
                    forbid header.kind == Delete && body.payload is present
                    forbid header.kind != Delete && body.payload is absent
                }
            }
        }
        reserve @3
        // the author's, over the event. Absent until writes are signed
        signature@4: ?core.NonEmptyBytes
        laws value {
            mutations_not_empty@1 {
                assert mutations.len() >= 1
            }
        }
    }
    laws value {
        events_not_empty@1 {
            assert events.len() >= 1
        }
    }
}

// Where one stream is after a block.
type StreamHead {
    write_seq@1: u64
    hash@2: [32]u8
    state_root@3: [32]u8
}

type Block@R1 {
    block_seq@1: core.PositiveU64 [key]
    epoch@2: u64
    core@3: ?StreamBlock
    reported@4: ?StreamBlock
    reserve @5
    // the leader's clock at the block, epoch ms. It is under the hash of
    // each stream the block writes
    time@7: i64
    seal@6: type BlockSeal {
        core@1: StreamHead
        reported@2: StreamHead
        reserve @3
        signature@4: core.NonEmptyBytes
    }
    laws value {
        writes_a_stream@1 {
            assert core is present || reported is present
        }
    }
}
