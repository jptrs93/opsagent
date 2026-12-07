type ChunkLocation@C1 {
    local@1: bool
    archive@2: ?(type S3Archive {
    }@2)
    laws value {
        held_somewhere@1 {
            assert local || archive is present
        }
    }
}
