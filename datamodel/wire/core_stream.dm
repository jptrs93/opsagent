import "block"

/// One frame per committed block. A reported-only block carries no
/// events and repeats the previous core head. The reported stream
/// contributes its head digest. Time participates in the stream hash.
/// The signature is the stored block seal signature.
type CoreStreamFrame@M1 {
    block_seq@1: u64
    epoch@2: u64
    events@3: []CoreEvent
    core_head@4: block.StreamHead
    reported_head_hash@5: [32]u8
    signature@6: bytes
    time@7: i64
    laws value {
        block_seq_positive@1 {
            assert block_seq >= 1
        }
    }
}

/// Forward System.Prune even when the core root is unchanged. A redacted
/// reader can check the core marker and chain. The reported head digest
/// alone proves neither the matching event nor the remaining archive
/// pins. Checking the full transition requires the missing inputs.
type CoreEvent@C6 {
    header@1: block.StreamBlock.WriteEvent.EventHeader
    mutations@2: []CoreMutation
    /// Authenticated replay decodes a WriteProof for independently signed
    /// events. An eligible pending request can omit the invitation proof.
    /// Primary-authored consequences rely on the block seal.
    signature@3: ?bytes
    laws value {
        mutations_match_operation@1 {
            assert (header.operation_id == 196626) == (mutations.len() == 0)
        }
        prune_author@2 where header.operation_id == 196626 {
            assert header.author_kind == Node && signature is present
        }
    }
}

/// Full and redacted replay share the same canonical entity commitment.
/// payload is the unredacted partition, even when its encoding is empty.
/// A deletion has no payload. For a split value parts starts with the
/// digest of the redacted partition. See block.dm for custody evidence.
type CoreMutation {
    header@1: block.StreamBlock.WriteEvent.Mutation.MutationHeader
    body_hash@2: [32]u8
    payload@3: ?bytes
    parts@4: [][32]u8
}
