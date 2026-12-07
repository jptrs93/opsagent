// The rule and selector types that a grant, a grant template and the
// policies share.

type AuthzRule@C3 {
    effect@1: AuthzAllow@1 | AuthzDeny@2
    selector@2: AuthzSelector
    laws value {
        cannot_deny_access@1 {
            forbid effect is AuthzDeny && (selector.entity_types.all_entity_types_excluding is present && !(AuthzEntityKind.Access in selector.entity_types.all_entity_types_excluding ?? []) || AuthzEntityKind.Access in selector.entity_types.exact_entity_types ?? [])
        }
    }
}

type AuthzTemplateRule@C4 {
    effect@1: AuthzAllow@1 | AuthzDeny@2
    selector@2: AuthzTemplateSelector
    laws value {
        cannot_deny_access@1 {
            forbid effect is AuthzDeny && selector.entity_types is AuthzEntityTypeSelector s && (s.all_entity_types_excluding is present && !(AuthzEntityKind.Access in s.all_entity_types_excluding ?? []) || AuthzEntityKind.Access in s.exact_entity_types ?? [])
        }
    }
}

type AuthzAllow {
    delegation_allowed@1: bool
}

type AuthzDeny {
    delegated_only@1: bool
}

type AuthzSelector {
    permissions@1: AuthzPermissionSelector
    spaces@2: AuthzSpaceSelector
    entity_types@3: AuthzEntityTypeSelector
    entity_refs@4: AuthzEntityRefSelector
}

type AuthzTemplateSelector {
    permissions@1: AuthzArgument@1 | AuthzPermissionSelector@2
    spaces@2: AuthzArgument@1 | AuthzSpaceSelector@2
    entity_types@3: AuthzArgument@1 | AuthzEntityTypeSelector@2
    entity_refs@4: AuthzArgument@1 | AuthzEntityRefSelector@2
}

type AuthzArgument {
    argument_id@1: PositiveU32
}

type AuthzPermissionSelector@C5 {
    exact_verbs@1: ?[]AuthzVerb
    all_verbs_excluding@2: ?[]AuthzVerb
    laws value {
        one_or_the_other@1 {
            assert exact_verbs is present && all_verbs_excluding is absent || exact_verbs is absent && all_verbs_excluding is present
        }
        exact_verbs_not_empty@2 {
            forbid exact_verbs == []
        }
    }
}

type AuthzSpaceSelector@C6 {
    exact_spaces@1: ?[]Space.id
    all_spaces_excluding@2: ?[]Space.id
    laws value {
        one_or_the_other@1 {
            assert exact_spaces is present && all_spaces_excluding is absent || exact_spaces is absent && all_spaces_excluding is present
        }
        exact_spaces_not_empty@2 {
            forbid exact_spaces == []
        }
    }
}

type AuthzEntityTypeSelector@C7 {
    exact_entity_types@1: ?[]AuthzEntityKind
    all_entity_types_excluding@2: ?[]AuthzEntityKind
    laws value {
        one_or_the_other@1 {
            assert exact_entity_types is present && all_entity_types_excluding is absent || exact_entity_types is absent && all_entity_types_excluding is present
        }
        exact_entity_types_not_empty@2 {
            forbid exact_entity_types == []
        }
    }
}

type AuthzEntityRefSelector@C8 {
    exact_entity_refs@1: ?[]AuthzEntityRef
    all_entity_refs_excluding@2: ?[]AuthzEntityRef
    laws value {
        one_or_the_other@1 {
            assert exact_entity_refs is present && all_entity_refs_excluding is absent || exact_entity_refs is absent && all_entity_refs_excluding is present
        }
        exact_entity_refs_not_empty@2 {
            forbid exact_entity_refs == []
        }
    }
}

type AuthzPermissionValues@C9 {
    values@1: []AuthzVerb
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzSpaceValues@C10 {
    values@1: []Space.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzEntityValues@C11 {
    values@1: []AuthzEntityKind
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzReferenceValues@C12 {
    values@1: []AuthzEntityRef
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

enum AuthzVerb {
    Create@1
    Update@2
    Delete@3
    View@4
    ViewLogs@5
    Reveal@6
    UseHostMounts@7
    UseHostNetwork@8
    UsePrivilegedPorts@9
    // on a service account: write a deployment that names the account
    RunAs@10
}

enum AuthzEntityKind {
    Space@1
    Deployment@2
    Secret@3
    PlainValue@4
    Asset@5
    Node@6
    Cluster@7
    User@8
    Access@9
    DomainPolicy@10
    // cluster-level: a request on it states space 0
    ServiceAccount@11
}

// A rule names single deployments and single service accounts, and no other
// entity. Alternatives 1 and 3 to 13 named the other entities and are not
// reused. No law says that a named entity exists.
type AuthzEntityRef {
    target@1: Deployment.id@2 | ServiceAccount.id@14
}
