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
    laws global {
        peers_in_different_spaces@1 {
            prose "The space of the source is not the space of the destination, where the space of a deployment peer is the space of its deployment."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NetworkPolicy requires network_policy.view. Creating one requires network_policy.manage. Updating or deleting one requires both."
        }
    }
}
