// Proposed. Not built. See docs/future-work/event-log-storage.md.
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
// - A stream hash covers the hash of that stream before the block, the tag
//   of the stream's field, block_seq and the bytes of the events.
// - The events of a stream are in the order they were written. Within a
//   block the streams have no order between them. The bytes of a stream block
//   depend on its stream alone.
// - An event holds no request id. A repeat is refused by the request itself:
//   an update or a delete states the version it makes, and the entity is no
//   longer at the version before once the first attempt was applied. A create
//   makes version 1.
// - The author states the time of the write and signs it. The signature of a
//   mutation is over the version, the author's time and the canonical
//   encoding of the entity, with the fields the prune rules of the protocol
//   name left out: the id at version 1.
// - A stream block does not state its write_seq. The first event of a stream
//   block takes the number after the head of the stream in the seal of the
//   block before, and each event takes the next. The last number is the head
//   in the seal of this block.
// - The hash of a head is over the log of its stream: every event, in order.
//   The state root of a head is over the state of its stream after the block:
//   the root of the state tree in materialised_state_trees_proposed.
// - The node state root is the root of the node projection tree, which is
//   state derived from core. It is in the head
//   of core because the projection tree is derived from core entities alone.
// - A block that does not write a stream leaves the head of that stream as it
//   was.
// - The signed value covers the tenant id, epoch, block_seq and every field
//   of the seal but the signature.

type StreamBlock {
    events@1: []type WriteEvent {
        // the leader's clock
        time@1: i64
        // 0 = the primary, negative = the agent of user -author
        author@2: i64
        // the author's clock at the write
        author_time@4: i64
        // all of one stream
        mutations@3: []type Mutation {
            // the tag of a root type of the core module
            entity_type@1: u32
            change@2: type Create@1 {
                entity_id@1: u64
                payload@2: bytes
            } | type Update@2 {
                entity_id@1: u64
                // the version the write makes; required in core
                version@2: ?u32
                payload@3: bytes
            } | type Delete@3 {
                entity_id@1: u64
                // the version the write makes; required in core
                version@2: ?u32
            } | type Append@4 {
                payload@1: bytes
            } | type Clone@5 {
                entity_id@1: u64
                // the entity it is made from; the same write deletes it
                source_id@2: u64
                payload@3: bytes
            }
            // the author's, over the version, author_time and the entity;
            // absent until mutations are signed
            author_signature@3: ?bytes
        } [min_items = 1]
    } [min_items = 1]
}

// Where one stream is after a block.
type StreamHead {
    // the write_seq of the last event of the stream
    write_seq@1: u64
    // over the log of the stream
    hash@2: [32]u8
    // the root of the state tree of the stream
    state_root@3: [32]u8
}

type Block root {
    // the one order of the tenant; a block follows the block numbered one less
    block_seq@1: u64 [min = 1]
    // the control entry the leader wrote under
    epoch@2: u64
    core@3: ?StreamBlock
    reported@4: ?StreamBlock
    sessions@5: ?StreamBlock
    // the leader's statement of where the tenant is after the block
    seal@6: type BlockSeal {
        core@1: type CoreHead {
            // the write_seq of the last event of the stream
            write_seq@1: u64
            // over the log of the stream
            hash@2: [32]u8
            // the root of CoreStateTree
            state_root@3: [32]u8
            // the root of the node projection tree, which is derived from core alone
            node_state_root@4: [32]u8
        }
        reported@2: StreamHead
        sessions@3: StreamHead
        // the leader's
        signature@4: bytes [min_length = 1]
    }
    laws {
        writes_a_stream {
            assert core is present || reported is present || sessions is present
        }
    }
}
