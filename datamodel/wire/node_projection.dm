// What is sent to a node and is held nowhere as state.
//
// ProjectionFrame is what a node receives from the node that distributes to
// it: the primary, or a distributor. The node takes its instances, its live
// deployments, its network state and the issuance attempts of its hostnames
// from the content. The tree is NodeProjectionTree in the state_trees module.
//
// - A frame holds content alone. It holds no hash, and a node checks nothing
//   in it.
// - A node acts on the state it receives in frames and on nothing else.
// - The built contract differs. It wraps a frame in a NodeProjection, a frame
//   carries every level between the root and the paths of the node with the
//   hashes of the tree, and a snapshot carries the status watermarks, which
//   are in node_write_stream.dm here.

// One node's part of the projection tree at a block.
type ProjectionFrame mat {
    reserve @2
    reserve @4
    reserve @6
    block_seq@1: u64
    // a snapshot holds everything under each path the node takes, and the
    // node drops what it held before
    snapshot@3: bool
    // in a snapshot: each path the node takes. In an update: what the block
    // changed under those paths
    entries@5: []type ProjectionEntry {
        path@1: ProjectionPath
        removed@2: bool
        node@3: ?ProjectionNode
    }
}

// The tag of each field and the id of each element on the way to a level.
type ProjectionPath {
    elements@1: []u64
}

// One branch or leaf of the projection tree.
type ProjectionNode {
    reserve @3
    reserve @6
    reserve @7
    key@1: u64
    kind@2: enum ProjectionNodeKind {
        reserve @0
        reserve @3
        Leaf@1
        Branch@2
    }
    leaf@4: bytes
    children@5: []ProjectionNode
}
