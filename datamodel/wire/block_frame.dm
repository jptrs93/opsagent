import "control"
import "entities/core"
import "entities/reported"
import "materialised"
import "projections"

/// What a viewer is sent: a browser, or the session of an agent.
///
/// Viewer permissions govern these leaves independently of the log
/// partitions. A member following redacted history receives CoreStreamFrame.
/// A worker selecting Entities also receives its scoped full versions.
///
/// A viewer holds a part of both disposable viewer forests,
/// ViewerCore and ViewerReported. A block frame states that part, or
/// the changes of one block to it, with a frame for each tree.
///
/// - The part is cut by the scope of the viewer: the paths its grants and
/// the node access policies let it take. The primary computes the scope
/// and sends nothing outside it. No viewer takes a guard key record,
/// a custody record or a chunk record.
/// - The part holds the view state of a list and not the list. Where a tree
/// holds more of a list than its view state, a descriptor states how many
/// elements the list holds.
/// - Viewer leaves omit secret contents.
/// Owners in person receive the complete User and their session token
/// hashes. An agent receives the hash of its own session only.
/// An authorized viewer receives the link key with each invite or recovery.
/// Asset views omit storage keys, archive settings and upload session bindings.
/// - The block metadata includes the block seal. The paths have no
/// separate hashes or inclusion proofs.
/// - The receipt of a write is a BlockFrame with a core frame alone: the
/// leaves the core tree holds for what the write touched, cut by the scope
/// of the writer, at the block they were read at.
/// One message of the stream of a viewer.
///
/// - A connection opens with the sidecars and then the first block frame,
/// which holds the whole part of the viewer.
/// - A later message carries the block frame of a block that changes the
/// part of the viewer, or one or more sidecars, or it is a heartbeat.
/// - A sidecar is a value that is no part of a state tree. It is sent whole,
/// replaces the one the viewer held, and has no block of its own.
type ViewerMessage@M {
    /// nothing but block_seq changed
    heartbeat@1: bool
    /// the block the viewer is now at. A message with a block frame states
    /// the same number in it
    block_seq@2: i64
    block@3: ?BlockFrame
    /// the backup of the write log to the bucket, as the replicator of the
    /// leader states it, with the placement of the asset content. Sent to a
    /// viewer who may view the cluster
    backup_status@4: ?type BackupStatus {
        /// the Backup settings enable the backup
        configured@1: bool
        running@2: bool
        /// the bucket holds every block of the log
        in_sync@3: bool
        /// the last time an upload left the bucket with every block the log
        /// held, epoch ms
        last_sync_at@4: ?i64
        error@5: string
        asset_pending@6: u32
        asset_target_s3@7: bool
        asset_error@8: string
        asset_keep_local@9: bool
        /// the database file with its write-ahead log
        db_size_bytes@10: u64
        /// the last block of the log
        local_block_seq@11: i64
        /// the last block the bucket holds from block 1 with no gap
        remote_block_seq@12: i64
        /// the storage format of the log, which names the directory of the
        /// bucket the replicator writes
        format@13: u32
        /// the directories of other formats the bucket holds
        other_formats@14: []u32
        /// the files of the directory
        files@15: u32
        /// epoch ms
        last_compaction_at@16: ?i64
    }
    /// A message for each visible deployment targeted by an Ingress
    /// the primary cannot serve as stated.
    ingress_diagnostics@5: ?type IngressDiagnosticList {
        items@1: []type IngressDiagnostic@C1 {
            deployment_id@1: core.Deployment.id
            message@2: string
        }
    }
    /// Only viewers with cluster.view receive this status.
    secrets_status@6: ?type SecretsStatus {
        /// the leader holds the current guard version
        unlocked@1: bool
        /// The current guard version, absent while the vault is locked.
        guard_version@5: ?core.PositiveU32
    }
    /// derived for the viewer from the node access policies: the spaces each
    /// node the viewer takes may run, within the spaces the viewer takes
    node_access@7: ?type NodeAccessList {
        items@1: []type NodeAccess@C2 {
            node_id@1: core.Node.id
            run_deployment_spaces@2: []core.Space.id
            /// Derived for visible nodes from the control state: the node is
            /// bound to the principal of the LeaderAssignment, or of a
            /// StandbyAssignment.
            leader@3: bool
            standby@4: bool
            principal_id@5: ?control.ControlPrincipal.id
        }
    }
}

/// The part of a viewer at a block, or the changes of one block to it: a
/// frame for each tree.
///
/// - The first block frame of a connection holds both frames, each with
/// every leaf of the part in its tree. The viewer drops what it held. No
/// field says that a block frame is the first: its place in the connection
/// does.
/// - Every later block frame holds the changes of one block within the
/// scope, with a frame for each tree the block changed for the viewer. A
/// block that changes nothing the viewer takes sends no block frame.
/// - A block that changes the scope is sent as what it does to the part: a
/// removal for each path the viewer no longer takes, and the leaves under
/// each path it gained. The whole part is not sent again.
/// - No change of one tree depends on a change of the other.
type BlockFrame@M {
    /// the block the frame is at: its number, its epoch, its time and its
    /// seal, which states the global position of its last write
    block@1: materialised.BlockMeta
    core@2: ?CoreFrame
    reported@3: ?ReportedFrame
    /// The size of the write log at the block: the bytes of every block up
    /// to it, each as a record of a file of blocks, uncompressed. Stated
    /// for a cluster admin, and 0 for any other viewer and in the receipt
    /// of a write.
    log_size_bytes@4: u64
}

