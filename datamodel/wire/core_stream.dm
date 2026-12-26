import "block"

/// A filtered view of one sealed block. Include every write affecting
/// core, in global order. An explicit reported-only checkpoint carries
/// no events and repeats the previous core head.
/// The signature is the stored block seal signature, which TrustedLeader
/// permits to be empty. epoch is the leadership epoch of the block.
type CoreStreamFrame@M1 {
    block_seq@1: u64
    epoch@2: u64
    events@3: []CoreEvent
    core_head@4: block.StreamHead
    reported_head_hash@5: [32]u8
    signature@6: bytes
    time@7: i64
    /// Last global write position, including omitted writes.
    write_seq@8: u64
    laws value {
        block_seq_positive@1 {
            assert block_seq >= 1
        }
    }
}

/// Retain every mutation of a mixed write, in order, applying field
/// redaction equally to both partitions. Never send reported-only writes.
type CoreEvent@C6 {
    header@1: block.EventHeader
    mutations@2: []CoreMutation
    /// Exact WriteEvent.signature bytes, including any custody signature.
    signature@3: ?bytes
    /// Original global position of this write.
    write_seq@4: u64
    laws value {
        mutations_match_operation@1 {
            assert (header.operation_id == 196626) == (mutations.len() == 0)
        }
        prune_author@2 where header.operation_id == 196626 {
            assert header.author_kind == Node && signature is present
        }
    }
}

/// Delivery form derived from one accepted StoredMutation.
/// Copy its resolved header. Replace the full body with the disclosed
/// bytes and the ordered commitments below. Derive the body commitment
/// during verification. Tag 2 used to carry that digest.
type CoreMutation {
    header@1: block.MutationHeader
    /// Entire unsplit record or the unredacted partition of a split record.
    /// Present even for an empty encoding. Absent only on delete.
    unredacted@3: ?bytes
    /// For a split record, SHA-256 of the redacted partition (even if empty)
    /// followed by any custody digests in order. Empty for unsplit and delete.
    commitments@4: [][32]u8
}
