type SpaceDomainPolicy@R22 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    rule@4: type SpaceDomainRule {
        effect@1: type SpaceDomainAllow {
        }@1 | type SpaceDomainDeny {
        }@2
        selector@2: type SpaceDomainSelector@C53 {
            spaces@1: AuthzSpaceSelector
            domains@2: type DomainSelector@C31 {
                exact_domains@1: ?[]DomainPattern
                all_domains_excluding@2: ?[]DomainPattern
                laws value {
                    one_or_the_other@1 {
                        assert exact_domains is present && all_domains_excluding is absent || exact_domains is absent && all_domains_excluding is present
                    }
                    exact_domains_not_empty@2 {
                        forbid exact_domains == []
                    }
                    max_256_values@3 {
                        prose "Neither list holds more than 256 values."
                    }
                    sorted_unique@4 {
                        prose "The list that is present is in ascending order and holds no value twice."
                    }
                }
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
