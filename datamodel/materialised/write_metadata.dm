import "block"
import "entities/core"

/// Built without signatures (WriteMetadata, docs/engineering/api.md). What
/// remains is in The author of a write in
/// docs/future-work/user-signed-mutations-and-two-key-secrets.md. The
/// author's signature is not a write fact: the author signs the write event,
/// a consumer of blocks checks it, and a consumer of a state tree does not
/// (decided 2026-12-03). Number 4 of Authorship was that signature.
/// What is stated about the write that produced an entity. It is stored once
/// in the block, in the event of the write, and is not part of the entity.
type WriteMetadata {
    /// stated by the leader
    acceptance@1: type Acceptance {
        block_seq@1: u64
        /// the number of the write in the entity's stream
        write_seq@2: u64
        /// the leader's clock
        time@3: i64
    }
    /// stated by the author
    authorship@2: type Authorship {
        reserve @4
        author_kind@5: block.AuthorKind
        /// the id of the user, the node, the root key, the invite, the
        /// recovery or the service account
        author@1: u64
        /// the session the write was made in, for a user and for a service
        /// account. An agent is a user whose session is an agent session, and
        /// a service account writes in the session of an instance
        session@6: ?oneof {
            core.UserSession.id@1
            core.AgentSession.id@2
            core.InstanceSession.id@3
        }
        /// Counts the writes of the entity. Version 1 is the create. A write
        /// of version n is accepted only when the current version is n - 1.
        version@2: core.PositiveU32
        /// the author's clock at the write; acceptance.time minus this is the
        /// lag of the write
        time@3: i64
    }
}
