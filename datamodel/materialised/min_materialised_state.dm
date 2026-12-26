import "block"
import "entities/core"

/// Minimum materialised state is an information contract at a block.
/// For each partition the holder must retain enough information to compute
/// its state root from scratch under the agreed hash scheme. A cached
/// digest alone cannot substitute for its inputs. No hierarchy, record
/// layout, iteration order or in-memory representation is prescribed.
///
/// The inputs include each retained entity version, its identity, write
/// metadata and value (absent for a retained deletion). Include eligible
/// versions until System.Prune removes them under retention.dm. If a
/// version survives its immediate successor, preserve the successor's
/// acceptance time with the surviving version for the next age test.
/// The next entity ID and counts of pruned entities and
/// versions must survive even when the last record of a type disappears.
///
/// A snapshot reflects the retained set at its own block. Pruning neither
/// forces a snapshot nor truncates the log. Log compaction and deletion
/// of worker files, bucket objects and backups have separate lifecycles.
///
/// A type with only counters still contributes. Derived viewer counts
/// are excluded. Viewer and node paths, indexes and cached sums are
/// disposable derivatives. See docs/ubiquitous-language.md, Minimum
/// materialised state, for the distinction between retained and derived
/// information. The hash scheme in docs/engineering/refining-the-engine.md
/// defines composition. storage/state_content.dm gives one encoding.
///
/// BlockMeta identifies the checkpoint. Its seal carries the two roots.
/// The checkpoint envelope is separate from the inputs to those roots.
type BlockMeta@M {
    block_seq@1: core.PositiveU64
    epoch@2: u64
    time@3: i64
    seal@4: block.Block.BlockSeal
}
