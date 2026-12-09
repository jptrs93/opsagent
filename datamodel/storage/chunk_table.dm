import "entities/core"

// Proposed, and not built. See The layers of the storage in
// docs/future-work/refining-the-engine.md.
//
// The chunk table of a series: a B-tree with the chunks as its leaves.
//
// - A node is one page. The entries of a node are in the order of the
//   number of the chunk, which is the order the chunks were written in. The
//   tree does not find an element by its key.
// - A table of one node is a tree of one level. A node that is full is
//   split, and the tree gains a level when its root node is split.
// - A new chunk is added at the right edge. A change to an entry, such as a
//   chunk that is written again, writes again the nodes on the path from the
//   entry to the root node, and no other. A node is written once for a merge,
//   however many of its entries changed.
// - The storage gives no order across the chunks of a series, and no one
//   scheme. A chunk states its scheme, and its entry may state facts that
//   let a query leave the chunk out. A query is right with no fact.
// - An entry is the header of its chunk. The blob has no header, and every
//   byte of it is of the scheme.

// One node of a chunk table.
type ChunkTableNode@M {
    body@1: (type InnerNode {
        // in the order of first_seq
        children@1: []type ChildNode {
            // the number of the first chunk under the child
            first_seq@1: core.PositiveU64
            node@2: NodeRef
        }
    }@1 | type LeafNode {
        // in the order of seq
        chunks@1: []ChunkEntry
    }@2)
}

// One chunk of a series: where its blob is and what is known of it without
// a read of the blob.
type ChunkEntry {
    // the number of the chunk in its series. A chunk that is written again
    // takes a new number
    seq@1: core.PositiveU64
    scheme@2: ChunkScheme
    // how many elements the chunk holds
    elements@3: core.PositiveU32
    // the length of the blob in bytes. The last page of the blob may be
    // filled in part
    byte_length@4: core.PositiveU64
    // the hash of the blob. It is for a damaged page, and is apart from the
    // hashes of the state
    hash@5: [32]u8
    // the pages of the blob, in the order of the bytes. One run where a run
    // of pages was free, and more than one where it was not
    pages@6: []type PageRun {
        first@1: PageNumber
        count@2: core.PositiveU32
    }
    // the first and the last key of the chunk, for a scheme that sorts its
    // elements by key. A query for a key outside the range leaves the chunk
    // out
    key_range@7: ?type KeyRange {
        first@1: ElementKey
        last@2: ElementKey
    }
    // the chunk holds an element that is live. A start reads the chunks with
    // this flag to load the working set. What counts as live for each entity
    // type is not defined
    live@8: bool
}

// The key of an element: the entity and the version of the write.
type ElementKey {
    entity_id@1: u64
    version@2: core.PositiveU32
}

// The layout of the blob of a chunk. A reader refuses a scheme it does not
// know. A changed layout is a new case, and so is a compressed form of a
// layout. The scheme names the layout, and the series gives the entity type.
enum ChunkScheme {
    // PlainChunk as it is encoded
    Plain@1
}

// The blob of a chunk of the scheme Plain.
type PlainChunk@M {
    // in the order of the entity id and then the version
    elements@1: []type Element {
        key@1: ElementKey
        // the metadata of the write, as it was encoded at the write
        metadata@2: core.NonEmptyBytes
        // the entity, as it was encoded at the write. Absent in a version
        // that deleted its entity
        value@3: ?core.NonEmptyBytes
    }
}
