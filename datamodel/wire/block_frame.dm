import "entities/core"
import "entities/reported"
import "materialised"

// What a viewer is sent: a browser, or the session of an agent.
//
// Built: BlockFrame and EventStreamMsg of api-contract, with the rules in
// docs/engineering/api.md under Global state. CoreStreamFrame, in the file
// beside this one, is what a verifier node is sent and is not built.
//
// A viewer holds a part of both state trees of the materialised module,
// CoreStateTree and ReportedStateTree. A block frame states that part, or
// the changes of one block to it, with a frame for each tree.
//
// - The part is cut by the scope of the viewer: the paths its grants and
//   the node access policies let it take. The primary computes the scope
//   and sends nothing outside it. No viewer takes a keyslot, a root key or
//   a chunk record.
// - The part holds the view state of a list and not the list. Where a tree
//   holds more of a list than its view state, a descriptor states how many
//   elements the list holds.
// - A leaf is cleared of what no viewer receives: the sealed value of a
//   secret, the credentials of a user, and the hash of a token.
// - A frame holds no hash and no signature, and a viewer checks nothing in
//   it.
// - The receipt of a write is a BlockFrame with a core frame alone: the
//   leaves the core tree holds for what the write touched, cut by the scope
//   of the writer, at the block they were read at.

// One message of the stream of a viewer.
//
// - A connection opens with the sidecars and then the first block frame,
//   which holds the whole part of the viewer.
// - A later message carries the block frame of a block that changes the
//   part of the viewer, or one or more sidecars, or it is a heartbeat.
// - A sidecar is a value that is no part of a state tree. It is sent whole,
//   replaces the one the viewer held, and has no block of its own.
type ViewerMessage@M {
    reserve @1, @2, @3
    // nothing but block_seq changed
    heartbeat@4: bool
    // the block the viewer is now at. A message with a block frame states
    // the same number in it
    block_seq@8: i64
    reserve @10
    block@11: ?BlockFrame
    // the backup of the write log to the bucket, as the replicator of the
    // leader states it, with the placement of the asset content. Sent to a
    // viewer who may view the cluster
    backup_status@5: ?type BackupStatus {
        reserve @4, @5, @13
        // the Backup settings enable the backup
        configured@1: bool
        running@2: bool
        // the bucket holds every block of the log
        in_sync@3: bool
        // the last time an upload left the bucket with every block the log
        // held, epoch ms
        last_sync_at@6: ?i64
        error@7: string
        asset_pending@8: u32
        asset_target_s3@9: bool
        asset_error@10: string
        asset_keep_local@11: bool
        // the database file with its write-ahead log
        db_size_bytes@12: u64
        // the last block of the log
        local_block_seq@14: i64
        // the last block the bucket holds from block 1 with no gap
        remote_block_seq@15: i64
        // the storage format of the log, which names the directory of the
        // bucket the replicator writes
        format@16: u32
        // the directories of other formats the bucket holds
        other_formats@17: []u32
        // the files of the directory
        files@18: u32
        // epoch ms
        last_compaction_at@19: ?i64
    }
    // a message for each deployment whose ingress the primary cannot serve
    // as stated, within the deployments the viewer takes
    ingress_diagnostics@6: ?type IngressDiagnosticList {
        items@1: []type IngressDiagnostic@C1 {
            deployment_id@1: core.Deployment.id
            message@2: string
        }
    }
    secrets_status@7: ?type SecretsStatus {
        // the master key is loaded
        unlocked@1: bool
        // a root key that is not revoked exists
        root_key_configured@2: bool
        // no user authored the root key that is not revoked
        root_key_rotation_due@3: bool
    }
    // derived for the viewer from the node access policies: the spaces each
    // node the viewer takes may run, within the spaces the viewer takes
    node_access@9: ?type NodeAccessList {
        items@1: []type NodeAccess@C2 {
            node_id@1: core.Node.id
            run_deployment_spaces@2: []core.Space.id
        }
    }
}

