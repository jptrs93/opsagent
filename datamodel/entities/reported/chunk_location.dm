import "entities/core"

type ChunkLocation@C1 {
    local@1: bool
    /// A confirmed copy in the store of the archive and the settings that
    /// locate it.
    archive@2: ?type ChunkArchive {
        settings_version@1: core.PositiveU32
    }
    laws value {
        held_somewhere@1 {
            assert local || archive is present
        }
    }
}
