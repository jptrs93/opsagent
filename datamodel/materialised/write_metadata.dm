import "block"
import "entities/core"
import "entities/reported"

/// State trees retain acceptance and authorship. Proofs stay in the log.
type WriteMetadata {
    /// Block position, global write position and leader acceptance time.
    acceptance@1: type Acceptance {
        block_seq@1: u64
        write_seq@2: u64
        time@3: i64
    }
    /// Event principal, session and author time with the resulting version.
    authorship@2: type Authorship {
        author_kind@1: block.AuthorKind
        author@2: u64
        session@3: ?oneof {
            reported.UserSession.id@1
            reported.AgentSession.id@2
            core.InstanceSession.id@3
        }
        version@4: core.PositiveU32
        time@5: i64
    }
}
