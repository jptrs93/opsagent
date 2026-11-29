import "core"
import "materialised_projection_tree"

// Shapes that are planned to be removed.
//
// ClusterNetMap is the network map a node assembles from its pruned projection
// tree and keeps on its own disk. The primary no longer sends it. The node's
// kernel topology, its policy rules and the netproxy's NetState are read from
// it today. It goes when those read the tree.

type ClusterNetMap mat {
    target_node_id@1: core.Node.id
    ula_prefix@2: [6]u8
    nodes@3: []type ClusterNetMapNode {
        node_id@1: core.Node.id
        underlay_address@2: ?(core.IPv4Address@1 | core.IPv6Address@2)
        wg_public_key@3: string
        wg_listen_port@4: u32 [max = 65535, min = 1]
        ingress_publish@5: []materialised_projection_tree.NodeProjectionTree.NodeExclusiveBranch.NodeBranch.SelfLeaf.IngressPublish
    }
    routes@4: []type ClusterNetMapRoute {
        logical_prefix@1: core.IPv6Prefix
        hosting_node_id@2: core.Node.id
    }
    // the seq of the frame the map was assembled from
    node_changed_seq@5: i64
    policy_rules@6: []materialised_projection_tree.NodeProjectionTree.RulesBranch.RulesSideBranch.SpaceRulesBranch.TargetRulesBranch.RuleLeaf.Rule
    dns_services@7: []type ClusterNetMapService {
        name@1: string
        space_id@2: core.Space.id
        deployment_id@3: core.Deployment.id
        ordinals@4: []u32
    }
    laws {
        one_host_per_prefix {
            assert all r in routes : (count o in routes where o.logical_prefix == r.logical_prefix) == 1
        }
    }
}
