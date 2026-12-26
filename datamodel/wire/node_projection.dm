/// What is sent to a node and is held nowhere as state.
///
/// ProjectionFrame is what a node receives from the node that distributes to
/// it: the leader, or a distributor. The node takes its instances, its live
/// deployments, its ingress, network state and the issuance attempts of its hostnames
/// from the content. The tree is NodeProjectionTree in the projections module.
///
/// - The entries carry derived projection content. Independently signed
/// control evidence travels alongside them, outside the projection tree.
/// - An ordinary worker reconciles from the snapshot and subsequent updates.
/// - In Redacted mode, Connect supplies a snapshot at the end of core
/// replay. Each live Update combines this frame and the same block's core.
/// A custodian derives its duties from core. No projection
/// path distributes a list of desired keys or peer inventories.
/// - In Entities mode, the worker receives scoped full records alongside
/// the redacted history and derives its own projection locally.
/// - Connect.Welcome carries the status watermarks in node_write_stream.dm.
/// One node's part of the projection tree at a block.
type ProjectionFrame@M {
    block_seq@1: u64
    /// a snapshot holds everything under each path the node takes, and the
    /// node drops what it held before
    snapshot@2: bool
    /// in a snapshot: each path the node takes. In an update: what the block
    /// changed under those paths
    entries@3: []type ProjectionEntry {
        path@1: ProjectionPath
        removed@2: bool
        node@3: ?ProjectionNode
    }
    /// Projection-only snapshots carry the control sequence through this
    /// block, from genesis or from the checkpoint the node pinned. A delta
    /// carries the decisions of its block and is absent when the block
    /// holds none. Redacted subscribers already receive the originals in
    /// core.
    control@4: ?ControlSequence
}

/// The tag of each field and the id of each element on the way to a level.
type ProjectionPath {
    elements@1: []u64
}

/// One branch or leaf of the projection tree.
type ProjectionNode {
    key@1: u64
    kind@2: enum ProjectionNodeKind { Leaf@1 | Branch@2 }
    leaf@3: bytes
    children@4: []ProjectionNode
}
