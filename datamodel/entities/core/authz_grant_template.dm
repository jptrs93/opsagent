/// The built-in cluster_admin grants all cluster permissions to a
/// person, including space_administration.recover. It grants no
/// permissions directly over a space's contents.
type ClusterGrantTemplate@R58 {
    id@1: u64 [key]
    name@2: Identifier
    builtin@3: enum ClusterTemplateBuiltin { None@1 | ClusterAdmin@2 }
    spec@4: ClusterRules
    laws instance {
        builtin_reserved@2 on create {
            prose "Only bootstrap creates ClusterAdmin at ID 1. It allows all cluster permissions without delegation."
        }
        builtin_fixed@3 on update {
            immutable (builtin)
        }
        builtin_read_only@7 on update {
            forbid before.builtin != None
        }
        builtin_undeletable@4 on delete {
            forbid before.builtin != None
        }
    }
    laws entity {
        template_name@1 {
            unique (name)
        }
    }
    laws global {
        retained@5 on delete {
            prose "No ClusterGrant binds this template."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing requires cluster_access.view or a visible binding. Creation requires cluster_access.manage. Changes to an existing template require both permissions."
        }
    }
}

/// A shared definition is cluster-managed. A local definition is
/// visible and bindable only in its own space. Only SpaceGrant binds
/// either form. The binding always supplies exactly one space.
type SpaceGrantTemplate@R59 {
    id@1: u64 [key]
    space_id@2: ?Space.id
    name@3: Identifier
    builtin@4: enum SpaceTemplateBuiltin { None@1 | SpaceAdmin@2 }
    spec@5: SpaceRules
    laws instance {
        builtin_reserved@2 on create {
            prose "Only bootstrap creates SpaceAdmin, the shared space_admin template at ID 1. It grants a person space_access.view and space_access.manage and all permissions of the network_policy, service_account, space_source, source, secret, plain_value and asset families plus deployment.view, deployment.view_logs, deployment.write, deployment.delete and deployment.manage_ingress in the binding space. None is delegated to agents."
        }
        fixed@3 on update {
            immutable (space_id, builtin)
        }
        builtin_read_only@7 on update {
            forbid before.builtin != None
        }
        builtin_undeletable@4 on delete {
            forbid before.builtin != None
        }
    }
    laws entity {
        template_name@1 {
            unique (space_id, name)
        }
    }
    laws global {
        local_targets@5 {
            prose "Shared templates have no exact target selectors. A local template can name only local deployments, local service accounts and local or cluster sources."
        }
        retained@6 on delete {
            prose "No SpaceGrant binds this template."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing requires the applicable access view permission or a visible binding. A person with space_administration.recover can also see the built-in SpaceAdmin definition. Creation requires manage and an update or deletion requires view and manage. Use cluster_access for shared definitions and space_access in the owning space otherwise."
        }
    }
}
