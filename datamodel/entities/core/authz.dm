/// The rule types that a grant and a grant template share, and the space
/// selector that the policies use too.
type AuthzRule@C2 {
    effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }
    kind@2: oneof {
        AuthzDeploymentRule@1
        AuthzSecretRule@2
        AuthzPlainValueRule@3
        AuthzAssetRule@4
        AuthzNetworkPolicyRule@5
        AuthzServiceAccountRule@6
        AuthzNodeRule@7
        AuthzSpaceRule@8
        AuthzNodeAccessPolicyRule@9
        AuthzSpaceDomainPolicyRule@10
        AuthzClusterRule@11
        AuthzUserRule@12
        AuthzAccessRule@13
        AuthzCustodyRule@14
    }
    laws value {
        cannot_deny_access@1 {
            forbid effect is AuthzDeny && kind is AuthzAccessRule
        }
        permissions_stated_once@2 {
            prose "The rule names at least one permission, and none twice."
        }
    }
}

/// A rule of a template. A kind with a scope has a form in which the scope
/// may be an argument of the template. The permissions are fixed.
type AuthzTemplateRule@C3 {
    effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }
    kind@2: oneof {
        AuthzDeploymentTemplateRule@1
        AuthzSecretTemplateRule@2
        AuthzPlainValueTemplateRule@3
        AuthzAssetTemplateRule@4
        AuthzNetworkPolicyRule@5
        AuthzServiceAccountTemplateRule@6
        AuthzNodeRule@7
        AuthzSpaceRule@8
        AuthzNodeAccessPolicyRule@9
        AuthzSpaceDomainPolicyRule@10
        AuthzClusterRule@11
        AuthzUserRule@12
        AuthzAccessRule@13
        AuthzCustodyTemplateRule@14
    }
    laws value {
        cannot_deny_access@1 {
            forbid effect is AuthzDeny && kind is AuthzAccessRule
        }
        permissions_stated_once@2 {
            prose "The rule names at least one permission, and none twice."
        }
    }
}

type AuthzAllow {
    delegation_allowed@1: bool
}

type AuthzDeny {
    delegated_only@1: bool
}

/// The rules of a grant that is made without a template.
type AuthzRules@C42 {
    rules@1: []AuthzRule
    laws value {
        rules_not_empty@1 {
            assert rules.len() >= 1
        }
    }
}

/// The scope of a deployment rule is one of three: all spaces, the listed
/// spaces, or the listed deployments. A scope of spaces covers every
/// deployment in them, those made later too, and a create in them. A scope
/// of deployments covers those deployments alone and no create. A deployment
/// is in one space for life, so a rule that names deployments names no space.
type AuthzDeploymentRule@C45 {
    permissions@1: []AuthzDeploymentPermission
    scope@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 | AuthzDeploymentValues@3 }
}

type AuthzSecretRule {
    permissions@1: []AuthzSecretPermission
    spaces@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 }
}

/// AuthzAllSpaces includes existing and future spaces. AuthzClusterScope
/// also includes the ingress scope and the leader scope.
type AuthzCustodyRule {
    permissions@1: []AuthzCustodyPermission
    spaces@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 | AuthzClusterScope@3 }
}

type AuthzClusterScope {
}

type AuthzPlainValueRule {
    permissions@1: []AuthzPlainValuePermission
    spaces@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 }
}

type AuthzAssetRule {
    permissions@1: []AuthzAssetPermission
    spaces@2: oneof { AuthzSpaceValues@1 | AuthzAllSpaces@2 }
}

type AuthzNetworkPolicyRule {
    permissions@1: []AuthzNetworkPolicyPermission
}

/// All service accounts covers a create. The listed accounts cover no
/// create.
type AuthzServiceAccountRule {
    permissions@1: []AuthzServiceAccountPermission
    service_accounts@2: oneof { AuthzServiceAccountValues@1 | AuthzAllServiceAccounts@2 }
}

type AuthzNodeRule {
    permissions@1: []AuthzNodePermission
}

type AuthzSpaceRule {
    permissions@1: []AuthzSpacePermission
}

type AuthzNodeAccessPolicyRule {
    permissions@1: []AuthzNodeAccessPolicyPermission
}

type AuthzSpaceDomainPolicyRule {
    permissions@1: []AuthzSpaceDomainPolicyPermission
}

type AuthzClusterRule {
    permissions@1: []AuthzClusterPermission
}

type AuthzUserRule {
    permissions@1: []AuthzUserPermission
}

type AuthzAccessRule {
    permissions@1: []AuthzAccessPermission
}

