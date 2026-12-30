import "block"
import "control"
import "entities/core"
import "wire"

type MemberHello {
    cluster_protocol_version@1: u32
    control@2: ControlQuery
}

type SubscriptionRequest {
    software_version@1: string
    /// An absent cursor starts at genesis. Bind each persisted position
    /// to its history since block numbers can recur after failover.
    core_through@3: ?type CoreCursor {
        block_seq@1: core.PositiveU64
        /// The control head in force at that block.
        control_head@2: [32]u8
    }
    full_through@4: ?control.BlockReference
    /// Ask for complete, scoped worker entities instead of projection
    /// frames. Only an admitted worker is eligible. Standbys remain Full.
    entities@5: bool
    /// The control checkpoint the node starts from in place of genesis. A
    /// control sequence sent on its own then starts with that checkpoint.
    checkpoint@6: ?wire.CheckpointPin
    /// Keep the leader session for writes and reports while a distributor
    /// supplies the projection at the same verified control head.
    delegated@7: bool
}

/// An authenticated worker opens a projection stream on a distributor.
/// The first frame replaces the view at or after minimum_block. Each
/// subsequent frame advances one block. A control change ends the stream.
type DistributionRequest {
    cluster_protocol_version@1: u32
    control_head@2: [32]u8
    minimum_block@3: u64
}

