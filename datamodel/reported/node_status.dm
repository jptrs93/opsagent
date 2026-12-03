import "core"

type NodeStatus@17 root {
    node_id@1: core.Node.id [key]
    updated_at@2: i64
    is_connected@3: bool
    last_connected_at@4: ?i64
    remote_address@5: string
    opendeploy_version@6: string
    runtime_versions@7: string
    laws {
        clock_monotonic on update {
            assert after.updated_at >= before.updated_at
        }
    }
}
