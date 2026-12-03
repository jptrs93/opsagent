type ChunkLocation {
    local@1: bool
    archive@2: ?(type S3Archive@2 {
    })
    laws {
        held_somewhere {
            assert local || archive is present
        }
    }
}
