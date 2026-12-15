import "entities/core"

// What the primary observes of a node: its connection. The primary writes
// it, as a version of the statuses it observed of the node, when a session
// of the node opens or ends and when a machine asks for enrolment.
//
// - A node the primary observed nothing of has none.
// - What a node states of itself is in core.Node.reported, and what it
//   states of its reconciliation in NodeReportedStatus.
// - Tag 6 was the release of the agent, which core.Node.reported.agent
//   states, and tag 7 the versions of the runtimes of the node, which
//   NodeReportedStatus states. Storage format 7 removed both from the log.
type NodeObservedStatus@R17 {
    node_id@1: core.Node.id [key]
    // The time the status was observed. It orders nothing: a status is a
    // version of the statuses of its node, and the write states it.
    updated_at@2: i64
    is_connected@3: bool
    last_connected_at@4: ?i64
    // the address the session of the node, or its request for enrolment,
    // came from
    remote_address@5: string
    reserve @6
    reserve @7
    laws access {
        permissions@1 {
            prose "Viewing a NodeObservedStatus requires its node to be visible."
        }
    }
}
