/// The high 16 bits of a u32 operation ID. The low 16 bits select an
/// operation within that partition. Zero denotes an unspecified operation
/// in historical events. New assignments start at one.
/// Client and Cluster members are declared in the protocols module and
/// Control members in the control module.
enum OperationPartition {
    Client@1
    Cluster@2
    /// Durable operations declared below, including genesis and maintenance.
    System@3
    /// Private runtime calls. Any resulting event uses the ID of the
    /// external or system operation that produced the write.
    Internal@4
    /// Decisions of the control sequence. The ID is in control.ControlChanges
    /// and never in the header of a write: System.ApplyControl records the
    /// decision in the log.
    Control@5
}

/// Historical Client operations. Keep their numbers for replay only.
enum RetiredClientOperation {
    PasswordLogin@8
    RenameAccount@11
    ChangePassword@12
    PasskeyRegister@13
    DeletePasskey@14
    CreateRootAdmin@16
    LinkInfo@19
    CreateAgentSession@26
    UnlockSecrets@46
    /// Retired lookup. ClusterIdentity of the control state binds the
    /// internal cluster CA.
    ClusterCaFingerprint@47
    ViewedUpdates@56
}

/// The signed link exchanges carry proposals under these operation IDs.
/// Only the inner operation is recorded in a write header.
enum LinkOperation {
    AcceptInvite@20
    RedeemRecovery@21
    CreateInvite@22
    CreateRecovery@23
}

/// Low 16 bits of a system event ID. Unless specified otherwise the
/// leader authors these events in core under its node ID without a session.
/// Immediate consequences follow the accepted write in the same
/// block in global write order. See block/block.dm.
enum SystemOperation {
    /// At genesis the root (author 0) installs the first GuardKey and its
    /// recovery copy.
    BootstrapAccess@1
    /// Reconcile affected deployments after a write, restart or drain
    /// release or deadline. Record the pass's Instance creates and
    /// transitions in order in one core event when anything changes.
    ScheduleInstances@2
    /// Record enrolment and connection observations in NodeObservedStatus
    /// in reported. Restore or eviction also clears affected InstanceStatus
    /// observations. Eviction removes the node's local chunk locations,
    /// deleting chunk records without an archive.
    ObserveNode@3
    /// In response to certificate demand, worker progress, connectivity
    /// or a deadline, create or update one AcmeIssuanceAttempt or remove
    /// superseded attempts for the hostname.
    ReconcileCertificates@4
    /// Increment NodeInvite.uses once immediately after the successful
    /// enrolment request in core. Approval consumes no further use.
    ConsumeNodeInvite@5
    /// Increment UserInvite.uses once immediately after the successful
    /// user creation in core. Approval consumes no further use.
    ConsumeUserInvite@6
    /// Increment AgentSessionInvite.uses once in core in the block that
    /// creates the pending AgentSession in reported, before approval.
    ConsumeAgentInvite@7
    /// On account recovery revoke live user sessions, reject pending
    /// agent sessions and revoke approved ones in reported. Revoke the
    /// user's remaining usable agent invites in core in the same block.
    EndSessions@8
    /// At genesis install the TLS material of the leader's node and both
    /// CAs in system secrets. The founding decision admits that node. A
    /// separate bootstrap write creates the global space, built-in grants
    /// and templates, default placement policy and ingress domain policy.
    BootstrapCluster@9
    /// On renewal update only the primary certificate Secret. Retain
    /// its private key and the issuing CA.
    RenewPrimaryCertificate@10
    /// Reconcile a node's reported log and metric chunk inventory for
    /// the requested days and kinds. Create or update local entries and
    /// remove missing copies, retaining archived records.
    ReconcileChunks@11
    /// On confirmed upload update the matching reported log and metric
    /// chunks with the archive's settings version. Preserve local copies.
    ArchiveChunks@12
    /// After storage and reauthorisation create one unclaimed AssetContent
    /// bound to the uploading session. Send Stored only after commit.
    RegisterAssetContent@13
    /// Mark each newly claimed AssetContent attached exactly once in
    /// the same block as the authorised asset write.
    AttachAssetContent@14
    /// At provisioning the root (author 0) creates the initial SystemConfig.
    ProvisionSettings@15
    /// Reserve the first pending key epoch of a scope: for a new space in
    /// the block that creates it, and at genesis for the ingress scope and
    /// the leader scope. Delete the pending keys of a deleted space. Under
    /// TDH2a retire a pair whose leader share the leader lost, and take it
    /// out of the inventory of the leader's node. It updates no other node.
    /// What a control decision calls for is no part of it: the
    /// System.ApplyControl of the decision reserves the next guard version
    /// and the next epochs and retires the pairs itself.
    PrepareCustody@16
    /// On mint follow Cluster.AcquireCustody's contribution immediately
    /// in core. Establish the key and its recovery copy in that block.
    /// Under TDH2a create the pair of the holder, for a mint and for a
    /// join, and state its leader share in the inventory of the leader's
    /// node. It updates no other node, and under Standard no node.
    AcquireCustody@17
    /// Reserved for retention. Sign one zero-mutation write affecting
    /// both branches in a dedicated block.
    Prune@18
    /// Reserved for a provider change on ManagedHost. Update only
    /// SystemConfig.settings.retention in one core mutation.
    SetManagedRetention@19
    /// First write of its block, and at most one in a block. The root
    /// (author 0) creates ControlWrite with the founding decision. The node
    /// of the leader that a decision results in updates ControlWrite with
    /// each authorised successor. The same write holds the operational
    /// effects of the decision, which the leader derives and a full
    /// verifier rebuilds: it binds, admits and evicts nodes, reserves the
    /// next guard version and key epochs, retires pairs, retires temporary
    /// write authority on an upgrade to VerifiedWrites and replaces the
    /// internal TLS secrets with the cluster CA. If the decision updates
    /// LeaderAssignment, this is the only write in the first block of
    /// the new leadership epoch. See control_effects in
    /// entities/core/control_write.dm.
    ApplyControl@20
    /// 21 was AdoptNodeKey and is not used again.
    /// Immediately after a public origin change, revoke all live WebAuthn
    /// UserKeys in ascending ID order. Omit this event if there are none.
    RevokePasskeys@22
    /// Approve the reported session immediately after key creation.
    ApproveAgentSession@23
    /// Activate the approved reported session immediately after its key.
    ActivateAgentSession@24
    /// The leader generates the key of a pending guard version, states its
    /// commitment and writes its recovery copy for the current guard
    /// recipient in the same write.
    EstablishGuardKey@25
    /// The leader creates one GuardKeyRecovery for an established guard
    /// version and the guard recipient of RecoveryPolicy at its current
    /// version, where the version has no copy for that reference.
    RewrapGuardKey@26
}
