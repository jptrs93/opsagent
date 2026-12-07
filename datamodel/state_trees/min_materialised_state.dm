import "block_log_proposed"
import "core"

// The minimum materialised state of a tenant: what the storage must be able
// to produce at a block, whatever it keeps in memory and whatever it keeps on
// disk.
//
// - It is the state tree of each stream with the block they are at: the
//   number, the epoch, the time and the seal of the last block that was
//   applied to them. The seal states where each stream is: the number of its
//   last write, the hash of its log and its state root.
// - Built in part: the trees are state.Trees, and the block they are at is
//   the BlockMeta of api-contract, which state.Engine.Head() gives with the
//   size of the log. A block frame states it to a viewer.
// - It is a logical definition. An implementation holds a summary of it in
//   memory and loads the rest, and a viewer holds the part of it that its
//   scope takes (wire/block_frame.dm).
// - The node projection tree is not part of it. It is derived from the core
//   tree, and the node that distributes it can rebuild it.
// - The seal is the BlockSeal of the proposed block log, which has a state
//   root and a signature that are not built. A state root is computed over
//   the entities of a stream and not over the structure of its tree.

type State@M {
    core@1: CoreStateTree
    reported@2: ReportedStateTree
    // the last block applied to the trees
    block@3: leaf type BlockMeta {
        block_seq@1: core.PositiveU64
        epoch@2: u64
        // the leader's clock at the block: the time of every write of it
        time@3: i64
        seal@4: block_log_proposed.Block.BlockSeal
    }
}
