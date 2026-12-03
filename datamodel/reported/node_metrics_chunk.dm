import "core"

type NodeMetricsChunk@26 root {
    id@1: u64 [key]
    node_id@2: core.Node.id
    day@3: u32
    seq@4: u32 [min = 1]
    min_time@5: i64
    max_time@6: i64
    row_count@7: u64
    size_bytes@8: u64
    sha256@9: [32]u8
    location@10: ChunkLocation
    laws {
        node_metrics_chunk_file {
            unique (node_id, day, seq)
        }
        node_metrics_chunk_time_range {
            assert min_time <= max_time
        }
    }
}
