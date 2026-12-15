type NodeAccessPolicy@R23 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    builtin@4: enum NodeAccessBuiltin {
        None@0
        reserve @1
        Default@2
    }
    nodes@5: type NodeSelector@C26 {
        exact_nodes@1: ?[]Node.id
        all_nodes_excluding@2: ?[]Node.id
        laws value {
            one_or_the_other@1 {
                assert exact_nodes is present && all_nodes_excluding is absent || exact_nodes is absent && all_nodes_excluding is present
            }
            exact_nodes_not_empty@2 {
                forbid exact_nodes == []
            }
            max_256_values@3 {
                prose "Neither list holds more than 256 values."
            }
            sorted_unique@4 {
                prose "The list that is present is in ascending order and holds no value twice."
            }
        }
    }
    rule@6: type NodeAccessRule {
        effect@1: type NodeAccessAllow {
        }@1 | type NodeAccessDeny {
        }@2
        selector@2: type NodeAccessSelector@C52 {
            permissions@1: type NodePermissionSelector@C27 {
                exact_permissions@1: ?[]enum NodePermission {
                    reserve @0
                    RunDeployments@1
                }
                all_permissions_excluding@2: ?[]NodePermission
                laws value {
                    one_or_the_other@1 {
                        assert exact_permissions is present && all_permissions_excluding is absent || exact_permissions is absent && all_permissions_excluding is present
                    }
                    exact_permissions_not_empty@2 {
                        forbid exact_permissions == []
                    }
                    max_256_values@3 {
                        prose "Neither list holds more than 256 values."
                    }
                    sorted_unique@4 {
                        prose "The list that is present is in ascending order and holds no value twice."
                    }
                }
            }
            spaces@2: AuthzSpaceSelector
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
