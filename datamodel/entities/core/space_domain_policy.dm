type SpaceDomainPolicy@R21 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    rule@4: type SpaceDomainRule {
        effect@1: enum SpaceDomainEffect { Allow@1 | Deny@2 }
        selector@2: type SpaceDomainSelector@C35 {
            spaces@1: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 }
            domains@2: oneof {
                type ExactDomains@C53 {
                    domains@1: []DomainPattern
                    laws value {
                        not_empty@1 {
                            assert domains.len() >= 1
                        }
                        max_256_values@2 {
                            assert domains.len() <= 256
                        }
                        sorted_unique@3 {
                            prose "domains is in ascending order and holds no value twice."
                        }
                    }
                }@1
                type AllDomains@C54 {
                    /// Every domain but these.
                    excluding@1: []DomainPattern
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
    laws entity {
        domain_policy_name@1 {
            unique (name)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a SpaceDomainPolicy requires space_domain_policy.view. Creating one requires space_domain_policy.manage. Updating or deleting one requires both."
        }
    }
}
