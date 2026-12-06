import "block_log_proposed"

// What a holder of the core stream alone is sent: a verifier node.
//
// Not built. No node is a verifier, the primary signs no block, and a head
// holds no state root. The design is Verifier nodes in
// docs/future-work/user-signed-mutations-and-two-key-secrets.md. A browser
// is not sent this frame: what a viewer is sent is BlockFrame, in
// block_frame.dm.
//
// - A frame is sent for each block that writes core. A block that writes no
//   core leaves the head of core as it was, and the holder is not sent it.
// - A frame with no events is sent at an interval while core is quiet. It
//   shows that core is unchanged as of block_seq.
// - The holder checks the signature, which is over the tenant id, epoch,
//   block_seq and the hash of each head. It then checks that the events
//   extend its chain to the head of core, and that the state it built has
//   the state root of that head.
// - The control entries that name the leader reach the holder apart from
//   these frames.
type CoreStreamFrame@M1 {
    block_seq@1: u64
    epoch@2: u64
    events@3: ?block_log_proposed.StreamBlock
    core_head@4: block_log_proposed.StreamHead
    reported_head_hash@5: [32]u8
    reserve @6
    signature@7: bytes
    laws value {
        block_seq_positive@1 {
            assert block_seq >= 1
        }
        signature_not_empty@2 {
            assert signature.len() >= 1
        }
    }
}