/// The argument of a scope is declared with the kind Space or the kind
/// Deployment, and that kind says which of the two the scope is.
type AuthzDeploymentTemplateRule {
    permissions@1: []AuthzDeploymentPermission
    scope@2: oneof {
        AuthzArgument@1
        AuthzSpaceValues@2
        AuthzAllSpaces@3
        AuthzDeploymentValues@4
    }
}

type AuthzSecretTemplateRule {
    permissions@1: []AuthzSecretPermission
    spaces@2: oneof { AuthzArgument@1 | AuthzSpaceValues@2 | AuthzAllSpaces@3 }
}

type AuthzCustodyTemplateRule {
    permissions@1: []AuthzCustodyPermission
    spaces@2: oneof { AuthzArgument@1 | AuthzSpaceValues@2 | AuthzAllSpaces@3 | AuthzClusterScope@4 }
}

type AuthzPlainValueTemplateRule {
    permissions@1: []AuthzPlainValuePermission
    spaces@2: oneof { AuthzArgument@1 | AuthzSpaceValues@2 | AuthzAllSpaces@3 }
}

type AuthzAssetTemplateRule {
    permissions@1: []AuthzAssetPermission
    spaces@2: oneof { AuthzArgument@1 | AuthzSpaceValues@2 | AuthzAllSpaces@3 }
}

type AuthzServiceAccountTemplateRule {
    permissions@1: []AuthzServiceAccountPermission
    service_accounts@2: oneof {
        AuthzArgument@1
        AuthzServiceAccountValues@2
        AuthzAllServiceAccounts@3
    }
}

type AuthzArgument {
    argument_id@1: PositiveU32
}

/// The spaces of a rule or of a policy are the listed spaces
/// (AuthzSpaceValues) or all spaces (AuthzAllSpaces).
///
/// All spaces: those that exist and those made later. An exception is a deny
/// rule.
type AuthzAllSpaces {
}

/// Every service account: those that exist and those made later.
type AuthzAllServiceAccounts {
}

