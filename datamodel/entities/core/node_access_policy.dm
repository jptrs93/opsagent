type NodeAccessPolicy@R23 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    builtin@4: enum NodeAccessBuiltin {
        reserve @1
        None@0
        Default@2
    }
    nodes@5: oneof {
        type ExactNodes@C70 {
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
        type AllNodes@C71 {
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
        selector@2: type NodeAccessSelector@C52 {
            permissions@1: oneof {
                type ExactNodePermissions@C72 {
                    permissions@1: []enum NodePermission {
                        reserve @0
                        RunDeployments@1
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
                type AllNodePermissions@C73 {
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
        builtin_read_only@3 on update {
            forbid before.builtin != None && (before.name != after.name || before.nodes != after.nodes || before.rule != after.rule)
        }
        builtin_undeletable@4 on delete {
            forbid before.builtin != None
        }
        fixed_after_creation@5 on update {
            immutable (builtin)
        }
    }
    laws entity {
        node_access_policy_name@2 {
            unique (name)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NodeAccessPolicy requires node_access_policy.view. Creating one requires node_access_policy.manage. Updating or deleting one requires both."
        }
    }
}
