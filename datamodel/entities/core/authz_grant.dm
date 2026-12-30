type AuthzExactUsers@C46 {
    users@1: []User.id
    laws value {
        not_empty@1 {
            assert users.len() >= 1
        }
        distinct@2 {
            prose "No user is listed twice."
        }
    }
    laws global {
        approved@3 {
            forbid any u in users : u->status == UnapprovedLocked || u->status == Rejected
        }
    }
}

type AuthzAllUsers@C47 {
    excluding@1: []User.id
    laws value {
        distinct@1 {
            prose "No user is excluded twice. Exclusions may name users of any status."
        }
    }
}

type AuthzExactServiceAccounts@C48 {
    service_accounts@1: []SpaceServiceAccount.id
    laws value {
        not_empty@1 {
            assert service_accounts.len() >= 1
        }
        distinct@2 {
            prose "No service account is listed twice."
        }
    }
}

type AuthzExactClusterServiceAccounts@C84 {
    service_accounts@1: []ClusterServiceAccount.id
    laws value {
        not_empty@1 {
            assert service_accounts.len() >= 1
        }
        distinct@2 {
            prose "No cluster service account is listed twice."
        }
    }
}

type ClusterGrantTerms {
    grant@1: oneof { ClusterRules@1 | ClusterGrantTemplate.id@2 }
}

type SpaceGrantTerms {
    grant@1: oneof { SpaceRules@1 | SpaceTemplateBinding@2 }
}

/// Optional target lists narrow the corresponding family of a reusable
/// template to resources chosen in this binding's space.
type SpaceTemplateBinding@C82 {
    template_id@1: SpaceGrantTemplate.id
    deployments@2: ?AuthzDeploymentValues
    service_accounts@3: ?AuthzServiceAccountValues
    sources@4: ?AuthzSourceValues
    laws global {
        applicable_targets@1 {
            prose "A target list is permitted only for a family present in the template. Intersect it with each rule's targets in that family. An empty intersection covers nothing."
        }
    }
}

/// Invitations suggest terms only. Every eventual grant is a separate
/// create for the approved user, checked at the time of approval.
type SuggestedGrant {
    suggestion@1: oneof {
        ClusterGrantTerms@1
        type SuggestedSpaceGrant {
            space_id@1: Space.id
            terms@2: SpaceGrantTerms
        }@2
    }
}

type ClusterGrant@R56 {
    id@1: u64 [key]
    name@2: ?Identifier
    disabled@3: bool
    builtin@4: enum ClusterGrantBuiltin { None@1 | UserVisibility@2 }
    subjects@5: oneof {
        AuthzExactUsers@1
        AuthzAllUsers@2
        AuthzExactClusterServiceAccounts@4
    }
    terms@6: ClusterGrantTerms
    laws instance {
        builtin_reserved@1 on create {
            prose "Only bootstrap creates UserVisibility, enabled at ID 1. It grants user.view with delegation to all approved users."
        }
        builtin_fixed@2 on update {
            immutable (builtin)
        }
        builtin_read_only@7 on update {
            forbid before.builtin != None
        }
        builtin_undeletable@3 on delete {
            forbid before.builtin != None
        }
    }
    laws entity {
        grant_name@4 where name is present {
            unique (name)
        }
    }
    laws global {
        scope@8 {
            prose "Only users may hold cluster_access.manage or space_administration.recover, including through a template. Cluster account subjects and targets name live cluster accounts."
        }
    }
    laws access {
        write@1 {
            prose "A user requires cluster_access.manage to create a ClusterGrant and also cluster_access.view to update or delete one. AdmitAdmin creates the initial grant for its new administrator under root authority."
        }
        view@2 {
            prose "A subject views each grant selecting it. Other reads require cluster_access.view."
        }
    }
}

type SpaceGrant@R57 {
    id@1: u64 [key]
    space_id@2: Space.id
    name@3: ?Identifier
    disabled@4: bool
    subjects@5: oneof {
        AuthzExactUsers@1
        AuthzAllUsers@2
        AuthzExactServiceAccounts@3
        AuthzExactClusterServiceAccounts@4
    }
    terms@6: SpaceGrantTerms
    laws instance {
        one_space@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        grant_name@2 where name is present {
            unique (space_id, name)
        }
    }
    laws global {
        scope@3 {
            prose "A cluster account may be a subject in any space. Every named space account and deployment belongs to the grant's space, including targets in a template binding. Each named source is local or cluster-owned. Adding an exact source target requires availability to this space. Withdrawal leaves an existing binding inactive for that source. Only a user may hold space_access.manage. A template must be shared or belong to this space."
        }
    }
    laws access {
        write@1 {
            prose "A user requires space_access.manage in this space to create a grant and also space_access.view there to update or delete one. The only exception is the appointment described by recovery."
        }
        recovery@2 {
            prose "A user acting in person with space_administration.recover may create an enabled SpaceGrant for one approved user, including themselves, binding the built-in space_admin template without target restrictions. This grants no authority for other mutations in the same write."
        }
        view@3 {
            prose "A subject views each grant selecting it. Other reads require space_access.view in this space."
        }
    }
}

laws global access@G4 {
    admin_remains@1 {
        prose "A write that finds an approved user with cluster_access.manage leaves at least one such user, active or in recovery."
    }
    evaluation@2 {
        prose "Evaluate each target against the state immediately before the write. Use only enabled grants of its permission family and owning scope. AuthzAllUsers selects approved users except those excluded. Only active users may exercise rights. A grant to users never selects a service account. Expand applicable templates. A grant confers a permission only if an allow matches and no applicable deny matches. A rule without a target list covers applicable current and future targets in its scope. Target lists contain distinct IDs. Agents require delegation_allowed on allows and delegated_only limits a deny to agents. An exact target selector never covers creation."
    }
}
