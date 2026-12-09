import "entities/core"
import "materialised"

// Proposed, and not built. See The layers of the storage in
// docs/future-work/refining-the-engine.md, which states for each point
// whether the user stated it, agreed to it, or has not confirmed it.
//
// The state file of a tenant: the minimum materialised state of the
// materialised module as an engine in Rust keeps it on disk. The log of the
// tenant is apart from it and is what makes a write durable. The state file
// is behind the log, and a start replays the blocks after the block of its
// root.
//
// - A tenant has one state file. It is a sequence of pages of one size, and
//   a page is named by its number: page n is at the offset n times the page
//   size.
// - Pages 0 and 1 are the two root slots. Every other page is a node of a
//   chunk table, a page of the blob of a chunk, or free.
// - A read goes from a root slot to the chunk table of a series, and from an
//   entry of the table to the pages of a chunk.
// - The file is written copy on write. A merge writes its chunks and its
//   nodes to free pages and syncs. It then writes the new root to the slot
//   that does not hold the current root, and syncs. A page that the current
//   root references is never written.
// - An open reads both slots, leaves out a slot whose hash does not match,
//   and takes the root with the higher root_seq.
// - The free pages are not stored. They are every page that the root does
//   not reference, which a start finds from the chunk tables with no read of
//   a blob.
// - The elements of the state are under the state roots of the seal, which
//   are over the elements alone. Nothing of this module is under them: the
//   chunks an element is in, their schemes and their pages can change with
//   no change to a root.

// The number of a page of the state file. A page that a root references is
// page 2 or later.
scalar PageNumber = u64

// One of the two root slots, which are pages 0 and 1.
type RootSlot@M {
    root@1: Root
    // the hash of root as it is encoded. The hash function is not chosen
    hash@2: [32]u8
}

// What a root slot holds: where the state is and where each series is.
type Root {
    // counts the roots written to the file, from 1. It is apart from the
    // number of the block, because a root can be written again at the same
    // block
    root_seq@1: core.PositiveU64
    // the format of the state file
    format@2: u32
    // the size of a page in bytes
    page_size@3: core.PositiveU32
    // the last block applied to the state, with its seal
    block@4: materialised.State.BlockMeta
    // the data model version of the writes of each range of blocks, in the
    // order of first_block. A range ends where the next begins. An element is
    // stored as it was encoded at its write, and this table states how to
    // decode it. It is outside every hash of the state
    versions@5: []type VersionRange {
        first_block@1: core.PositiveU64
        data_model_version@2: u32
    }
    // the series of the core stream, in the order of entity_type
    core@6: []Series
    // the series of the reported stream, in the order of entity_type
    reported@7: []Series
}

// The elements of one entity type of one stream. An element is one version
// of one entity with the metadata of its write. An entity type with no
// element has no series.
type Series {
    // the tag of a root type of the module of the stream
    entity_type@1: u32
    // the set hash of the elements of the series, which is the hash of the
    // group of the type under the state root of the stream. The set hash is
    // not chosen, so its length is not stated
    group_hash@2: core.NonEmptyBytes
    // how many elements the series holds
    elements@3: core.PositiveU64
    // the number of the last chunk written to the series. A new chunk takes
    // the next number
    last_chunk_seq@4: core.PositiveU64
    // the root node of the chunk table of the series
    table@5: NodeRef
    // how many levels the chunk table has. 1 is a table of one node
    levels@6: core.PositiveU32
}

// A reference to a node of a chunk table.
type NodeRef {
    page@1: PageNumber
    // the hash of the node as it is encoded, so a root vouches for every
    // node and every chunk under it
    hash@2: [32]u8
}
