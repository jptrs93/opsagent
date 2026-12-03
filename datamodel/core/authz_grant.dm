type AuthzGrant@13 root {
    id@1: u64 [key]
    name@2: ?string [max_length = 64, min_length = 1]
    disabled@3: bool
    builtin@4: enum AuthzGrantBuiltin {
        None@0
        UserVisibility@1
    }
    users@5: type AuthzUserSelector {
        exact_users@1: ?[]User.id [min_items = 1]
        all_users_excluding@2: ?[]User.id
        laws {
            one_or_the_other {
                assert exact_users is present && all_users_excluding is absent || exact_users is absent && all_users_excluding is present
            }
        }
    }
    grant@6: AuthzRule@1 | type AuthzTemplateGrant@2 {
        template_id@1: AuthzGrantTemplate.id
        args@2: []type AuthzArgumentBinding {
            argument_id@1: u32 [min = 1]
            values@2: AuthzPermissionValues@1 | AuthzSpaceValues@2 | AuthzEntityValues@3 | AuthzReferenceValues@4
        }
        laws {
            every_argument_bound_once {
                assert all a in template_id->spec.arguments : (count b in args where b.argument_id == a.id) == 1
            }
            every_binding_declared {
                assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id
            }
            binding_types_match {
                assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id && (a.kind == Permission && b.values is AuthzPermissionValues || a.kind == Space && b.values is AuthzSpaceValues || a.kind == EntityType && b.values is AuthzEntityValues || a.kind == EntityRef && b.values is AuthzReferenceValues)
            }
            cannot_deny_access {
                forbid any b in args : b.values is AuthzEntityValues v && AuthzEntityKind.Access in v.values && (any r in template_id->spec.rules : r.effect is AuthzDeny && r.selector.entity_types is AuthzArgument a && a.argument_id == b.argument_id)
            }
        }
    }
    laws {
        authz_grant_name where name is present {
            unique (name)
        }
        builtin_grant_read_only on update {
            forbid before.builtin != None && (before.name != after.name || before.users != after.users || before.grant != after.grant)
        }
        builtin_always_enabled {
            forbid builtin != None && disabled
        }
        builtin_undeletable on delete {
            forbid before.builtin != None
        }
    }
}
