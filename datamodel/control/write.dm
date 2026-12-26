/// The low 16 bits of the operation ID of a decision. The high 16 bits are
/// the partition Control, number 5 of wire.OperationPartition.
enum ControlOperation {
    /// Any valid combination of control mutations.
    EntityWrites@1
}

/// The ordered changes of one decision. The proposer, each signer and
/// ControlWrite hold the same value, and its canonical encoding enters
/// the control head.
type ControlChanges@C11 {
    mutations@1: []ControlMutation
    /// The commitment to the operational mutations that follow the
    /// ControlWrite mutation in the outer write: SHA-256 of
    /// OpenDeploy/control-effects/v1, the big-endian u64 count of those
    /// mutations and the accepted hash of each in order.
    effects@2: ?[32]u8
    /// The operation of the decision, as a full operation ID.
    operation_id@3: u32
    laws value {
        /// Control.EntityWrites, 0x00050001.
        operation@8 {
            assert operation_id == 327681
        }
        changes@1 {
            assert mutations.len() >= 1
        }
        once@2 {
            assert all m in mutations : (count n in mutations where n.header.entity_type == m.header.entity_type && n.header.entity_id == m.header.entity_id) == 1
        }
        leader_replacement@7 {
            prose "effects is present exactly in a leader replacement: a decision that updates LeaderAssignment and the principal that the update names."
        }
    }
}

type ControlSignature {
    principal_id@1: ControlPrincipal.id
    role@2: enum SignatureRole { Root@1 | IncomingRoot@2 | Grantee@3 }
    signature@3: [64]u8
}

/// A block boundary of the operational history: the block, the last
/// global write it holds and the hashes of both branch heads.
type BlockReference {
    block_seq@1: u64
    core_head_hash@2: [32]u8
    reported_head_hash@3: [32]u8
    write_seq@4: u64
}
