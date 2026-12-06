type AuthzGrant@R13 {
    id@1: u64 [key]
    name@2: ?Name
    disabled@3: bool
    builtin@4: enum AuthzGrantBuiltin {
        None@0
        UserVisibility@1
    }
    users@5: type AuthzUserSelector@C13 {
        exact_users@1: ?[]User.id
        all_users_excluding@2: ?[]User.id
        laws value {
            one_or_the_other@1 {
                assert exact_users is present && all_users_excluding is absent || exact_users is absent && all_users_excluding is present
            }
            exact_users_not_empty@2 {
                forbid exact_users == []
            }
        }
    }
    grant@6: AuthzRule@1 | type AuthzTemplateGrant@C14 {
        template_id@1: AuthzGrantTemplate.id
        args@2: []type AuthzArgumentBinding {
            argument_id@1: PositiveU32
            values@2: AuthzPermissionValues@1 | AuthzSpaceValues@2 | AuthzEntityValues@3 | AuthzReferenceValues@4
        }
        laws global {
            every_argument_bound_once@1 {
                assert all a in template_id->spec.arguments : (count b in args where b.argument_id == a.id) == 1
            }
            every_binding_declared@2 {
                assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id
            }
            binding_types_match@3 {
                assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id && (a.kind == Permission && b.values is AuthzPermissionValues || a.kind == Space && b.values is AuthzSpaceValues || a.kind == EntityType && b.values is AuthzEntityValues || a.kind == EntityRef && b.values is AuthzReferenceValues)
            }
            cannot_deny_access@4 {
                forbid any b in args : b.values is AuthzEntityValues v && AuthzEntityKind.Access in v.values && (any r in template_id->spec.rules : r.effect is AuthzDeny && r.selector.entity_types is AuthzArgument a && a.argument_id == b.argument_id)
            }
        }
    }@2
    laws value {
        builtin_always_enabled@1 {
            forbid builtin != None && disabled
        }
    }
    laws instance {
        builtin_grant_read_only@2 on update {
            forbid before.builtin != None && (before.name != after.name || before.users != after.users || before.grant != after.grant)
        }
        builtin_undeletable@3 on delete {
            forbid before.builtin != None
        }
    }
    laws entity {
        authz_grant_name@4 where name is present {
            unique (name)
        }
    }
}
