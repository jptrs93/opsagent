import "control"
import "entities/core"

/// A run of the control sequence for a reader that verifies it on its own:
/// consecutive versions of core.ControlWrite from a stated sequence number.
/// The reader applies them to the control state it already verified, to
/// genesis under its pinned cluster ID, or to the checkpoint beside them.
///
/// - Enrolment, a projection snapshot, a rebase and the reads of the root
/// carry the sequence through the serving control head.
/// - A projection delta carries the decisions of its block.
/// - A reader that pinned a checkpoint states the pin. The leader rebuilds
/// the checkpoint at that sequence number by replay and sends it with the
/// versions that follow. The reader checks the digest of the checkpoint
/// against its pin before it trusts a field of it.
type ControlSequence@C7 {
    /// Present exactly for a reader that stated a pin.
    checkpoint@1: ?control.ControlCheckpoint
    /// control_seq of the first write.
    first@2: control.EntityVersion
    /// One version of ControlWrite for each sequence number from first on,
    /// with no gap.
    writes@3: []core.ControlWrite
    laws value {
        after_checkpoint@1 where checkpoint is control.ControlCheckpoint c {
            assert first == c.control_seq + 1
        }
    }
}

/// What a participant that starts from a control checkpoint pinned.
type CheckpointPin {
    /// control_seq of the checkpoint.
    control_seq@1: control.EntityVersion
    /// SHA-256 of OpenDeploy/control-checkpoint/v1 and the canonical
    /// control.ControlCheckpoint.
    digest@2: [32]u8
}
