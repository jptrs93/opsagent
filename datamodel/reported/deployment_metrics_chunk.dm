import "core"

type DeploymentMetricsChunk@25 root {
    id@1: u64 [key]
    deployment_id@2: u64
    node_id@3: core.Node.id
    day@4: u32
    seq@5: u32 [min = 1]
    min_time@6: i64
    max_time@7: i64
    row_count@8: u64
    size_bytes@9: u64
    sha256@10: [32]u8
    location@11: ChunkLocation
    laws {
        deployment_metrics_chunk_file {
            unique (node_id, deployment_id, day, seq)
        }
        deployment_metrics_chunk_time_range {
            assert min_time <= max_time
        }
    }
}
