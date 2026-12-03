import "core"

type LogChunk@24 root {
    id@1: u64 [key]
    deployment_id@2: u64
    node_id@3: core.Node.id
    day@4: u32
    level@5: u32 [max = 2, min = 1]
    seq@6: i64
    min_time@7: i64
    max_time@8: i64
    row_count@9: u64
    size_bytes@10: u64
    sha256@11: [32]u8
    location@12: ChunkLocation
    laws {
        log_chunk_file {
            unique (node_id, deployment_id, day, seq)
        }
        log_chunk_time_range {
            assert min_time <= max_time
        }
    }
}
