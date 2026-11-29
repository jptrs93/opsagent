import "core"
import "materialised_projection_tree"

// What the primary sends one node. The node takes its instances, its live
// deployments and its network map from the tree.
type NodeProjection mat {
    reserve @2, @3, @5
    seq@1: i64
    acme@4: ?NodeAcmeState
    tree@6: ?ProjectionFrame
}

// One node's pruned projection tree at seq.
type ProjectionFrame {
    seq@1: i64
    // the projection root
    root@2: [32]u8
    // a snapshot holds everything under each path of the node's scope
    snapshot@3: bool
    // every level between the root and the paths of the node's scope
    tree@4: materialised_projection_tree.NodeProjectionTree
    // in an update: what the commit changed under those paths
    changes@5: []type ProjectionChange {
        path@1: []u64
        // nothing is at the path any more
        removed@2: bool
        // the content at the path, a branch or a leaf of the tree
        node@3: ?[]u8
    }
    // in a snapshot: the newest status time the primary holds for each instance
    status_watermarks@6: []type ProjectionWatermark {
        instance_id@1: core.ScheduledInstance.id
        updated_at@2: i64
    }
}

type NodeAcmeState {
    cert_bindings@1: []type AcmeCertBinding {
        hostname@1: string
        secret@2: core.SecretRef
    }
    challenges@2: []type AcmeHttpChallenge {
        hostname@1: string
        token@2: string
        key_authorization@3: string
    }
}
