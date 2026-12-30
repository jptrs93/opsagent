import "entities/core"

type DeploymentMetricsChunk@R24 {
    id@1: u64 [key]
    deployment_id@2: u64
    node_id@3: core.Node.id
    day@4: u32
    seq@5: core.PositiveU32
    min_time@6: i64
    max_time@7: i64
    row_count@8: ChunkRows
    size_bytes@9: ChunkBytes
    sha256@10: [32]u8
    location@11: ChunkLocation [redact]
    laws value {
        deployment_metrics_chunk_time_range@1 {
            assert min_time <= max_time
        }
        /// a node holds the id of a deployment in 31 bits
        deployment_id_fits_31_bits@2 {
            assert deployment_id <= 2147483647
        }
    }
    laws entity {
        deployment_metrics_chunk_file@3 {
            unique (node_id, deployment_id, day, seq)
        }
        /// a node cannot fill the state with files it only states
        unarchived_per_node@4 {
            prose "One node has at most 100,000 DeploymentMetricsChunk without an archive copy."
        }
    }
}