type SubscriptionOpening {
    api@2: wire.ApiEndpoint
    opening@3: wire.WriteStreamOpening
    /// The leader selects the mode from committed responsibilities.
    mode@4: enum SubscriptionMode { Projection@1 | Core@2 | Full@3 | Entities@4 }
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
    /// the last reconciliation of the network failed
    reconciliation_error@3: bool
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
    /// Core and Entities carry []wire.CoreStreamFrame in increasing order.
    /// Include genesis, every core change, the block before each later
    /// control decision and the final block of the range. Other reported-only
    /// blocks may be omitted. Verify continuity against the core history.
    data@4: bytes
    laws value {
        range@1 {
            assert first >= 1 && through >= first
        }
    }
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
/// The snapshot also carries every earlier version of the member's own
/// Node, and a live delta every version of it written in that block,
/// oldest first. These versions prove its profile and never enter scope.
type EntityFrame {
    block_seq@1: u64
    entries@2: []EntityEntry
}

/// Apply both parts atomically at the same block, even for an empty delta.
type EntityUpdate {
    entities@1: EntityFrame
    core@2: wire.CoreStreamFrame
}

/// What a principal asks a holder of key material for. The receiver makes
/// a fresh X-Wing key pair for each request and signs SHA-256 of
/// "OpenDeploy/key-request/v2", the cluster ID and this record with a
/// signature of zeros. The key is the Ed25519 key of the principal. A sender checks the signature
/// against the principal in its own verified control state, that the request
/// names the control head it holds, and that the appointment gives the
/// principal the material. Authority is checked on receipt and again before
/// completion. A request under another head is refused as stale, and the
/// receiver signs a new one.
type KeyRequest@C5 {
    /// The control head as the receiver holds it.
    control_head@1: [32]u8
    principal_id@2: control.ControlPrincipal.id
    /// ScopeShare is the key or share of an entitled custodian, under the
    /// entitlement it names. The others are for a standby: a version of the
    /// guard key, the leader share of a live pair, and what the leader and
    /// the standbys hold of a key of the leader scope, which is the private
    /// key under Standard and the custodian share of its pair under TDH2a.
    material@3: oneof {
        type ScopeShare {
            entitlement_id@1: control.CustodyEntitlement.id
            key_id@2: core.CustodialKey.id
        }@1
        core.GuardKey.id@2
        core.CustodianPair.id@3
        type LeaderScopeKey {
            key_id@1: core.CustodialKey.id
        }@4
    }
    /// The appointment of a standby, for every material but a ScopeShare.
    standby_assignment_id@4: ?control.StandbyAssignment.id
    recipient@5: core.NonEmptyBytes
    signature@6: [64]u8
    laws value {
        appointment@1 {
            assert (material is ScopeShare) == (standby_assignment_id is absent)
        }
        authority@2 {
            prose "The request names the current control head. The appointment it names is live and belongs to principal_id: an entitlement that covers the scope of the key of a ScopeShare, or the StandbyAssignment for any other material. A ScopeShare for a space requires that space to be live. The signature verifies under the Ed25519 key of that principal."
        }
    }
}

/// Where a key or a share comes from, or where it went.
type CustodySource@C6 {
    holder@1: oneof {
        control.CustodyEntitlement.id@1
        core.CustodianPair.id@2
        core.LeaderAndStandbys@3
    }
    laws value {
        source@1 {
            prose "Under Standard the holder is the live entitlement of the sending principal that covers the scope of the key, or LeaderAndStandbys for a key of the leader scope. Under Tdh2a the holder is a live CustodianPair of the key. Naming a source gives no authority to release."
        }
    }
}

/// The material of one request, sealed to its one-time key and bound to
/// the digest of the request. A principal that sends names itself and signs
/// SHA-256 of "OpenDeploy/key-transfer/v2" and this record without its
/// signature, with its Ed25519 key. A holder of a recovery key has no
/// signature: the receiver checks the material against its public key,
/// point or commitment.
type KeyTransfer@C7 {
    request_hash@1: [32]u8
    sender@2: ?control.ControlPrincipal.id
    encapsulation@3: core.NonEmptyBytes
    ciphertext@4: core.NonEmptyBytes
    signature@5: ?[64]u8
    laws value {
        signed_sender@1 {
            assert (sender is present) == (signature is present)
        }
    }
}

/// Acquire one committed epoch. For TDH2a add a fresh offset known only to
/// this requester and the leader. No donor sees it.
type AcquireRequest {
    request@1: KeyRequest
    offset_seed@2: ?[32]u8
}

type ShareProof {
    point@1: [32]u8
    proof@2: core.CustodianPair.ShareProof
}

type JoinOffer {
    custody@1: CustodyKeyContext
    /// The principal that joins.
    principal_id@2: control.ControlPrincipal.id
    join_id@3: [32]u8
    /// Only a threshold join has a complementary leader share.
    leader@4: ?ShareProof
    transfer@5: KeyTransfer
}

type JoinConfirmation {
    join_id@1: [32]u8
    custodian@2: ShareProof
}

/// Sign the single CustodianContribution create with the node write digest.
/// The attachment opens its recovery commitment.
type MintConfirmation {
    write@1: ProposedWrite
    recovery@2: core.SealedCopy
}

/// A donor receives the signed request and the attempt binding, never
/// the offset of the receiver.
type TransferRequest {
    custody@1: CustodyKeyContext
    source@2: CustodySource
    request@3: KeyRequest
    join_id@4: [32]u8
}

type CustodyTransfer {
    transfer@1: KeyTransfer
    /// A fresh contribution to the leader's new pair, TDH2a only.
    mask@2: ?bytes
}

type ContributionRequest {
    request@1: ReleaseRequest
    source@2: CustodySource
    parts@3: CustodialWriteParts
}

/// What the leader asks a holder for: a recovery copy of one established
/// key for the custody recipient of RecoveryPolicy at its current version.
/// The holder takes the public key of the recipient from its own verified
/// control state and seals its key or share to it.
type RewrapRequest {
    custody@1: CustodyKeyContext
    recipient@2: core.WrappingKeyRef
    /// Under TDH2a a live pair of the holder, with the leader share of it
    /// that the leader sealed to the same recipient. The holder states the
    /// points of that pair and includes the sealed leader share unchanged.
    pair@3: ?type RewrapPair {
        pair_id@1: core.CustodianPair.id
        wrapped_leader_share@2: core.SealedCopy
    }
}

protocol Cluster@2 {
    /// Exchange only control evidence until the peer's current role is known.
    operation Connect@8 {
        messages {
            Hello@1: MemberHello
            Welcome@2: ClusterBootstrap
            Refused@3: Failure
        }
        transitions {
            start on client.Hello -> Opening
            Opening on server.Welcome -> end
            Opening on server.Refused -> end
        }
        laws access {
            verified_prefix@1 {
                prose "Authenticate the peer first. Verify each extension against the accepted control position or initial anchor. Repeat while more is true. Only the leader in the resulting verified state may open the member session."
            }
        }
    }


    /// Supply a worker projection at the control head agreed with the leader.
    /// Authenticate the worker by its current transport key. Its identity
    /// selects the projection. End the exchange on loss of authority.
    operation Distribute@31 {
        messages {
            Request@1: DistributionRequest
            Snapshot@2: wire.ProjectionFrame
            Update@3: wire.ProjectionFrame
            Alive@4: Empty
            Closed@5: Empty
        }
        transitions {
            start on client.Request -> Opening
            Opening on server.Snapshot -> Live
            Opening on server.Closed -> end
            Live on server.Update -> Live
            Live on server.Alive -> Live
            Live on server.Closed -> end
        }
    }

    /// The member is the client. After Welcome, writes and reverse queries
    /// advance independently. Resets replaces a worker’s outstanding set. Eviction
    /// ends the node session.
    ///
    /// Direct Projection starts with a snapshot at the published head H.
    /// With delegated set, the leader sends no projection frames. Reconnect
    /// on control change. DistributionRequest goes to the supplier separately.
    /// Core receives Replay after core_through through H, then CaughtUp(H)
    /// and a Core frame for every live block, including reported-only blocks.
    /// Entities receives the same replay, then EntitySnapshot at H.
    /// Each EntityUpdate pairs a core frame with the scope changes in that block.
    /// Only Projection receives projection frames.
    /// Full receives Replay after full_through through H, then CaughtUp(H)
    /// and one Full per live block. Full consumers derive their own views.
    /// A matching cursor at H skips replay. If the stored position is
    /// outside the accepted prefix, return the accepted control sequence.
    /// Rebuild from a common prefix before resuming.
    /// On a mode change the leader ends the connection. Negotiate again.
    /// A downgrade suspends service but cannot authorize key destruction.
    operation Subscribe@29 {
        messages {
            Hello@1: SubscriptionRequest
            Welcome@2: SubscriptionOpening
            Resets@3: []StoreReset
            Evicted@4: Empty
            Closed@5: Empty
            Refused@6: Failure
            Replay@7: ReplayBatch
            Snapshot@8: wire.ProjectionFrame
            Update@9: wire.ProjectionFrame
            CaughtUp@10: u64
            Full@11: block.Block
            Rebase@12: wire.ControlSequence
            EntitySnapshot@13: EntityFrame
            EntityUpdate@14: EntityUpdate
            Connectivity@15: wire.ClusterConnectivity
            Core@16: wire.CoreStreamFrame
        }

        transitions {
            start on client.Hello -> Opening
            Opening on server.Welcome -> Connected
            Opening on server.Refused -> end
            Opening on server.Rebase -> end
            Connected on server.Connectivity -> Connected
            Connected on server.Resets -> Connected
            Connected on server.Replay -> Connected
            Connected on server.Snapshot -> Connected
            Connected on server.Update -> Connected
            Connected on server.CaughtUp -> Connected
            Connected on server.Full -> Connected
            Connected on server.Core -> Connected
            Connected on server.EntitySnapshot -> Connected
            Connected on server.EntityUpdate -> Connected
            Connected on server.Evicted -> end
            Connected on server.Closed -> end
        }

        laws access {
            member@1 {
                prose "An evicted member receives Evicted. An appointed standby receives Full and derives any worker or custodian views locally. An appointed distributor without Full receives Entities covering all active and draining workers. Other standalone custodians receive Core without a worker view. Remote workers receive Entities for their own scope when required by a custody entitlement, the worker minimum or a local request. Other workers receive Projection. Only a leader authorised by VerificationPolicy may supply projections directly. An independently appointed distributor may supply them at the same verified control head. All members verify control. Operational replay verifies the history from the pinned genesis under each block's write trust policy. A cursor never grants access."
            }
            accepted_prefix@2 {
                prose "Check the full reference or core position against the accepted history at the requested block. Rebase supplies the accepted control sequence from genesis, or from the checkpoint the node pinned. Verify its signatures and the exact handover before discarding a superseded tail. A stale or conflicting sequence cannot authorise a rewind. A projection subscriber checks control continuity and replaces its view from a fresh snapshot. When a handover supersedes a view, discard derived state that cannot be associated with the accepted history."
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
    /// tenant ID, big-endian u32 operation ID and the fixed signing
    /// fields in Appendix F. The proposal header must name AcquireCustody.
    operation AcquireCustody@22 {
        messages {
            Request@1: AcquireRequest
            Mint@2: core.MintOffer
            Join@3: JoinOffer
            RetryAfter@4: u32
            ConfirmMint@5: MintConfirmation
            Acquired@6: CustodySource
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
            entitled@1 {
                prose "The author is a principal whose live entitlement covers the scope of the key, or the leader principal for a key of the leader scope. The request names the current control head. Recheck the attempt, the entitlement, the epoch and the mint recovery recipient on confirmation. Return the durable source after commit. RetryAfter is a delay in milliseconds."
            }
            mint@2 {
                prose "Before generating material verify the signed offer against the committed cluster, leader principal, leadership epoch, entitlement, suite, pending key and the custody recipient of RecoveryPolicy at its current version. Use the key of that recipient after verifying its hash. Persist the material before signing the contribution. Only accept the exact outstanding offer from the entitled author. Expiry, disconnect, a change of leader or a change of the recovery recipient invalidates the reservation."
            }
        }
    }

    /// The leader routes an established key request to an existing holder.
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
            entitled@1 {
                prose "The donor and the receiver each hold a live entitlement that covers the scope of this epoch. The donor checks the signature of the request against the signing key of the requesting principal in its own verified control state, that the request names the control head it holds and that the entitlement of the request belongs to that principal. It seals the share to the one-time key of the request and signs the transfer. The leader rechecks the donor before forwarding the result."
            }
        }
    }

    operation Contribute@24 {
        messages {
            Request@1: ContributionRequest
            Result@2: ReleaseContribution
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }

        laws access {
            entitled@1 {
                prose "The connected member is bound to the principal of the live entitlement that covers the scope of the requested key. A threshold contribution requires its live pair for that key. Recheck the same source and entitlement before releasing the reply."
            }
        }
    }

    /// The leader asks a holder for a recovery copy of an established key
    /// for the current custody recipient. The holder answers with a write
    /// that carries the wire.WriteProof of its node over the header and the
    /// proposed mutation, as every write of a member does, in both trust
    /// modes. The write is one create of a CustodialKeyRecovery. The node
    /// of the leader authors the same write itself for a key it holds, with
    /// no exchange.
    operation RewrapCustody@27 {
        messages {
            Request@1: RewrapRequest
            Write@2: ProposedWrite
            Declined@3: Failure
            Written@4: NodeReceipt
            Refused@5: wire.OperationError
        }

        transitions {
            start on server.Request -> Sealing
            Sealing on client.Write -> Committing
            Sealing on client.Declined -> end
            Committing on server.Written -> end
            Committing on server.Refused -> end
        }

        laws access {
            holder@1 {
                prose "The author is a principal whose live entitlement covers the scope of the key, or the leader principal for a key of the leader scope. The write is exactly one create of a CustodialKeyRecovery with zero ID for an Established key."
            }
            threshold_copy@2 {
                prose "Under Tdh2a the copy states the points of a live CustodianPair of the key whose holder is the entitlement of the author, or LeaderAndStandbys for a key of the leader scope. Its wrapped_leader_share is the copy that the leader sealed for this request."
            }
        }
    }
}
