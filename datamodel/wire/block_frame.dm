import "core"
import "reported"
import "state_trees"

// What a viewer is sent: a browser, or the session of an agent.
//
// Built: BlockFrame and EventStreamMsg of api-contract, with the rules in
// docs/engineering/api.md under Global state. CoreStreamFrame, in the file
// beside this one, is what a verifier node is sent and is not built.
//
// A viewer holds a part of both state trees of the state_trees module,
// CoreStateTree and ReportedStateTree. A block frame states that part, or
// the changes of one block to it, with a frame for each tree.
//
// - The part is cut by the scope of the viewer: the paths its grants and
//   the node access policies let it take. The primary computes the scope
//   and sends nothing outside it. No viewer takes a keyslot or a chunk
//   record.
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
type ViewerMessage mat {
    reserve @1, @2, @3
    // nothing but block_seq changed
    heartbeat@4: bool
    // the block the viewer is now at. A message with a block frame states
    // the same number in it
    block_seq@8: i64
    reserve @10
    block@11: ?BlockFrame
    backup_status@5: ?type BackupStatus {
        configured@1: bool
        running@2: bool
        in_sync@3: bool
        local_txid@4: u64
        remote_txid@5: u64
        // epoch ms
        last_successful_sync_at@6: ?i64
        error@7: string
        asset_pending@8: u32
        asset_target_s3@9: bool
        asset_error@10: string
        asset_keep_local@11: bool
        db_size_bytes@12: u64
        wal_size_bytes@13: u64
    }
    // a message for each deployment whose ingress the primary cannot serve
    // as stated, within the deployments the viewer takes
    ingress_diagnostics@6: ?type IngressDiagnosticList {
        items@1: []type IngressDiagnostic {
            deployment_id@1: core.Deployment.id
            message@2: string
        }
    }
    secrets_status@7: ?type SecretsStatus {
        // the master key is loaded
        unlocked@1: bool
        root_key_configured@2: bool
        // no user has rotated the root key the installer printed
        root_key_rotation_due@3: bool
    }
    // derived for the viewer from the node access policies: the spaces each
    // node the viewer takes may run, within the spaces the viewer takes
    node_access@9: ?type NodeAccessList {
        items@1: []type NodeAccess {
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
type BlockFrame mat {
    block_seq@1: i64
    // the leader's clock at the block: the time of its last event, epoch ms
    time@2: i64
    core@3: ?CoreFrame
    reported@4: ?ReportedFrame
}

// The changes to CoreStateTree, applied in order.
//
// CoreFrame and ReportedFrame hold the same fields today. They are types of
// their own, and one may come to hold what the other does not.
type CoreFrame {
    // The number of the last event of the core stream at the block. A
    // frame is cut by the scope of the viewer, so the events a viewer is
    // sent changes of need not be consecutive.
    write_seq@1: u64
    changes@2: []StateChange
}

// The changes to ReportedStateTree, applied in order.
type ReportedFrame {
    // the number of the last event of the reported stream at the block
    write_seq@1: u64
    changes@2: []StateChange
}

// One change to a tree: the leaf now at a path, or the removal of a path.
type StateChange {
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
    leaf@4: ?StateLeaf
    laws {
        a_change_sets_or_removes {
            forbid removed && leaf is present
            forbid !removed && leaf is absent
        }
    }
}

// One leaf as a frame carries it. In a tree the kind of a leaf is a
// function of its path, and a frame states the kind as well.
//
// - An entity of core is in its wrapper, with the metadata of its last
//   write. An entity of reported is the leaf itself.
// - A DeploymentWrapper is one version of a deployment, and a
//   SecretWrapper, a PlainValueWrapper or an AssetWrapper one version of a
//   value.
// - An InstanceStatus or a NodeStatus is one version of the statuses of its
//   instance or its node. A frame carries the latest.
// - Number 28 is the id leaf of an element: a deployment, a secret, a plain
//   value, an asset, the user of a group of sessions, and in the reported
//   tree a space, a deployment, and the instance or the node of a list of
//   statuses. Number 30 is the hostname leaf of an
//   ACME hostname group.
// - A keyslot (9) and a chunk record (25 to 27) are in no scope.
// - Numbers 34 to 41 are the counts of an entity type, one leaf for each
//   type (state_trees/core_state_tree.dm).
// - Number 10 is kept for the root key, which the built trees do not hold.
type StateLeaf {
    value@1: reserve @10, @29
        | state_trees.SystemConfigWrapper@1
        | state_trees.NodeWrapper@2
        | state_trees.NetworkPolicyWrapper@3
        | state_trees.SpaceDomainPolicyWrapper@4
        | state_trees.NodeAccessPolicyWrapper@5
        | state_trees.AuthzGrantTemplateWrapper@6
        | state_trees.AuthzGrantWrapper@7
        | state_trees.NixStoreResetWrapper@8
        | state_trees.SecretKeyslotWrapper@9
        | state_trees.AcmeIssuanceAttemptWrapper@11
        | state_trees.SpaceWrapper@12
        | state_trees.DeploymentWrapper@13
        | state_trees.InstanceWrapper@14
        | state_trees.SecretWrapper@15
        | state_trees.PlainValueWrapper@16
        | state_trees.VaultDirectoryWrapper@17
        | state_trees.AssetWrapper@18
        | state_trees.AssetDirectoryWrapper@19
        | state_trees.UserWrapper@20
        | state_trees.AgentSessionWrapper@21
        | state_trees.UserSessionWrapper@22
        | reported.InstanceStatus@23
        | reported.NodeStatus@24
        | reported.LogChunk@25
        | reported.DeploymentMetricsChunk@26
        | reported.NodeMetricsChunk@27
        | u64@28
        | string@30
        | state_trees.UserInviteWrapper@31
        | state_trees.UserRecoveryWrapper@32
        | ListDescriptor@33
        | state_trees.EntityCounts@34
        | state_trees.DeploymentCounts@35
        | state_trees.InstanceCounts@36
        | state_trees.NodeCounts@37
        | state_trees.ValueCounts@38
        | state_trees.InstanceStatusCounts@39
        | state_trees.NodeStatusCounts@40
        | state_trees.ReconcilingEntityCounts@41
}

// Stands in a frame for a list of a state tree that the frame does not
// carry whole: the number of elements the list holds.
//
// - It has a tag of its own in the element, beside the list: numbers 2 and
//   5 of DeploymentState, for the versions and the instances of a
//   deployment, and number 2 of InstanceStatuses and of NodeStatuses, for
//   the versions of the statuses of an instance and of a node.
// - The list of the deployments of a space has none.
type ListDescriptor {
    count@1: u64
}
