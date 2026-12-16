import "entities/core"
import "materialised"

/// Physical encoding used by Rust. See The layers of the storage in
/// docs/engineering/refining-the-engine.md.
///
/// What the engine of a tenant keeps in its state file. The storage holds
/// each of these as bytes that it does not read (state_file.dm,
/// chunk_table.dm), so a change here changes no page layout.
///
/// - A series is the elements of one entity type, and the id of the series
/// is the tag of the type. An element is one version of one entity with
/// the metadata of its write. An entity type has a series from the first
/// write of an entity of it.
/// - An element is one record. Its key is 12 bytes: the id of the entity as
/// 8 bytes and then the version of the write as 4 bytes, each with the high
/// byte first. So the versions of an entity are the records whose key
/// starts with its id, in the order of the versions.
/// - A key is of one element: an entity has a version once. The storage does
/// not keep that, and the engine does.
/// - The bytes of the record are an Element.
/// - The number of the write in the stream of the entity is in the metadata
/// of the element (WriteMetadata.acceptance.write_seq) and nowhere else in
/// the record. The storage finds no element by it.
/// What the engine states of the state as a whole (Root.facts). A stream is
/// in it through the seal of the block alone, which holds the head of the
/// core stream and the head of the reported stream.
type StateFacts@M {
    /// the last block applied to the state, with its seal
    block@1: materialised.BlockMeta
    /// the data model version of the writes of each range of blocks, in the
    /// order of first_block. A range ends where the next begins. An element is
    /// stored as it was encoded at its write, and this table states how to
    /// decode it. It is outside every hash of the state
    versions@2: []type VersionRange {
        first_block@1: core.PositiveU64
        data_model_version@2: u32
    }
}

/// What the engine states of the series of an entity type (SeriesHead.facts).
/// A write that adds or removes an element of the series states it again.
type EntitySeriesFacts@M {
    /// Cached set hash of retained elements, absent for an empty set.
    /// The series digest combines this sum with the three counters below.
    /// Rust currently uses a 32-byte sum. The production set hash is open.
    group_hash@1: ?core.NonEmptyBytes
    /// the id that the next entity of the type takes, for a type whose ids
    /// the engine gives. The entities do not give it: the entity with the
    /// highest id may be gone
    next_entity_id@2: ?core.PositiveU64
    /// what the prune rules removed of the type. The elements do not give
    /// it, and neither do the numbers of the records: an entity is not a
    /// record, and one version can be more than one record in a log whose
    /// keys are not yet of one element each
    pruned@3: type PrunedCount {
        entities@1: u64
        /// a status is counted as a version
        versions@2: u64
    }
}

/// The bytes of the record of an element. The entity and the version are the
/// key of the record and are not stated again.
type Element@M {
    /// the metadata of the write, as it was encoded at the write
    metadata@1: core.NonEmptyBytes
    /// the entity, as it was encoded at the write. Absent in a version that
    /// deleted its entity
    value@2: ?core.NonEmptyBytes
    /// Required exactly when the immediately following version has been
    /// pruned. Its original acceptance time in ms is then a state root
    /// input. Never substitute the time of the next surviving version.
    superseded_at@3: ?i64
}
