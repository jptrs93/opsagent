import "block"
import "entities/core"

/// A proposal for a signed event. The selected operation supplies the
/// operation_id of the event header before signing or verification.
/// The payload cannot select another operation.
type AuthoredWrite {
    author_kind@1: block.AuthorKind
    author@2: u64
    session@3: ?oneof {
        core.UserSession.id@1
        core.AgentSession.id@2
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