// The part of a viewer at a block, or the changes of one block to it: a
// frame for each tree.
//
// - The first block frame of a connection holds both frames, each with
//   every leaf of the part in its tree. The viewer drops what it held. No
//   field says that a block frame is the first: its place in the connection
//   does.
// - Every later block frame holds the changes of one block within the
//   scope, with a frame for each tree the block changed for the viewer. A
//   block that changes nothing the viewer takes sends no block frame.
// - A block that changes the scope is sent as what it does to the part: a
//   removal for each path the viewer no longer takes, and the leaves under
//   each path it gained. The whole part is not sent again.
// - No change of one tree depends on a change of the other.
type BlockFrame@M {
    reserve @1, @2
    // the block the frame is at: its number, its epoch, its time and its
    // seal, which states the number of the last event of each stream
    block@6: materialised.State.BlockMeta
    core@3: ?CoreFrame
    reported@4: ?ReportedFrame
    // The size of the write log at the block: the bytes of every block up
    // to it, each as a record of a file of blocks, uncompressed. Stated
    // for a cluster admin, and 0 for any other viewer and in the receipt
    // of a write.
    log_size_bytes@5: u64
}

// The changes to CoreStateTree, applied in order.
//
// CoreFrame and ReportedFrame hold the same fields, and each carries the
// changes of its own tree: a change of one cannot hold a leaf of the other.
type CoreFrame {
    reserve @1
    changes@2: []CoreStateChange
}

// The changes to ReportedStateTree, applied in order.
type ReportedFrame {
    reserve @1
    changes@2: []ReportedStateChange
}

// One change to the core tree: the leaf now at a path, or the removal of a
// path. ReportedStateChange is the same for the reported tree.
type CoreStateChange@C3 {
    reserve @1
    // The tag of each field and the id of each element on the way from the
    // top type of the tree to the leaf. The element of a list of versions
    // is the version. An ACME hostname group is keyed by the first 53 bits
    // of the SHA-256 of its hostname. Every element is below 2^53.
    path@2: []u64
    // the path is gone, with everything under it
    removed@3: bool
    // the leaf at the path, absent in a removal. A JSON response carries
    // entity_type, entity_id and version beside it
    leaf@4: ?CoreStateLeaf
    laws value {
        a_change_sets_or_removes@1 {
            forbid removed && leaf is present
            forbid !removed && leaf is absent
        }
    }
}

// One change to the reported tree: the leaf now at a path, or the removal
// of a path.
type ReportedStateChange@C5 {
    reserve @1
    // The tag of each field and the id of each element on the way from the
    // top type of the tree to the leaf. The element of a list of versions
    // is the version. Every element is below 2^53.
    path@2: []u64
    // the path is gone, with everything under it
    removed@3: bool
    // the leaf at the path, absent in a removal. A JSON response carries
    // entity_type, entity_id and version beside it
    leaf@4: ?ReportedStateLeaf
    laws value {
        a_change_sets_or_removes@1 {
            forbid removed && leaf is present
            forbid !removed && leaf is absent
        }
    }
}

