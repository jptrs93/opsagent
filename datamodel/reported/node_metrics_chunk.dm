import "core"

type NodeMetricsChunk@R26 {
    id@1: u64 [key]
    node_id@2: core.Node.id
    day@3: u32
    seq@4: core.PositiveU32
    min_time@5: i64
    max_time@6: i64
    row_count@7: u64
    size_bytes@8: u64
    sha256@9: [32]u8
    location@10: ChunkLocation
    laws value {
        node_metrics_chunk_time_range@1 {
            assert min_time <= max_time
        }
    }
    laws entity {
        node_metrics_chunk_file@2 {
            unique (node_id, day, seq)
        }
    }
}
