import "block_log_proposed"
import "core"

// Built without signatures (WriteMetadata, docs/engineering/api.md). What
// remains is in The author of a write in
// docs/future-work/user-signed-mutations-and-two-key-secrets.md.

// What is stated about the write that produced an entity. It is stored once
// in the block, in the event of the write, and is not part of the entity.
type WriteMetadata {
    // stated by the leader
    acceptance@1: type Acceptance {
        block_seq@1: u64
        // the number of the write in the entity's stream
        write_seq@2: u64
        // the leader's clock
        time@3: i64
    }
    // stated and signed by the author
    authorship@2: type Authorship {
        author_kind@5: block_log_proposed.AuthorKind
        // the id of the user, the node or the root key
        author@1: u64
        // the session the write was made in, for a user alone. An agent is
        // a user whose session is an agent session
        session@6: ?(core.UserSession.id@1 | core.AgentSession.id@2)
        // Counts the writes of the entity. Version 1 is the create. A write
        // of version n is accepted only when the current version is n - 1.
        version@2: u32 [min = 1]
        // the author's clock at the write; acceptance.time minus this is the
        // lag of the write
        time@3: i64
        // over version, time and the canonical encoding of the entity, with
        // the fields the prune rules of the protocol name left out: the id
        // at version 1. Absent until mutations are signed
        signature@4: ?bytes
    }
}
