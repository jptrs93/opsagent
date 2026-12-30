import "block"
import "entities/core"

/// Minimum materialised state is the information a replica needs at a
/// block to reproduce retained state and continue applying the protocol
/// with the same results as replay from genesis. The replica can rebuild
/// each commitment from this information. Storage layout is independent
/// of the commitment scheme.
///
/// The inputs include each retained entity version, its identity, write
/// metadata and value (absent for a retained deletion). Include eligible
/// versions until System.Prune removes them under retention.dm. If a
/// version survives its immediate successor, preserve the successor's
/// acceptance time with the surviving version for the next age test.
/// The next entity ID and counts of pruned entities and
/// versions must survive even when the last record of a type disappears.
///
/// Recovery also requires the unexpired request identities for replay
/// protection. WriteMetadata omits the nonce. A replica can reconstruct
/// these identities from the corresponding verified event headers.
///
/// A snapshot reflects the retained set at its own block. Pruning neither
/// forces a snapshot nor truncates the log. Log compaction and deletion
/// of worker files, bucket objects and backups have separate lifecycles.
///
/// A type with only counters still contributes. Derived viewer counts
/// are excluded. Viewer and node paths, indexes and cached sums are
/// disposable derivatives. See docs/ubiquitous-language.md, Minimum
/// materialised state, for the distinction between retained and derived
/// information. Section 8.4 and Appendix F.9 of the state protocol
/// specification define how retained records and the ordered changes
/// to authorisation.dm contribute to the format 5 roots.
/// storage/state_content.dm gives one encoding of retained versions.
///
/// BlockMeta identifies the checkpoint. Its seal carries the two roots.
/// The checkpoint envelope is separate from the inputs to those roots.
type BlockMeta@M {
    block_seq@1: core.PositiveU64
    epoch@2: u64
    time@3: i64
    seal@4: block.Block.BlockSeal
}
