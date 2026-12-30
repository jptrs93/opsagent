type NetworkPolicy@R7 {
    id@1: u64 [key]
    action@2: enum NetworkPolicyAction { Allow@1 }
    source@3: type NetworkPolicyPeer {
        target@1: oneof {
            type SpacePeer@C14 {
                space_id@1: Space.id
            }@1
            type DeploymentPeer@C15 {
                deployment_id@1: Deployment.id
            }@2
        }
    }
    destination@4: NetworkPolicy.NetworkPolicyPeer
    ports@5: []type NetPortMatch {
        protocol@1: enum NetProtocol { Tcp@1 | Udp@2 }
        range@2: type PortRange@C16 {
            start@1: Port
            end@2: Port
            laws value {
                ordered@1 {
                    assert start <= end
                }
            }
        }
    }
    space_id@6: Space.id
    laws instance {
        destination_scope@2 on update {
            immutable (space_id)
        }
    }
    laws global {
        local_destination@3 {
            prose "The destination is the owning space or a deployment in it. The source is external. An absent or deleted source matches nothing. A policy never changes the source declaration."
        }
        connectivity@4 {
            prose "The current union of matching policies permits only declared paths. Empty ports covers all ports. Withdrawing the last match removes permission for new connections on every pinned version. No source mutation is required."
        }
        peers_in_different_spaces@1 {
            prose "For a live source the space of the source differs from the space of the destination, where the space of a deployment peer is the space of its deployment."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NetworkPolicy requires network_policy.view. Creating one requires network_policy.manage. Updating or deleting one requires both. All checks use the destination space."
        }
    }
}
