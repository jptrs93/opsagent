import "block"
import "entities/core"
import "wire"

type NodeHello {
    software_version@1: string
    cluster_protocol_version@2: u32
    /// An absent cursor starts at genesis. Bind each persisted position
    /// to its history since block numbers can recur after failover.
    redacted_through@3: ?type RedactedCursor {
        block_seq@1: core.PositiveU64
        control_hash@2: [32]u8
    }
    full_through@4: ?core.BlockReference
    /// Ask for complete, scoped worker entities instead of projection
    /// frames. Only an admitted worker is eligible. Standbys remain Full.
    entities@5: bool
}

type NodeWelcome {
    cluster_protocol_version@1: u32
    api@2: wire.ApiEndpoint
    opening@3: wire.WriteStreamOpening
    /// The primary selects the mode from committed responsibilities.
    mode@4: enum SubscriptionMode {
        Projection@1
        Redacted@2
        Full@3
        Entities@4
    }
    /// Published head at admission. A replay can catch up to a later head
    /// before the snapshot or CaughtUp message.
    head@5: u64
}

type StoreReset {
    repo@1: string
    requested_at@2: i64
    /// The committed NixStoreGeneration version for this repository. Requests in
    /// one block share a timestamp and can advance the version more than once.
    version@3: u32
}

type NetworkProgress {
    persisted_seq@1: u64
    applied_seq@2: u64
    reconciliation_error@3: ?string
}

/// One contiguous, inclusive range of tenant block numbers. The first
/// range starts immediately after the cursor selected by Welcome.mode.
/// Each subsequent range starts immediately after the previous through.
type ReplayBatch@C3 {
    first@1: u64
    through@2: u64
    format@3: enum BatchFormat { Plain@1 }
    /// Plain is a canonical list of length-prefixed records in block order.
    /// Full carries []block.Block, one per block in the range.
    /// Redacted and Entities carry []wire.CoreStreamFrame, one per block
    /// in the range. Reported-only blocks have an empty core event list.
    data@4: bytes
    laws value {
        range@1 {
            assert first >= 1 && through >= first
        }
    }
}

/// A single committed block for a live projection consumer. The block
/// sequence in projection advances even for an empty delta. Only Redacted
/// includes core. Reported-only blocks have an empty core event list.
type NodeUpdate {
    projection@1: wire.ProjectionFrame
    core@2: ?wire.CoreStreamFrame
}

/// One exact version in the worker's scope. A present payload is a
/// complete logical entity in canonical encoding. Check it against the
/// body commitment derived from CoreMutation.unredacted and commitments.
/// Absence removes this version from local scope even when the entity
/// still exists.
type EntityEntry {
    entity_type@1: u32
    entity_id@2: u64
    version@3: u32
    payload@4: ?bytes
}

/// The handoff snapshot replaces all prior scope. Each live delta adds
/// newly relevant versions and removes versions that left scope, including
/// when a policy or assignment changed without a write to those entities.
/// Unchanged entries are omitted. No key occurs twice in a frame.
type EntityFrame {
    block_seq@1: u64
    entries@2: []EntityEntry
}

/// Apply both parts atomically at the same block, even for an empty delta.
type EntityUpdate {
    entities@1: EntityFrame
    core@2: wire.CoreStreamFrame
}

/// Acquire one committed epoch. Use a fresh transfer recipient and,
/// for TDH2a, a fresh offset known only to this requester and primary.
type AcquireRequest {
    assignment_id@1: core.CustodyAssignment.id
    key_id@2: core.CustodialKey.id
    recipient@3: ReleaseRecipient
    offset_seed@4: ?[32]u8
}

type ShareProof {
    point@1: [32]u8
    proof@2: core.CustodianPair.ShareProof
}

type JoinOffer {
    custody@1: CustodyKeyContext
    node@2: core.Node.id
    join_id@3: [32]u8
    /// Only a threshold join has a complementary primary share.
    primary@4: ?ShareProof
    ephemeral@5: [32]u8
    ciphertext@6: bytes
}

type JoinConfirmation {
    join_id@1: [32]u8
    custodian@2: ShareProof
}

/// Sign the single CustodianContribution create with the node write digest.
/// The attachment opens its recovery commitment.
type MintConfirmation {
    write@1: AuthoredWrite
    recovery@2: core.AsymmetricWrap
}

/// A donor receives the recipient and attempt binding, never its offset.
type TransferRequest {
    custody@1: CustodyKeyContext
    source@2: oneof { core.CustodyAssignment.id@1 | core.CustodianPair.id@2 }
    node@3: core.Node.id
    assignment_id@4: core.CustodyAssignment.id
    recipient@5: ReleaseRecipient
    join_id@6: [32]u8
}

type CustodyTransfer {
    ephemeral@1: [32]u8
    ciphertext@2: bytes
    /// A fresh contribution to the primary's new pair, TDH2a only.
    mask@3: ?bytes
}

type ContributionRequest {
    request@1: ReleaseRequest
    source@2: oneof { core.CustodyAssignment.id@1 | core.CustodianPair.id@2 }
    parts@3: CustodialWriteParts
}

