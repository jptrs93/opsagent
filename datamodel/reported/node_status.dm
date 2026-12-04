import "core"

type NodeStatus@17 root {
    node_id@1: core.Node.id [key]
    // The time the status was observed. It orders nothing: a status is a
    // version of the statuses of its node, and the write states it.
    updated_at@2: i64
    is_connected@3: bool
    last_connected_at@4: ?i64
    remote_address@5: string
    opendeploy_version@6: string
    runtime_versions@7: string
}
