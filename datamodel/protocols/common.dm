import "block"
import "entities/core"
import "entities/reported"

/// For signed core writes use wire.WriteProof. Its challenge binds the
/// canonical event header and ordered authored mutation commitments.
/// The selected operation supplies operation_id. Omit the signature.
/// Supply logical payloads. The block codec partitions accepted values.
///
/// When the leader allocates an ID, set the create or clone ID to 0
/// in both the header and the entity. Keep the clone's source_id.
/// Where the operation allows a reference to a preceding create or clone,
/// use 2^52 + its zero-based position among all mutations in this write.
/// The target type must match. EntityWrites forbids such references.
/// The leader assigns consecutive IDs per type in order and resolves
/// references. Verify the assignments and reverse them before checking
/// the signature. Other fields change only as the operation specifies.
type AuthoredWrite {
    author_kind@1: block.AuthorKind
    author@2: u64
    session@3: ?oneof {
        reported.UserSession.id@1
        reported.AgentSession.id@2
        core.InstanceSession.id@3
    }
    author_time@4: i64
    mutations@5: []block.StreamBlock.WriteEvent.Mutation
    signature@6: ?core.NonEmptyBytes
}

/// A case that carries no additional data.
type Empty {
}

/// The reason is stable. Detail is for display and must be safe to disclose.
type Failure {
    reason@1: enum Reason {
        Invalid@1
        Denied@2
        Missing@3
        Conflict@4
        Expired@5
        Unavailable@6
        /// The primary has no room for the request, or its caller is over
        /// a limit. Nothing was applied. The same request can be sent
        /// again later.
        Busy@7
    }
    detail@2: string
}

type Version {
    id@1: string
    label@2: string
    author@3: string
    time@4: i64
}

type DeploymentVersion {
    deployment_id@1: u64
    version@2: u32
}