// One leaf of the core tree as a frame carries it. In a tree the kind of a
// leaf is a function of its path, and a frame states the kind as well.
//
// - The numbers are one numbering with ReportedStateLeaf: a number is one
//   kind of leaf, whichever tree it is in. Numbers 23 to 27, 39 and 40 are
//   leaves of the reported tree alone and are not used here.
// - An entity is in its wrapper, with the metadata of its last write.
// - An OptionalDeploymentWrapper is one version of a deployment, and a
//   SecretWrapper, a PlainValueWrapper or an AssetWrapper one version of a
//   value.
// - Number 28 is the id leaf of an element: a deployment, a secret, a plain
//   value, an asset, and the user of a group of sessions. Number 30 is the
//   hostname leaf of an ACME hostname group.
// - A keyslot (9) and a root key (10) are in no scope.
// - Numbers 34 to 38 and 41 are the counts of an entity type, one leaf for
//   each type (materialised/core_state_tree.dm).
type CoreStateLeaf {
    value@1: reserve @29
        | materialised.Wrapper<core.SystemConfig>@1
        | materialised.Wrapper<core.Node>@2
        | materialised.Wrapper<core.NetworkPolicy>@3
        | materialised.Wrapper<core.SpaceDomainPolicy>@4
        | materialised.Wrapper<core.NodeAccessPolicy>@5
        | materialised.Wrapper<core.AuthzGrantTemplate>@6
        | materialised.Wrapper<core.AuthzGrant>@7
        | materialised.Wrapper<core.NixStoreReset>@8
        | materialised.Wrapper<core.SecretKeyslot>@9
        | materialised.Wrapper<core.RootKey>@10
        | materialised.Wrapper<core.AcmeIssuanceAttempt>@11
        | materialised.Wrapper<core.Space>@12
        | materialised.Wrapper<?core.Deployment>@13
        | materialised.Wrapper<core.Instance>@14
        | materialised.Wrapper<core.Secret>@15
        | materialised.Wrapper<core.PlainValue>@16
        | materialised.Wrapper<core.VaultDirectory>@17
        | materialised.Wrapper<core.Asset>@18
        | materialised.Wrapper<core.AssetDirectory>@19
        | materialised.Wrapper<core.User>@20
        | materialised.Wrapper<core.AgentSession>@21
        | materialised.Wrapper<core.UserSession>@22
        | u64@28
        | string@30
        | materialised.Wrapper<core.UserInvite>@31
        | materialised.Wrapper<core.UserRecovery>@32
        | ListDescriptor@33
        | materialised.CoreStateTree.CoreCounts.CoreEntityCounts@34
        | materialised.CoreStateTree.CoreCounts.DeploymentCounts@35
        | materialised.CoreStateTree.CoreCounts.InstanceCounts@36
        | materialised.CoreStateTree.CoreCounts.NodeCounts@37
        | materialised.CoreStateTree.CoreCounts.ValueCounts@38
        | materialised.CoreStateTree.CoreCounts.ReconcilingEntityCounts@41
        | materialised.Wrapper<core.NodeInvite>@42
        | materialised.Wrapper<core.NodeProfile>@43
        | materialised.Wrapper<core.ServiceAccount>@45
        | materialised.Wrapper<core.InstanceSession>@46
        | materialised.Wrapper<core.AgentSessionInvite>@47
}

// One leaf of the reported tree as a frame carries it. The numbers are
// those of CoreStateLeaf, and numbers this type does not list are leaves of
// the core tree alone.
//
// - An entity is the leaf itself, with no wrapper.
// - An InstanceStatus, a NodeObservedStatus or a NodeReportedStatus is one
//   version of the statuses of its instance or its node. A frame carries
//   the latest.
// - Number 28 is the id leaf of an element: a space, a deployment, and the
//   instance or the node of a list of statuses.
// - A chunk record (25 to 27) is in no scope.
// - Numbers 34, 39 and 40 are the counts of an entity type, one leaf for
//   each type (materialised/reported_state_tree.dm).
type ReportedStateLeaf {
    value@1: reported.InstanceStatus@23
        | reported.NodeObservedStatus@24
        | reported.LogChunk@25
        | reported.DeploymentMetricsChunk@26
        | reported.NodeMetricsChunk@27
        | u64@28
        | ListDescriptor@33
        | materialised.ReportedStateTree.ReportedCounts.ReportedEntityCounts@34
        | materialised.ReportedStateTree.ReportedCounts.InstanceStatusCounts@39
        | materialised.ReportedStateTree.ReportedCounts.NodeStatusCounts@40
        | reported.NodeReportedStatus@44
}

// Stands in a frame for a list of a state tree that the frame does not
// carry whole: the number of elements the list holds.
//
// - It has a tag of its own in the element, beside the list: numbers 2 and
//   5 of DeploymentState, for the versions and the instances of a
//   deployment, and number 2 of InstanceStatuses, of NodeObservedStatuses
//   and of NodeReportedStatuses, for the versions of the statuses of an
//   instance and of a node.
// - The list of the deployments of a space has none.
type ListDescriptor {
    count@1: u64
}
