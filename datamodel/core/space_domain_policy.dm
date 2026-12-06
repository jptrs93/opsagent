type SpaceDomainPolicy@R22 {
    id@1: u64 [key]
    name@2: Name
    disabled@3: bool
    rule@4: type SpaceDomainRule {
        effect@1: type SpaceDomainAllow {
        }@1 | type SpaceDomainDeny {
        }@2
        selector@2: type SpaceDomainSelector {
            spaces@1: AuthzSpaceSelector
            domains@2: type DomainSelector@C31 {
                exact_domains@1: ?[]string
                all_domains_excluding@2: ?[]string
                laws value {
                    one_or_the_other@1 {
                        assert exact_domains is present && all_domains_excluding is absent || exact_domains is absent && all_domains_excluding is present
                    }
                    exact_domains_not_empty@2 {
                        forbid exact_domains == []
                    }
                }
            }
        }
    }
    laws entity {
        domain_policy_name@1 {
            unique (name)
        }
    }
}
