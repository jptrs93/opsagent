// The rule and selector types that a grant, a grant template and the
// policies share.

type AuthzRule {
    effect@1: AuthzAllow@1 | AuthzDeny@2
    selector@2: AuthzSelector
    laws {
        cannot_deny_access {
            forbid effect is AuthzDeny && (selector.entity_types.all_entity_types_excluding is present && !(AuthzEntityKind.Access in selector.entity_types.all_entity_types_excluding ?? []) || AuthzEntityKind.Access in selector.entity_types.exact_entity_types ?? [])
        }
    }
}

type AuthzTemplateRule {
    effect@1: AuthzAllow@1 | AuthzDeny@2
    selector@2: AuthzTemplateSelector
    laws {
        cannot_deny_access {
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
    argument_id@1: u32 [min = 1]
}

type AuthzPermissionSelector {
    exact_verbs@1: ?[]AuthzVerb [min_items = 1]
    all_verbs_excluding@2: ?[]AuthzVerb
    laws {
        one_or_the_other {
            assert exact_verbs is present && all_verbs_excluding is absent || exact_verbs is absent && all_verbs_excluding is present
        }
    }
}

type AuthzSpaceSelector {
    exact_spaces@1: ?[]Space.id [min_items = 1]
    all_spaces_excluding@2: ?[]Space.id
    laws {
        one_or_the_other {
            assert exact_spaces is present && all_spaces_excluding is absent || exact_spaces is absent && all_spaces_excluding is present
        }
    }
}

type AuthzEntityTypeSelector {
    exact_entity_types@1: ?[]AuthzEntityKind [min_items = 1]
    all_entity_types_excluding@2: ?[]AuthzEntityKind
    laws {
        one_or_the_other {
            assert exact_entity_types is present && all_entity_types_excluding is absent || exact_entity_types is absent && all_entity_types_excluding is present
        }
    }
}

type AuthzEntityRefSelector {
    exact_entity_refs@1: ?[]AuthzEntityRef [min_items = 1]
    all_entity_refs_excluding@2: ?[]AuthzEntityRef
    laws {
        one_or_the_other {
            assert exact_entity_refs is present && all_entity_refs_excluding is absent || exact_entity_refs is absent && all_entity_refs_excluding is present
        }
    }
}

type AuthzPermissionValues {
    values@1: []AuthzVerb [min_items = 1]
}

type AuthzSpaceValues {
    values@1: []Space.id [min_items = 1]
}

type AuthzEntityValues {
    values@1: []AuthzEntityKind [min_items = 1]
}

type AuthzReferenceValues {
    values@1: []AuthzEntityRef [min_items = 1]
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
}

// A rule names single deployments and no other entity. Alternatives 1 and 3
// to 13 named the other entities and are not reused.
type AuthzEntityRef {
    target@1: Deployment.id@2
}
