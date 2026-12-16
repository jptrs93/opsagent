/// The genesis block creates one built-in grant, UserVisibility (id 1): an
/// allow of user.view with delegation, for every user.
type AuthzGrant@R13 {
    id@1: u64 [key]
    name@2: ?Identifier
    disabled@3: bool
    builtin@4: enum AuthzGrantBuiltin { None@1 | UserVisibility@2 }
    /// A grant applies to approved users alone: a user that is active or in
    /// recovery. A user who followed an invite and was not approved, a
    /// rejected one among them, holds no grant. AuthzExactUsers names
    /// approved users. AuthzAllUsers is every approved user but the ones it
    /// names, which may be of any status. A grant for service accounts
    /// applies to the accounts it names, and a grant for every user selects
    /// no service account.
    users@5: oneof {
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
        }@1
        type AuthzAllUsers@C47 {
            excluding@1: []User.id
            laws value {
                distinct@1 {
                    prose "No user is listed twice."
                }
            }
        }@2
        type AuthzExactServiceAccounts@C48 {
            service_accounts@1: []ServiceAccount.id
            laws value {
                not_empty@1 {
                    assert service_accounts.len() >= 1
                }
                distinct@2 {
                    prose "No service account is listed twice."
                }
            }
        }@3
    }
    grant@6: oneof {
        AuthzRules@1
        type AuthzTemplateGrant@C5 {
            template_id@1: AuthzGrantTemplate.id
            args@2: []type AuthzArgumentBinding {
                argument_id@1: PositiveU32
                values@2: oneof {
                    AuthzSpaceValues@1
                    AuthzDeploymentValues@2
                    AuthzServiceAccountValues@3
                }
            }
            laws global {
                every_argument_bound_once@1 {
                    assert all a in template_id->spec.arguments : (count b in args where b.argument_id == a.id) == 1
                }
                every_binding_declared@2 {
                    assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id
                }
                binding_types_match@3 {
                    assert all b in args : any a in template_id->spec.arguments : b.argument_id == a.id && (a.kind == Space && b.values is AuthzSpaceValues || a.kind == Deployment && b.values is AuthzDeploymentValues || a.kind == ServiceAccount && b.values is AuthzServiceAccountValues)
                }
            }
        }@2
    }
    laws value {
        builtin_always_enabled@1 {
            forbid builtin != None && disabled
        }
    }
    laws instance {
        builtin_reserved@2 on create {
            prose "Outside genesis, a new AuthzGrant has builtin set to None."
        }
        builtin_grant_read_only@3 on update {
            forbid before.builtin != None && (before.name != after.name || before.users != after.users || before.grant != after.grant)
        }
        builtin_undeletable@4 on delete {
            forbid before.builtin != None
        }
        fixed_after_creation@5 on update {
            immutable (builtin)
        }
    }
    laws entity {
        authz_grant_name@6 where name is present {
            unique (name)
        }
    }
    laws access {
        write@1 {
            prose "Creating an AuthzGrant requires access.write. Updating or deleting one requires access.view and access.write."
        }
        view@2 {
            prose "Viewing an AuthzGrant requires access.view. A user or a service account also views each grant that selects it."
        }
    }
}

laws global access@G4 {
    admin_remains@1 {
        prose "A write that finds an enabled grant that lets an approved user give grants leaves one: access.write, for a user that is active or in recovery. It does not say that the user can sign in."
    }
}
