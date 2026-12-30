import "block"
import "entities/core"
import "entities/reported"

/// A request carries a ProposedWrite directly or alongside operation-specific
/// inputs. Check the header operation ID against the requested action,
/// including for unsigned proposals. The ordered mutations may
/// target both partitions. A proposal has no assigned write sequence number.
/// Where required, sign before acceptance. Exclude signature itself.
/// Ordinary proofs cover the header, the derived signing context and
/// every proposed mutation in order.
/// Encode these proofs as wire.WriteProof. Cluster.AcquireCustody
/// uses the node signature described in block.WriteEvent.
///
/// When the leader allocates an ID, set the create or clone ID to 0
/// in both the header and the entity. Keep the clone's source_id.
/// Where the operation allows a reference to a preceding create or clone,
/// use 2^52 + its zero-based position among all mutations in this write.
/// The target type must match. EntityWrites forbids such references.
/// The leader assigns consecutive IDs per type in order and resolves
/// references. Verify the assignments and reverse them before checking
/// the signature. Other fields change only as the operation specifies.
type ProposedWrite {
    header@1: ProposalHeader
    mutations@2: []ProposedMutation
    signature@3: ?core.NonEmptyBytes
    /// Optional digest for detecting stale submissions. Never
    /// copied to the log. Verifiers derive the signing context independently.
    signing_context_hint@4: ?[32]u8
}

/// A submitted proposal always carries a nonce. The corresponding
/// block.EventHeader also permits leader-generated events without one.
type ProposalHeader {
    author_kind@1: block.AuthorKind
    author@2: u64
    /// Only workloads supply a session in new proposals.
    session@3: ?oneof {
        reported.UserSession.id@1
        reported.AgentSession.id@2
        core.InstanceSession.id@3
    }
    author_time@4: i64
    /// Full partition and operation number of the proposed change.
    operation_id@5: u32
    /// Fresh for each proposal. Preserve on retry with the same author_time.
    nonce@6: [8]u8
}

/// The entity and header use the proposed ID, including zero where
/// the leader assigns the ID. A clone keeps its source ID.
type ProposedMutation@C4 {
    header@1: block.MutationHeader
    body@2: block.MutationBody
    laws value {
        payload_of_a_change@1 {
            forbid header.kind == Delete && body.payload is present
            forbid header.kind != Delete && body.payload is absent
        }
        proposed_ids@2 {
            prose "For a leader-allocated create or clone, header.entity_id and the entity key must both be zero. Only operations permitting references to earlier mutations may use placeholders for those references."
        }
    }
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
        /// The request names a control head or a control sequence number
        /// that is no longer the current one, or an offer made under one.
        /// Nothing was applied. Prepare and sign the request again.
        Stale@8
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
