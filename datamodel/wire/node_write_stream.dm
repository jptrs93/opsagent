import "core"

// What the primary sends a node on the connection the node writes on.
//
// A node reads its projection from the node that distributes to it and
// writes to the primary: its statuses, its applied reports and its ACME
// reports. Nothing on the write connection tells a node what to run.

// The first message of a write connection. The node replays its status
// history after each time. A new leader states what it holds, so a node
// sends again what a lost tail took.
type WriteStreamOpening mat {
    // the newest status time the primary holds for each instance of the node
    status_watermarks@1: []type StatusWatermark {
        instance_id@1: core.Instance.id
        updated_at@2: i64
    }
}
