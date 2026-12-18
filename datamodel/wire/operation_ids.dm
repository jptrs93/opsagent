/// The high 16 bits of a u32 operation ID. The low 16 bits select an
/// operation within that partition. Zero denotes an unspecified operation
/// in historical events. New assignments start at one.
/// Client and Cluster members are declared in the protocols module.
enum OperationPartition {
    Client@1
    Cluster@2
    /// Durable operations declared below, including genesis and maintenance.
    System@3
    /// Private runtime calls. Any resulting event uses the ID of the
    /// external or system operation that produced the write.
    Internal@4
}

/// Low 16 bits of a system event ID. Unless specified otherwise the
/// leader authors these events in core under its node ID without a session.
/// Immediate consequences follow the whole accepted write in the same
/// block. Ordering is local to each stream. See block/block.dm.
enum SystemOperation {
    /// At genesis the root (author 0) installs the initial RootKey and
    /// SecretKeyslot records. Legacy bootstrap can also create users,
    /// read sessions, grants and templates outside authenticated replay.
    BootstrapAccess@1
    /// Reconcile affected deployments after a write, restart or drain
    /// release or deadline. Record the pass's Instance creates and
    /// transitions in order in one core event when anything changes.
    ScheduleInstances@2
    /// Record enrolment and connection observations in NodeObservedStatus
    /// in reported. Only the machine slot deletions below belong to core.
    /// Restore or eviction also clears affected InstanceStatus observations.
    /// Eviction removes the node's machine slots and local chunk locations,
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
    /// At genesis install the initial node if needed, the primary's TLS
    /// material and both CAs in system secrets. A separate
    /// bootstrap write creates the global space, built-in grants and
    /// templates, default placement policy and ingress domain policy.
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
    /// Reserve pending key epochs and reconcile assignments, pairs and
    /// node inventories with the change of space or membership. Provisioning
    /// and recovery also use this operation to install slots or replace pairs.
    PrepareCustody@16
    /// On mint follow Cluster.AcquireCustody's contribution immediately
    /// in core. Establish the key and its recovery record in that block.
    /// Mint and later acquisitions may update the leader's inventory
    /// and create or replace the holder's TDH2a pair.
    AcquireCustody@17
    /// Reserved for retention. Sign one zero-mutation event per stream
    /// with identical headers in a dedicated block. Apply the pair once.
    Prune@18
    /// Reserved for a provider change on ManagedHost. Update only
    /// SystemConfig.settings.retention in one core mutation.
    SetManagedRetention@19
    /// First core event of each epoch. The root (author 0) creates the
    /// founding ControlRecord. The incoming leader records each authorised
    /// successor at its exact parent, together with the corresponding
    /// membership changes and removal of departed replicas' machine slots.
    /// Upgrading to VerifiedWrites also retires temporary write authority.
    ApplyControl@20
    /// A worker of a migrated Go cluster can be named by the certificate
    /// that cluster issued. When the node presents that certificate for
    /// renewal, restate its reported.identifier as the SHA-256 of its public
    /// key in one core mutation. Nothing else of the node changes.
    AdoptNodeKey@21
}