protocol Cluster@2 {
    /// The node is the client. After Welcome, writes and reverse queries
    /// advance independently. Resets replaces the outstanding set. Eviction
    /// ends the node session.
    ///
    /// Projection starts with a snapshot at the published head H.
    /// Redacted receives Replay after redacted_through through H, then
    /// the snapshot at H. Each later Update combines both views.
    /// Entities receives the same replay, then EntitySnapshot at H.
    /// Each later EntityUpdate pairs the redacted block with the scope
    /// changes at that block. No projection frames travel in this mode.
    /// Full receives Replay after full_through through H, then CaughtUp(H)
    /// and one Full per live block. Full consumers derive their own views.
    /// A matching cursor at H skips replay. If the stored position is
    /// outside the accepted prefix, return the succeeding control
    /// evidence. Rebuild from a common prefix before resuming.
    /// On a mode change the primary ends the connection. Negotiate again.
    /// A downgrade suspends service but cannot authorize key destruction.
    operation Connect@8 {
        messages {
            Hello@1: NodeHello
            Welcome@2: NodeWelcome
            Resets@3: []StoreReset
            Evicted@4: Empty
            Closed@5: Empty
            Refused@6: Failure
            Replay@7: ReplayBatch
            Snapshot@8: wire.ProjectionFrame
            Update@9: NodeUpdate
            CaughtUp@10: u64
            Full@11: block.Block
            Rebase@12: []core.ControlRecord
            EntitySnapshot@13: EntityFrame
            EntityUpdate@14: EntityUpdate
        }

        transitions {
            start on client.Hello -> Opening
            Opening on server.Welcome -> Connected
            Opening on server.Refused -> end
            Opening on server.Rebase -> end
            Connected on server.Resets -> Connected
            Connected on server.Replay -> Connected
            Connected on server.Snapshot -> Connected
            Connected on server.Update -> Connected
            Connected on server.CaughtUp -> Connected
            Connected on server.Full -> Connected
            Connected on server.EntitySnapshot -> Connected
            Connected on server.EntityUpdate -> Connected
            Connected on server.Evicted -> end
            Connected on server.Closed -> end
        }

        laws access {
            member@1 {
                prose "An evicted member receives Evicted. A current standby receives Full and derives any worker or custodian views locally. Other workers can request Entities for their own scope. By default they receive Projection, or Redacted with their projection when assigned custody. A voter needs only Projection and signed control evidence. A cursor never grants access."
            }
            accepted_prefix@2 {
                prose "Check the full reference or redacted position against the accepted history at the requested block. Rebase supplies the accepted control chain from genesis. Verify its signatures and the exact handover before discarding a superseded tail. A stale or conflicting chain cannot authorise a rewind."
            }
        }
    }

    /// Report reconciliation progress to the primary.
    operation NetworkStatus@11 {
        messages {
            Request@1: NetworkProgress
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node."
            }
        }
    }

    /// The primary requests logs from this node.
    operation QueryLogs@12 {
        messages {
            Request@1: LogQuery
            Result@2: LogResults
            Refused@3: Failure
            CompressedResult@4: CompressedPayload
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.CompressedResult -> end
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }
    }

    /// The primary requests workload or node metrics from this node.
    operation QueryMetrics@13 {
        messages {
            Request@1: MetricsQuery
            Result@2: MetricResults
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }
    }

    /// The primary requests the preparation output from this node.
    operation PrepareOutput@14 {
        messages {
            Request@1: DeploymentVersion
            Chunk@2: bytes
            Finished@3: Empty
            Failed@4: Failure
        }

        transitions {
            start on server.Request -> Streaming
            Streaming on client.Chunk -> Streaming
            Streaming on client.Finished -> end
            Streaming on client.Failed -> end
        }
    }
}

protocol Cluster@2 {
    /// A holder reconciles one missing epoch. The leader admits a single
    /// mint for a pending key. Established keys always require a donor.
    /// For MintConfirmation sign SHA-256 of "OpenDeploy/node-write/v1",
    /// tenant ID, big-endian u32 operation ID and canonical AuthoredWrite
    /// with signature absent.
    operation AcquireCustody@22 {
        messages {
            Request@1: AcquireRequest
            Mint@2: core.MintOffer
            Join@3: JoinOffer
            RetryAfter@4: u32
            ConfirmMint@5: MintConfirmation
            Acquired@6: oneof { core.CustodyAssignment.id@1 | core.CustodianPair.id@2 }
            Refused@7: Failure
            ConfirmJoin@8: JoinConfirmation
        }

        transitions {
            start on client.Request -> Negotiating
            Negotiating on server.Mint -> Minting
            Negotiating on server.Join -> Joining
            Negotiating on server.RetryAfter -> end
            Negotiating on server.Refused -> end
            Minting on client.ConfirmMint -> Committing
            Joining on client.ConfirmJoin -> Committing
            Committing on server.Acquired -> end
            Committing on server.Refused -> end
        }

        laws access {
            assigned@1 {
                prose "Authenticate the member and require its assignment to cover the key. Recheck the attempt, assignment, epoch and mint recovery recipient on confirmation. Return the durable source after commit. RetryAfter is a delay in milliseconds."
            }
            mint@2 {
                prose "Before generating material verify the signed offer against the committed cluster, leader, leadership epoch, assignment, suite, pending key and active root. Use that root's recovery key after verifying its hash. Persist the material before signing the contribution. Only accept the exact outstanding offer from the assigned author. Expiry, disconnect or a change of leader invalidates the reservation."
            }
        }
    }

    /// The primary routes an established key request to an existing holder.
    operation TransferCustody@23 {
        messages {
            Request@1: TransferRequest
            Result@2: CustodyTransfer
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }

        laws access {
            assigned@1 {
                prose "Require existing and receiving assignments covering this epoch. The donor encrypts the transfer directly for the recipient. The primary rechecks the donor before forwarding the result."
            }
        }
    }

    operation Contribute@24 {
        messages {
            Request@1: ContributionRequest
            Result@2: EncryptedContribution
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }

        laws access {
            assigned@1 {
                prose "The connected member holds the current assignment for the requested key. A threshold contribution requires its live pair for that key. Recheck the same source and entitlement before releasing the reply."
            }
        }
    }
}
