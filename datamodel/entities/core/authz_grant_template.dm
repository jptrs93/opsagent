/// A grant template is a set of rules with arguments. A grant made from it
/// binds each argument, and holds the rules with the bound values in place.
///
/// The genesis block creates two built-in templates. Each lists its
/// permissions: a permission that is added to a kind later is in neither
/// until the template is changed. A rule for a person allows without
/// delegation, so an agent session does not hold it. A rule for an agent
/// session allows with delegation.
///
/// - cluster_admin (id 1) has no argument. For a person: every permission of
/// every kind, in every space, with no list of exact entities. For an agent
/// session, in every space: deployment.view, deployment.write and
/// deployment.delete; secret.view and secret.write; every permission of
/// a plain value and of an asset. An agent session holds no
/// permission of a kind that is held for the cluster, so none of a network
/// policy, none of a service account, no logs and no host feature.
/// - space_admin (id 2) has one argument, spaces, of the kind Space. For a
/// person, in those spaces: deployment.view, deployment.view_logs,
/// deployment.write, deployment.delete and deployment.manage_ingress.
/// The person also has every permission of a secret, a plain value and
/// an asset. For an agent session, in those spaces:
/// the rules of an agent session of cluster_admin. A space admin holds no
/// permission of a network policy. Both built-in templates reserve
/// deployment.manage_ingress for a person. Only cluster_admin includes
/// custody.rotate, without agent delegation and covering the ingress scope and the leader scope.
///
/// An agent session adds a secret and a new value of one, and reads no
/// value: it holds secret.write and not secret.delete or secret.reveal.
type AuthzGrantTemplate@R12 {
    id@1: u64 [key]
    name@2: Identifier
    builtin@3: bool
    spec@4: type AuthzGrantTemplateSpec@C6 {
        arguments@1: []type AuthzTemplateArgument {
            id@1: PositiveU32
            name@2: Identifier
            kind@3: enum AuthzArgumentKind { Space@1 | Deployment@2 | ServiceAccount@3 }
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
                prose "Each argument that a rule names is declared with the kind of its place: Space for the spaces of a rule, Space or Deployment for the scope of a deployment rule, ServiceAccount for its exact service accounts."
            }
            arguments_used@4 {
                prose "Each declared argument is named by at least one rule."
            }
            rules_not_empty@5 {
                assert rules.len() >= 1
            }
        }
    }
    laws instance {
        builtin_reserved@1 on create {
            prose "Outside genesis, a new AuthzGrantTemplate has builtin set to false."
        }
        builtin_read_only@2 on update {
            forbid before.builtin && (before.name != after.name || before.spec != after.spec)
        }
        builtin_undeletable@3 on delete {
            forbid before.builtin
        }
        fixed_after_creation@4 on update {
            immutable (builtin)
        }
    }
    laws entity {
        authz_template_name@5 {
            unique (name)
        }
    }
    laws global {
        delete_needs_unused@6 on delete {
            prose "An AuthzGrantTemplate cannot be deleted while an AuthzGrant is made from it."
        }
    }
    laws access {
        write@1 {
            prose "Creating, updating or deleting an AuthzGrantTemplate requires access.write."
        }
        view@2 {
            prose "Every session views every AuthzGrantTemplate."
        }
    }
}
