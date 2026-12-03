type AuthzGrantTemplate@12 root {
    id@1: u64 [key]
    name@2: string [max_length = 64, min_length = 1]
    builtin@3: bool [mutable = false]
    spec@4: type AuthzGrantTemplateSpec {
        arguments@1: []type AuthzTemplateArgument {
            id@1: u32 [min = 1]
            name@2: string [max_length = 64, min_length = 1]
            kind@3: enum AuthzArgumentKind {
                Permission@1
                Space@2
                EntityType@3
                EntityRef@4
            }
        }
        rules@2: []AuthzTemplateRule [min_items = 1]
        laws {
            argument_ids_unique {
                assert all a in arguments : (count b in arguments where b.id == a.id) == 1
            }
            argument_names_unique {
                assert all a in arguments : (count b in arguments where b.name == a.name) == 1
            }
            arguments_declared {
                assert all r in rules where r.selector.permissions is AuthzArgument p : any a in arguments : a.id == p.argument_id && a.kind == Permission
                assert all r in rules where r.selector.spaces is AuthzArgument s : any a in arguments : a.id == s.argument_id && a.kind == Space
                assert all r in rules where r.selector.entity_types is AuthzArgument e : any a in arguments : a.id == e.argument_id && a.kind == EntityType
                assert all r in rules where r.selector.entity_refs is AuthzArgument f : any a in arguments : a.id == f.argument_id && a.kind == EntityRef
            }
            arguments_used {
                assert all a in arguments : any r in rules : r.selector.permissions is AuthzArgument p && p.argument_id == a.id || r.selector.spaces is AuthzArgument s && s.argument_id == a.id || r.selector.entity_types is AuthzArgument e && e.argument_id == a.id || r.selector.entity_refs is AuthzArgument f && f.argument_id == a.id
            }
        }
    }
    laws {
        authz_template_name {
            unique (name)
        }
        builtin_read_only on update {
            forbid before.builtin && (before.name != after.name || before.spec != after.spec)
        }
        builtin_undeletable on delete {
            forbid before.builtin
        }
    }
}
