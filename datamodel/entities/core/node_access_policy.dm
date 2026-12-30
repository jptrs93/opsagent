/// A space may run deployments on a worker when at least one enabled
/// policy allows it and no enabled policy denies it. Placement checks
/// and viewer projections apply the same rule.
type NodeAccessPolicy@R22 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    builtin@4: enum NodeAccessBuiltin { Default@1 | None@2 }
    nodes@5: oneof {
        type ExactNodes@C49 {
            nodes@1: []Node.id
            laws value {
                not_empty@1 {
                    assert nodes.len() >= 1
                }
                max_256_values@2 {
                    assert nodes.len() <= 256
                }
                sorted_unique@3 {
                    prose "nodes is in ascending order and holds no value twice."
                }
            }
        }@1
        type AllNodes@C50 {
            /// Every node, those enrolled later too, but these.
            excluding@1: []Node.id
            laws value {
                max_256_values@1 {
                    assert excluding.len() <= 256
                }
                sorted_unique@2 {
                    prose "excluding is in ascending order and holds no value twice."
                }
            }
        }@2
    }
    rule@6: type NodeAccessRule {
        effect@1: enum NodeAccessEffect { Allow@1 | Deny@2 }
        selector@2: type NodeAccessSelector@C34 {
            permissions@1: oneof {
                type ExactNodePermissions@C51 {
                    permissions@1: []enum NodePermission {
                        RunDeployments@1
                        UseHostMounts@2
                        UseHostNetwork@3
                        UsePrivilegedPorts@4
                    }
                    laws value {
                        not_empty@1 {
                            assert permissions.len() >= 1
                        }
                        sorted_unique@2 {
                            prose "permissions is in ascending order and holds no value twice."
                        }
                    }
                }@1
                type AllNodePermissions@C52 {
                    /// Every permission, those added later too, but these.
                    excluding@1: []ExactNodePermissions.NodePermission
                    laws value {
                        sorted_unique@1 {
                            prose "excluding is in ascending order and holds no value twice."
                        }
                    }
                }@2
            }
            spaces@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 }
            laws value {
                spaces_max_256_values@1 {
                    prose "The list of spaces holds no more than 256 values."
                }
                spaces_sorted_unique@2 {
                    prose "The list of spaces is in ascending order and holds no value twice."
                }
            }
        }
    }
    laws instance {
        builtin_reserved@1 on create {
            prose "Outside genesis, a new NodeAccessPolicy has builtin set to None."
        }
        initial_placement@6 on create {
            prose "The Default policy created at genesis allows only RunDeployments on all workers for all spaces. Additional capabilities require an explicit infrastructure policy."
        }
        builtin_read_only@2 on update {
            forbid before.builtin != None && (before.name != after.name || before.nodes != after.nodes || before.rule != after.rule)
        }
        builtin_undeletable@3 on delete {
            forbid before.builtin != None
        }
        fixed_after_creation@4 on update {
            immutable (builtin)
        }
    }
    laws entity {
        node_access_policy_name@5 {
            unique (name)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NodeAccessPolicy requires node_access_policy.view. Creating one requires node_access_policy.manage. Updating or deleting one requires both."
        }
    }
}
