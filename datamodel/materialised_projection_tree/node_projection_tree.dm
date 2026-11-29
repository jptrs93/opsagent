import "core"

// One tree for a cluster. A node receives it pruned to the paths it takes.
//
// - Every level is listed. A type named ...Branch holds further levels. A type
//   named ...Leaf holds one value that is hashed whole.
// - Every branch and leaf carries hash@2, and its content starts at @4. One
//   that is an element of an array has its key at @1. The root and RulesBranch
//   keep the tags of their named children and place the hash beside them.
// - A hash covers content alone. The tree holds no sequence number.
// - An array of branches or leaves is ordered by key. No level is a map. An
//   array of plain values is content of one leaf.
// - A path is a list of integers. Each is the tag of a field whose type is a
//   branch or a leaf, or the key of an element.
//       [3, 12, 4, 88]       node_exclusive, node 12, assigned, instance 88
//       [4, 4, 3, 12]        peers, by_space, space 3, node 12
//       [5, 3, 32, 4, 90]    routes, space 3, deployment 32, placements, instance 90
//       [7, 2, 3]            rules, by_dest, space 3

type NodeProjectionTree mat {
    // the projection root
    hash@1: [32]u8
    cluster@2: type ClusterLeaf {
        hash@2: [32]u8
        cluster@4: type Cluster {
            ula_prefix@1: [6]u8
        }
    }
    node_exclusive@3: type NodeExclusiveBranch {
        hash@2: [32]u8
        nodes@4: []type NodeBranch {
            node_id@1: core.Node.id
            hash@2: [32]u8
            assigned@4: type AssignedBranch {
                hash@2: [32]u8
                assignments@4: []type AssignmentLeaf {
                    instance_id@1: core.ScheduledInstance.id
                    hash@2: [32]u8
                    assignment@4: type Assignment {
                        instance@1: core.ScheduledInstance
                        config@2: core.Deployment
                    }
                }
            }
            live@5: type LiveLeaf {
                hash@2: [32]u8
                deployment_ids@4: []core.Deployment.id
            }
            scope@6: type ScopeLeaf {
                hash@2: [32]u8
                // every path the node takes, in path order, with no path under another
                paths@4: []type Path {
                    elements@1: []u64
                }
            }
            // the node's own entry, with what only the node reads
            self@7: type SelfLeaf {
                hash@2: [32]u8
                peer_node@4: PeersBranch.SpacePeersBranch.PeerNodeLeaf.PeerNode
                ingress_publish@5: []type IngressPublish {
                    address@1: ?(core.IPv4Address@1 | core.IPv6Address@2)
                    port@2: u32 [max = 65535, min = 1]
                }
            }
        }
    }
    peers@4: type PeersBranch {
        hash@2: [32]u8
        // the nodes that host a placement in the space
        by_space@4: []type SpacePeersBranch {
            space_id@1: core.Space.id
            hash@2: [32]u8
            nodes@4: []type PeerNodeLeaf {
                node_id@1: core.Node.id
                hash@2: [32]u8
                peer_node@4: type PeerNode {
                    underlay_address@1: ?(core.IPv4Address@1 | core.IPv6Address@2)
                    wg_public_key@2: string
                    wg_listen_port@3: u32 [max = 65535, min = 1]
                }
            }
        }
        // the hosts and the publishers of a deployment whose ingress another node publishes
        by_ingress@5: []type IngressPeersBranch {
            deployment_id@1: core.Deployment.id
            hash@2: [32]u8
            nodes@4: []PeersBranch.SpacePeersBranch.PeerNodeLeaf
        }
    }
    routes@5: type RoutesBranch {
        hash@2: [32]u8
        spaces@4: []type SpaceRoutesBranch {
            space_id@1: core.Space.id
            hash@2: [32]u8
            deployments@4: []type DeploymentRoutesBranch {
                deployment_id@1: core.Deployment.id
                hash@2: [32]u8
                placements@4: type PlacementsBranch {
                    hash@2: [32]u8
                    instances@4: []type PlacementLeaf {
                        instance_id@1: core.ScheduledInstance.id
                        hash@2: [32]u8
                        // the /120 of one placement
                        placement@4: type Placement {
                            hosting_node_id@1: core.Node.id
                            ordinal@2: u32
                        }
                    }
                }
                serving@5: type ServingBranch {
                    hash@2: [32]u8
                    ordinals@4: []type ServingOrdinalBranch {
                        ordinal@1: u32
                        hash@2: [32]u8
                        // a node the /100 of the ordinal routes to
                        nodes@4: []type ServingNodeLeaf {
                            node_id@1: core.Node.id
                            hash@2: [32]u8
                        }
                    }
                }
            }
        }
    }
    dns@6: type DnsBranch {
        hash@2: [32]u8
        spaces@4: []type SpaceDnsBranch {
            space_id@1: core.Space.id
            hash@2: [32]u8
            services@4: []type DnsServiceLeaf {
                deployment_id@1: core.Deployment.id
                hash@2: [32]u8
                service@4: type DnsService {
                    name@1: string
                    ordinals@2: []u32
                }
            }
        }
    }
    rules@7: type RulesBranch {
        by_source@1: type RulesSideBranch {
            hash@2: [32]u8
            spaces@4: []type SpaceRulesBranch {
                space_id@1: core.Space.id
                hash@2: [32]u8
                targets@4: []type TargetRulesBranch {
                    // 0 = the whole space
                    deployment_id@1: u64
                    hash@2: [32]u8
                    rules@4: []type RuleLeaf {
                        policy_id@1: core.NetworkPolicy.id
                        hash@2: [32]u8
                        rule@4: type Rule {
                            source@1: type RulePeer {
                                space_id@1: core.Space.id
                                deployment_id@2: ?core.Deployment.id
                            }
                            destination@2: Rule.RulePeer
                            ports@3: []core.NetworkPolicy.NetPortMatch
                        }
                    }
                }
            }
        }
        by_dest@2: RulesBranch.RulesSideBranch
        hash@3: [32]u8
    }
}
