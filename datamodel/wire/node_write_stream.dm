import "core"
import "reported"

// What the primary sends a node on the connection the node writes on, and
// the statuses a node writes on it.
//
// A node reads its projection from the node that distributes to it and
// writes to the primary: its statuses, its applied reports and its ACME
// reports. Nothing on the write connection tells a node what to run.

// The first message of a write connection. The node reports its statuses
// above each version. A new leader states what it holds, so a node sends
// again what a lost tail took.
type WriteStreamOpening@M {
    // the version of the latest status the primary holds for each instance
    // of the node that has one
    status_watermarks@1: []type StatusWatermark@C4 {
        reserve @2
        instance_id@1: core.Instance.id
        version@3: u32
    }
}

// The statuses a node reports in one write: of any number of instances,
// those of one instance in order of version.
//
// - The node states the version of each status: 1 for the first status of
//   an instance and the next number for each later one.
// - The primary takes a batch whole as one write, so it is one block, or
//   refuses it whole. It skips a version it holds, and the version after the
//   one it holds must come next.
// - A node whose last status is numbered below the version the primary
//   holds gives it the version after the primary's.
// - A batch holds at most 1000 statuses. A node with more to report drops
//   the oldest of an instance and numbers the rest again.
// - The built contract carries the watermarks in the snapshot of the
//   projection, and neither side implements the limit.
type StatusBatch@M {
    statuses@1: []type StatusVersion {
        version@1: core.PositiveU32
        status@2: reported.InstanceStatus
    }
}
