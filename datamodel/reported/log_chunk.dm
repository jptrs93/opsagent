import "core"

type LogChunk@R24 {
    id@1: u64 [key]
    deployment_id@2: u64
    node_id@3: core.Node.id
    day@4: u32
    level@5: u32
    seq@6: i64
    min_time@7: i64
    max_time@8: i64
    row_count@9: u64
    size_bytes@10: u64
    sha256@11: [32]u8
    location@12: ChunkLocation
    laws value {
        log_chunk_time_range@1 {
            assert min_time <= max_time
        }
        level_range@2 {
            assert level >= 1 && level <= 2
        }
    }
    laws entity {
        log_chunk_file@3 {
            unique (node_id, deployment_id, day, seq)
        }
    }
}
