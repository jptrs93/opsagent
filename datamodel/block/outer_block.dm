/// The Rust block log implements this layout with fixed-width entries.
/// See docs/engineering/block-log-appender.md and rust/crates/blocklog/src/frame.rs.
///
/// A practicality of the managed service, where one process writes for many
/// tenants. The log of a tenant is a sequence of records, and a record is one
/// Block in a frame of its own with a version, a length and two checksums.
/// Tenant record version 5 adds request nonces and canonical write proof
/// commitments. The independent outer frame format is unchanged. An
/// outer block is one write and one sync. It is this header in a frame,
/// followed by the record of each tenant block, unchanged. Nothing in a
/// tenant's record refers to it, and it is not kept once the records are in
/// the files of their tenants.
type OuterHeader@C6 {
    /// one entry for each record that follows, in the same order
    entries@1: []type OuterEntry {
        /// The cluster ID, the control head at control_seq 1, identifies
        /// the tenant.
        tenant@1: [32]u8
        block_seq@2: u64
    }
    laws value {
        entries_not_empty@1 {
            assert entries.len() >= 1
        }
    }
}