/// The changes to ViewerCore, applied in order.
///
/// CoreFrame and ReportedFrame hold the same fields, and each carries the
/// changes of its own tree: a change of one cannot hold a leaf of the other.
type CoreFrame {
    changes@1: []CoreStateChange
}

/// The changes to ViewerReported, applied in order.
type ReportedFrame {
    changes@1: []ReportedStateChange
}

/// One change to the core tree: the leaf now at a path, or the removal of a
/// path. ReportedStateChange is the same for the reported tree.
type CoreStateChange@C3 {
    /// The tag of each field and the id of each element on the way from the
    /// top type of the tree to the leaf. The element of a list of versions
    /// is the version. An ACME hostname group is keyed by the first 53 bits
    /// of the SHA-256 of its hostname. Every element is below 2^53.
    path@1: []u64
    /// the path is gone, with everything under it
    removed@2: bool
    /// the leaf at the path, absent in a removal. A JSON response carries
    /// entity_type, entity_id and version beside it
    leaf@3: ?CoreStateLeaf
    laws value {
        a_change_sets_or_removes@1 {
            forbid removed && leaf is present
            forbid !removed && leaf is absent
        }
    }
}

/// One change to the reported tree: the leaf now at a path, or the removal
/// of a path.
type ReportedStateChange@C5 {
    /// The tag of each field and the id of each element on the way from the
    /// top type of the tree to the leaf. The element of a list of versions
    /// is the version. Every element is below 2^53.
    path@1: []u64
    /// the path is gone, with everything under it
    removed@2: bool
    /// the leaf at the path, absent in a removal. A JSON response carries
    /// entity_type, entity_id and version beside it
    leaf@3: ?ReportedStateLeaf
    laws value {
        a_change_sets_or_removes@1 {
            forbid removed && leaf is present
            forbid !removed && leaf is absent
        }
    }
}

/// The core tree path determines the leaf kind. The frame also states it
/// explicitly. Each tree numbers its own alternatives. A wrapped entity
/// includes the metadata of its last write. Guard key records, custody
/// records and instance credentials have no viewer leaves.
type CoreStateLeaf {
    value@1: oneof {
        projections.Wrapper<core.SystemConfig>@1
        projections.Wrapper<core.Node>@2
        projections.Wrapper<core.NetworkPolicy>@3
        projections.Wrapper<core.DomainAllocation>@4
        projections.Wrapper<core.NodeAccessPolicy>@5
        projections.Wrapper<core.ClusterGrantTemplate>@6
        projections.Wrapper<core.ClusterGrant>@7
        projections.Wrapper<core.NixStoreGeneration>@8
        projections.Wrapper<core.AcmeIssuanceAttempt>@9
        projections.Wrapper<core.Space>@10
        projections.Wrapper<?core.Deployment>@11
        projections.Wrapper<core.Instance>@12
        projections.Wrapper<core.Secret>@13
        projections.Wrapper<core.PlainValue>@14
        projections.Wrapper<core.VaultDirectory>@15
        projections.Wrapper<core.AssetDirectory>@16
        projections.Wrapper<core.User>@17
        projections.Wrapper<reported.AgentSession>@18
        projections.Wrapper<reported.UserSession>@19
        u64@20
        string@21
        projections.Wrapper<core.UserInvite>@22
        projections.Wrapper<core.UserRecovery>@23
        ListDescriptor@24
        projections.ViewerCore.CoreCounts.CoreEntityCounts@25
        projections.ViewerCore.CoreCounts.DeploymentCounts@26
        projections.ViewerCore.CoreCounts.InstanceCounts@27
        projections.ViewerCore.CoreCounts.NodeCounts@28
        projections.ViewerCore.CoreCounts.ValueCounts@29
        projections.ViewerCore.CoreCounts.ReconcilingEntityCounts@30
        projections.Wrapper<core.NodeInvite>@31
        projections.Wrapper<core.NodeProfile>@32
        projections.Wrapper<core.SpaceServiceAccount>@33
        projections.Wrapper<core.AgentSessionInvite>@34
        projections.Wrapper<projections.AssetView>@35
        projections.Wrapper<core.Ingress>@36
        projections.Wrapper<core.SpaceGrantTemplate>@37
        projections.Wrapper<core.SpaceGrant>@38
        projections.Wrapper<core.Source>@39
        projections.Wrapper<core.ClusterServiceAccount>@40
        projections.Wrapper<core.SecretPlacement>@41
        projections.Wrapper<core.PlainValuePlacement>@42
        projections.Wrapper<core.AssetPlacement>@43
        projections.Wrapper<core.UserProfile>@44
    }
}

/// The reported tree carries the latest visible status of each instance
/// or node at its actual version. Reported entities have no write wrapper.
type ReportedStateLeaf {
    value@1: oneof {
        reported.InstanceStatus@1
        reported.NodeObservedStatus@2
        u64@3
        ListDescriptor@4
        projections.ViewerReported.ReportedCounts.ReportedEntityCounts@5
        projections.ViewerReported.ReportedCounts.InstanceStatusCounts@6
        projections.ViewerReported.ReportedCounts.NodeStatusCounts@7
        reported.NodeReportedStatus@8
    }
}

/// The descriptor at a list path counts its elements. A deployment's
/// versions use tag 2 and its instances use tag 3. A version leaf adds
/// the version number to the list path.
type ListDescriptor {
    count@1: u64
}
