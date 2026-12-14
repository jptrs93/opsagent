import "block"
import "entities/core"

/// Minimum materialised state is an information contract at a block.
/// For each stream the holder must retain enough information to compute
/// its state root from scratch under the agreed hash scheme. A cached
/// digest alone cannot substitute for its inputs. No hierarchy, record
/// layout, iteration order or in-memory representation is prescribed.
///
/// The inputs include each retained entity version, its identity, write
/// metadata and value (absent for a retained deletion). Retention defines
/// membership. The next entity ID and counts of pruned entities and
/// versions must survive even when the last record of a type disappears.
///
/// Composition belongs to the hash scheme. Rust hashes each type's
/// retained set sum together with its allocation and pruning facts.
/// The stream root combines those digests in type order. A type with
/// only counters still contributes. Derived viewer counts are excluded.
/// See docs/future-work/refining-the-engine.md for the inputs and open work.
/// Viewer and node paths, indexes and cached sums are disposable derivatives.
/// storage/state_content.dm specifies one way of keeping the information.
///
/// BlockMeta identifies the checkpoint. Its seal carries the two roots.
/// The checkpoint envelope is separate from the inputs to those roots.
type BlockMeta@M {
    block_seq@1: core.PositiveU64
    epoch@2: u64
    time@3: i64
    seal@4: block.Block.BlockSeal
}
