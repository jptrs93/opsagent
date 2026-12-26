import "entities/core"

type LogChunk@R23 {
    id@1: u64 [key]
    deployment_id@2: u64
    node_id@3: core.Node.id
    day@4: u32
    level@5: u32
    seq@6: i64
    min_time@7: i64
    max_time@8: i64
    row_count@9: ChunkRows
    size_bytes@10: ChunkBytes
    sha256@11: [32]u8
    location@12: ChunkLocation [redact]
    laws value {
        log_chunk_time_range@1 {
            assert min_time <= max_time
        }
        level_range@2 {
            assert level >= 1 && level <= 2
        }
        /// a node holds the id of a deployment in 31 bits
        deployment_id_fits_31_bits@3 {
            assert deployment_id <= 2147483647
        }
    }
    laws entity {
        log_chunk_file@4 {
            unique (node_id, deployment_id, day, seq)
        }
        /// a node cannot fill the state with files it only states
        unarchived_per_node@5 {
            prose "One node has at most 100,000 LogChunk without an archive copy."
        }
    }
}
