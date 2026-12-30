import "entities/core"

type NodeMetricsChunk@R25 {
    id@1: u64 [key]
    node_id@2: core.Node.id
    day@3: u32
    seq@4: core.PositiveU32
    min_time@5: i64
    max_time@6: i64
    row_count@7: ChunkRows
    size_bytes@8: ChunkBytes
    sha256@9: [32]u8
    location@10: ChunkLocation [redact]
    laws value {
        node_metrics_chunk_time_range@1 {
            assert min_time <= max_time
        }
    }
    laws entity {
        node_metrics_chunk_file@2 {
            unique (node_id, day, seq)
        }
        /// a node cannot fill the state with files it only states
        unarchived_per_node@3 {
            prose "One node has at most 100,000 NodeMetricsChunk without an archive copy."
        }
    }
}
