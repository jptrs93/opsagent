import "entities/core"
import "entities/reported"

/// What the primary sends a node on the connection the node writes on, and
/// the statuses a node writes on it.
///
/// A node reads its projection from the node that distributes to it and
/// writes to the primary: its statuses, its applied reports and its ACME
/// reports. Nothing on the write connection tells a node what to run.
/// The first message of a write connection. The node reports its statuses
/// above each version. On an ordinary reconnect it can retry pending
/// reports. After a handover supersedes its view it discards those reports,
/// reconciles the current assignments and reports fresh observations.
/// The next version follows the leader's watermark, even when the former
/// leader committed a higher version. An absent watermark means zero.
type WriteStreamOpening@M {
    /// the version of the latest status the primary holds for each instance
    /// of the node that has one
    status_watermarks@1: []type StatusWatermark@C4 {
        instance_id@1: core.Instance.id
        version@2: u32
    }
    /// the version of the latest status the primary holds of the
    /// reconciliation of the node, 0 when it holds none
    node_status_version@2: u32
}

/// The status of its reconciliation a node writes: one version of
/// reported.NodeReportedStatus, a create for version 1 and an update for a
/// later one.
///
/// - The node states the version after the one the primary holds, which the
/// opening states, one write at a time.
/// - A node states its status once after the opening and again whenever it
/// is another one. The primary refuses the status it holds as unchanged,
/// and a node takes that refusal as held.
/// - Any other refusal ends the connection, and the next opening states the
/// version to follow.
/// - The built contract carries the version in the snapshot of the
/// projection, as it carries the watermarks.
/// The statuses a node reports in one write: of any number of instances,
/// those of one instance in order of version.
///
/// - The node states the version of each status: 1 for the first status of
/// an instance and the next number for each later one.
/// - The primary takes a batch whole as one write, so it is one block, or
/// refuses it whole. It skips a version it holds, and the version after the
/// one it holds must come next.
/// - A node whose last status is numbered below the version the primary
/// holds gives it the version after the primary's.
/// - A batch holds at most 1000 statuses. A node with more to report drops
/// the oldest of an instance and numbers the rest again.
/// - The built contract carries the watermarks in the snapshot of the
/// projection, and neither side implements the limit.
type StatusBatch@M {
    statuses@1: []type StatusVersion {
        version@1: core.PositiveU32
        status@2: reported.InstanceStatus
    }
}
