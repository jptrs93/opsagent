import "entities/core"

/// One tree for a cluster. A node receives the content under the paths it
/// takes, and nothing of the rest.
///
/// - The tree is a mechanism for distributing state to a node that sees a
/// part. The node that distributes builds it from core state: the leader,
/// or a distributor. It is a local concern of that node, which can rebuild
/// it and keep a copy on disk.
/// - The tree has no hashes and no root, and it is not under the seal of a
/// block. Only Projection workers receive the derived leaves.
/// An Entities worker derives leaves locally from Core and scoped full
/// records at the same head under the selected verification policy.
/// The control sequence travels in core or alongside the projection.
/// - Select remote leaves from both ends of each effective path using
/// the pinned instance declaration and live inbound permissions. Include
/// standby and draining placements while needed. A shared peer cannot
/// widen the allowed paths of another instance on the same host.
/// - The paths a node takes are held by the node that distributes. They are
/// not in the tree.
/// - The definition states the nesting and where a leaf is. A field marked
/// leaf is sent and replaced whole. Every other level is a branch.
/// - The elements of a list are held in the order of their id, which is the
/// first field of the element. The code holds the id beside the element, and
/// the bytes of a leaf do not repeat it. A list of plain values is content
/// of one leaf.
/// - The tree holds no sequence number.
/// - A path is a list of integers: the tag of each field and the id of each
/// element on the way. The tag of a list that is the only content of its
/// element is left out. The tags are those of the built paths.
/// [2, 12, 2, 88]       node_exclusive, node 12, assigned, instance 88
/// [2, 12, 7, 15]       node_exclusive, node 12, ingress 15
/// [3, 1, 3, 12]        peers, by_space, space 3, node 12
/// [4, 3, 32, 2, 90]    routes, space 3, deployment 32, placements, instance 90
/// [6, 2, 3]            rules, by_dest, space 3
type PeerNode {
    underlay_address@1: ?oneof { core.IPv4Address@1 | core.IPv6Address@2 }
    wg_public_key@2: [32]u8
    wg_listen_port@3: core.Port
}

type Peer@C6 {
    node_id@1: core.Node.id
    peer_node@2: PeerNode
}

type Rule {
    source@1: type RulePeer@C7 {
        space_id@1: core.Space.id
        deployment_id@2: ?core.Deployment.id
    }
    destination@2: RulePeer
    ports@3: []core.NetworkPolicy.NetPortMatch
}

type NodeProjectionTree@M {
    cluster@1: leaf type ClusterULA {
        ula_prefix@1: [6]u8
    }
    node_exclusive@2: []type NodeExclusive@C8 {
        node_id@1: leaf core.Node.id
        assigned@2: []leaf type Assignment@C9 {
            instance_id@1: core.Instance.id
            instance@2: core.Instance
            config@3: core.Deployment
        }
        live@3: leaf []type LiveDeployment@C10 {
            deployment_id@1: core.Deployment.id
            volume_id@2: u64
        }
        /// the node's own entry, with what only the node reads
        self@4: leaf type SelfNode {
            peer_node@1: PeerNode
            ingress_publish@2: []type IngressPublish {
                address@1: ?oneof { core.IPv4Address@1 | core.IPv6Address@2 }
                port@2: core.Port
            }
        }
        /// Built on 2026-12-07. The node's own entity and the version the
        /// state holds it at: the report of the node is a write of the node
        /// at the next version. Only this node sees its last key material
        /// report here. Peer paths carry network fields alone.
        entity@5: leaf type NodeEntityLeaf {
            node@1: core.Node
            version@2: u32
        }
        /// Only the profile referenced by the node, at its current version.
        profile@6: leaf type NodeProfileLeaf {
            profile@1: core.NodeProfile
            version@2: u64
        }
        /// Current publications for this worker, keyed by Ingress.id.
        /// A route edit or withdrawal changes this leaf independently
        /// of any assigned instance or pinned deployment version.
        ingress@7: []leaf type NodeIngress {
            ingress@1: core.Ingress
            version@2: u32
        }
        /// Supply the pinned source and current availability for each
        /// assignment. Omit current_credential when unavailable or anonymous.
        /// The credential itself travels only by release.
        inputs@8: []leaf type AssignedSource {
            instance_id@1: core.Instance.id
            definition@2: core.Source
            version@3: core.PositiveU32
            available@4: bool
            current_credential@5: ?core.SecretRef
        }
    }
    peers@3: type Peers {
        by_space@1: []type SpacePeers@C11 {
            space_id@1: leaf core.Space.id
            nodes@2: []leaf Peer
        }
        /// the hosts and the publishers of a deployment whose ingress another node publishes
        by_ingress@2: []type IngressPeers@C12 {
            deployment_id@1: leaf core.Deployment.id
            nodes@2: []leaf Peer
        }
    }
    routes@4: []type SpaceRoutes@C13 {
        space_id@1: leaf core.Space.id
        deployments@2: []type DeploymentRoutes@C14 {
            deployment_id@1: leaf core.Deployment.id
            placements@2: []leaf type Placement@C15 {
                instance_id@1: core.Instance.id
                hosting_node_id@2: core.Node.id
                ordinal@3: u32
                deployment_version@4: core.PositiveU32
                state@5: core.Instance.InstanceTarget
                /// An authorised subset of destinations for this source
                /// instance. A remote placement discloses only paths
                /// relevant to the receiving worker.
                destinations@6: []type PermittedDestination {
                    space_id@1: core.Space.id
                    deployment_id@2: core.Deployment.id
                    ports@3: []core.NetworkPolicy.NetPortMatch
                }
            }
            serving@3: []type ServingOrdinal {
                ordinal@1: leaf u32
                nodes@2: []leaf type ServingNode@C16 {
                    node_id@1: core.Node.id
                }
            }
        }
    }
    dns@5: []type SpaceDns@C17 {
        space_id@1: leaf core.Space.id
        services@2: []leaf type DnsService@C18 {
            deployment_id@1: core.Deployment.id
            name@2: core.DeploymentName
            ordinals@3: []u32
        }
    }
    rules@6: type Rules {
        by_source@1: []type SpaceRules@C19 {
            space_id@1: leaf core.Space.id
            targets@2: []type TargetRules {
                /// 0 = the whole space
                deployment_id@1: leaf u64
                rules@2: []leaf type PolicyRule@C20 {
                    policy_id@1: core.NetworkPolicy.id
                    rule@2: Rule
                }
            }
        }
        by_dest@2: []SpaceRules
    }
    /// Built on 2026-12-01. A node takes the group of every hostname it
    /// publishes. The path element of a group is the first 8 bytes of the
    /// SHA-256 of its hostname, chosen while building. The hostname leaf is
    /// not written: an attempt carries its hostname.
    ///
    /// Since 2026-12-06 an attempt is held with the version the state holds
    /// it at: a report of the node is a write of the attempt at the next
    /// version. Element 2 held the attempt alone, up to v0.0.643.
    acme@7: []type AcmeHostname {
        hostname@1: leaf string
        attempts@2: []leaf type NodeAcmeAttempt {
            attempt@1: core.AcmeIssuanceAttempt
            version@2: u32
        }
    }
}