type AuthzSpaceValues@C4 {
    values@1: []Space.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzDeploymentValues@C43 {
    values@1: []Deployment.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzServiceAccountValues@C44 {
    values@1: []ServiceAccount.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

/// The terms of the access laws (`laws access`). An access law reads the
/// author of a write, the request and the state before the write. It holds
/// once, when the write is admitted.
///
/// An access law does not say how the author is known. That is
/// authentication: a session token, a user key proof, a link key,
/// a proof of the root signers, the certificate of a node. No law reads a connection, a
/// credential, a proof, a certificate or a token. The primary establishes the
/// author and writes it into the header of the event; the laws start from
/// there. An operation that only establishes the author (a sign-in, the
/// resume of a session, a logout) has no access law.
///
/// An operation of the client protocol is for an author who is a user or a
/// service account. An access law states what the operation asks beyond
/// that, or names another kind of author. An operation with no access law
/// asks no permission: every user and every service account may use it. No
/// law names a session. Whether a session is valid (not revoked, not
/// expired) is how the author is known, and is authentication.
///
/// - The author. One of the kinds of AuthorKind: a user, a service account,
/// a node, the root, a user invite, a user recovery, a node invite or an
/// agent session invite. A user acts in a user session or through an agent
/// session, and a service account in an instance session of an instance
/// that runs as it. A user is an author only while Active. Two authors of
/// reads have no kind in the log: the requester of an agent session, who
/// made the request and collects its token, and the machine of a node
/// request, which holds the private key the request states.
/// - A permission. A right on one kind of entity, written as the kind, a dot
/// and the verb: deployment.write is Write of AuthzDeploymentPermission.
/// There are no verbs shared by every kind. A kind has the permissions it
/// needs and no others.
/// - A rule. An effect, allow or deny, and the permissions of one kind with
/// the scope that the kind has: spaces or exact deployments for a
/// deployment, spaces for a secret, a plain value and an asset, the cluster or
/// spaces for custody, all accounts or exact accounts for a service
/// account, and nothing for the other kinds, whose permissions are held
/// for the cluster.
/// - The author holds a permission on an entity. A rule of the author allows
/// the permission for the entity and no rule of the author denies it. This
/// is the form of an access law wherever there is an entity to name. How a
/// rule comes to cover an entity is the selector of the grant, and an
/// access law does not state it: one selector may cover every deployment
/// of a space, and the author then holds the permission on each of them.
/// The target of an update or of a delete is the stored entity. A deleted
/// deployment is covered as it was before its deletion.
/// The rules of the author are those of the enabled grants that select it,
/// with each template grant expanded. A rule covers an entity when it
/// names the permission and its scope holds the entity: its spaces include
/// the space of the entity, or its exact deployments or exact service
/// accounts name the entity. Through an agent session the author is delegated: an allow
/// counts only with delegation_allowed, and a deny with delegated_only
/// counts only then. A service account holds service_account.view and
/// service_account.run_as on itself with no grant.
/// - The author holds a permission in a space. The form where there is no
/// entity to name. A create states the space of the new entity, and only a
/// rule that names no exact entities covers it: a grant on one deployment
/// lets its holder write that deployment and create none. An entity with
/// no kind of its own asks a permission of another kind: a directory one
/// of the files of its space, an instance one of its deployment. An
/// Ingress uses the permissions of each existing target deployment,
/// even when the Ingress itself is being created.
/// - The author holds a permission, with no target and no space. The form
/// for a kind whose permissions are held for the cluster, and for the
/// create of a service account, which only a rule that names no exact
/// accounts covers.
/// - A cluster admin. A user who holds access.write, in person or through
/// an agent session. Through an agent session the allow of access.write
/// counts only with delegation_allowed, as for any permission. A service
/// account is no cluster admin.
/// - A system secret. A Secret with no space, held for the cluster. No rule
/// of a secret covers it. It is under the permissions of the cluster, as
/// the access laws of Secret state. There is no space 0.
/// - The permissions law of Space defines when a space is visible.
/// - A member node has status MemberActive or MemberDraining.
/// - Viewing. What an access law requires for viewing a root decides to whom
/// the state stream shows it. A stream applies it at each block, with the
/// grants of the author at that block. What a law requires for creating,
/// updating or deleting holds once, when the write is admitted.
/// - Requires a permission. The author of the write, or the reader of the
/// stream, holds it in one of the three forms above. A law that names no
/// target means the entity the law is about, and for creating, the space
/// that the new entity states.
/// - A user, themselves and not their agent. The user in a user session,
/// and not through an agent session of that user.
/// - A node is visible to the author as the permissions law of Node states.
enum AuthzDeploymentPermission {
    /// the deployment, its versions, instances, statuses, history,
    /// ingress and certificate attempts
    View@1
    /// its logs, metrics, run reports and build output
    ViewLogs@2
    /// create one in a space, update it, start, stop and restart it
    Write@3
    Delete@4
    UseHostMounts@5
    UseHostNetwork@6
    UsePrivilegedPorts@7
    /// create, edit or delete ingress targeting the deployment
    ManageIngress@8
}

enum AuthzSecretPermission {
    /// that the secret exists, its path and its versions, and pin the secret
    /// into a deployment or use it as an ingress certificate. The workload
    /// or publisher then receives the value. The author does not read it.
    View@1
    /// read the value
    Reveal@2
    /// add a secret with a value that is set or generated, add a new value
    /// of a secret, rename it, and add or change a directory of the vault.
    /// A value of a secret is never changed: a write adds the next version.
    Write@3
    Delete@4
}

enum AuthzCustodyPermission {
    /// Reserve the next custodial key epoch for a scope.
    Rotate@1
}

enum AuthzPlainValuePermission {
    View@1
    /// create, update and rename one, and write the directories of the vault
    Write@2
    Delete@3
}

enum AuthzAssetPermission {
    /// the asset and its content
    View@1
    /// upload content, create and update an asset, and write the asset
    /// directories
    Write@2
    Delete@3
}

enum AuthzNetworkPolicyPermission {
    View@1
    /// open a space to traffic from another
    Manage@2
}

enum AuthzServiceAccountPermission {
    View@1
    Manage@2
    /// write a deployment that names the account
    RunAs@3
}

enum AuthzNodePermission {
    View@1
    /// the logs and metrics of the components of a node
    ViewLogs@2
    /// make and revoke a node invite and accept or reject a request
    Enrol@3
    /// rename a node, drain it
    Update@4
    Evict@5
    /// change the release or the proxy of a node
    Upgrade@6
}

enum AuthzSpacePermission {
    /// create, rename and delete a space
    Manage@1
}

enum AuthzNodeAccessPolicyPermission { View@1 | Manage@2 }

enum AuthzSpaceDomainPolicyPermission { View@1 | Manage@2 }

enum AuthzClusterPermission {
    /// the settings, the node profiles, the Nix store resets and the counts
    /// of the state page, the backup status and the archive status
    View@1
    /// change the settings, write a node profile and assign it to a node,
    /// reset a Nix store
    Configure@2
}

enum AuthzUserPermission { View@1 }

enum AuthzAccessPermission {
    /// the grants and the grant templates
    View@1
    /// write a grant or a grant template; invite, approve, reject and
    /// recover a user
    Write@2
}
