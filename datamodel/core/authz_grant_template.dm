type AuthzGrantTemplate@R12 {
    id@1: u64 [key]
    name@2: Identifier
    builtin@3: bool
    spec@4: type AuthzGrantTemplateSpec@C15 {
        arguments@1: []type AuthzTemplateArgument {
            id@1: PositiveU32
            name@2: Identifier
            kind@3: enum AuthzArgumentKind {
                Permission@1
                Space@2
                EntityType@3
                EntityRef@4
            }
        }
        rules@2: []AuthzTemplateRule
        laws value {
            argument_ids_unique@1 {
                assert all a in arguments : (count b in arguments where b.id == a.id) == 1
            }
            argument_names_unique@2 {
                assert all a in arguments : (count b in arguments where b.name == a.name) == 1
            }
            arguments_declared@3 {
                assert all r in rules where r.selector.permissions is AuthzArgument p : any a in arguments : a.id == p.argument_id && a.kind == Permission
                assert all r in rules where r.selector.spaces is AuthzArgument s : any a in arguments : a.id == s.argument_id && a.kind == Space
                assert all r in rules where r.selector.entity_types is AuthzArgument e : any a in arguments : a.id == e.argument_id && a.kind == EntityType
                assert all r in rules where r.selector.entity_refs is AuthzArgument f : any a in arguments : a.id == f.argument_id && a.kind == EntityRef
            }
            arguments_used@4 {
                assert all a in arguments : any r in rules : r.selector.permissions is AuthzArgument p && p.argument_id == a.id || r.selector.spaces is AuthzArgument s && s.argument_id == a.id || r.selector.entity_types is AuthzArgument e && e.argument_id == a.id || r.selector.entity_refs is AuthzArgument f && f.argument_id == a.id
            }
            rules_not_empty@5 {
                assert rules.len() >= 1
            }
        }
    }
    laws instance {
        builtin_read_only@1 on update {
            forbid before.builtin && (before.name != after.name || before.spec != after.spec)
        }
        builtin_undeletable@2 on delete {
            forbid before.builtin
        }
        fixed_after_creation@3 on update {
            immutable (builtin)
        }
    }
    laws entity {
        authz_template_name@4 {
            unique (name)
        }
    }
}
