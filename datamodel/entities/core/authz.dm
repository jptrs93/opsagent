/// Permission families belong to exactly one kind of grant. Each rule
/// matches only targets in the grant's scope. Delegation here refers to
/// an agent acting for its user.
type AuthzAllow {
    delegation_allowed@1: bool
}

type AuthzDeny {
    delegated_only@1: bool
}

type ClusterRule@C75 {
    effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }
    kind@2: oneof {
        AuthzNodeRule@7
        AuthzSpaceRule@8
        AuthzNodeAccessPolicyRule@9
        AuthzDomainAllocationRule@10
        AuthzClusterRule@11
        AuthzUserRule@12
        AuthzClusterAccessRule@13
        AuthzClusterCustodyRule@16
        AuthzClusterSourceRule@17
        AuthzSpaceAdministrationRule@20
        AuthzClusterServiceAccountRule@21
    }
    laws value {
        permissions_stated_once@1 {
            prose "Each rule lists one or more distinct permissions."
        }
        administration@2 {
            forbid effect is AuthzDeny && kind is AuthzClusterAccessRule
        }
    }
}

type ClusterRules@C77 {
    rules@1: []ClusterRule
    laws value {
        rules_not_empty@1 {
            assert rules.len() >= 1
        }
    }
}

type SpaceRule@C76 {
    effect@1: oneof { AuthzAllow@1 | AuthzDeny@2 }
    kind@2: oneof {
        AuthzDeploymentRule@1
        AuthzSecretRule@2
        AuthzPlainValueRule@3
        AuthzAssetRule@4
        AuthzNetworkPolicyRule@5
        AuthzServiceAccountRule@6
        AuthzCustodyRule@14
        AuthzSpaceAccessRule@15
        AuthzSpaceSourceRule@18
        AuthzSourceRule@19
    }
    laws value {
        permissions_stated_once@1 {
            prose "Each rule lists one or more distinct permissions."
        }
        administration@2 {
            forbid effect is AuthzDeny && kind is AuthzSpaceAccessRule
        }
    }
}

type SpaceRules@C78 {
    rules@1: []SpaceRule
    laws value {
        rules_not_empty@1 {
            assert rules.len() >= 1
        }
    }
}

type AuthzDeploymentRule {
    permissions@1: []AuthzDeploymentPermission
    /// Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzDeploymentValues
}

type AuthzSecretRule {
    permissions@1: []AuthzSecretPermission
}

type AuthzPlainValueRule {
    permissions@1: []AuthzPlainValuePermission
}

type AuthzAssetRule {
    permissions@1: []AuthzAssetPermission
}

type AuthzNetworkPolicyRule {
    permissions@1: []AuthzNetworkPolicyPermission
}

type AuthzClusterServiceAccountRule {
    permissions@1: []AuthzClusterServiceAccountPermission
    targets@2: ?AuthzClusterServiceAccountValues
}

type AuthzServiceAccountRule {
    permissions@1: []AuthzServiceAccountPermission
    /// Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzServiceAccountValues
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

type AuthzDomainAllocationRule {
    permissions@1: []AuthzDomainAllocationPermission
}

type AuthzClusterRule {
    permissions@1: []AuthzClusterPermission
}

type AuthzUserRule {
    permissions@1: []AuthzUserPermission
}

type AuthzClusterAccessRule {
    permissions@1: []AuthzClusterAccessPermission
}

type AuthzCustodyRule {
    permissions@1: []AuthzCustodyPermission
}

type AuthzSpaceAccessRule {
    permissions@1: []AuthzSpaceAccessPermission
}

type AuthzClusterCustodyRule {
    permissions@1: []AuthzClusterCustodyPermission
}

type AuthzClusterSourceRule {
    permissions@1: []AuthzClusterSourcePermission
}

type AuthzSpaceSourceRule {
    permissions@1: []AuthzSpaceSourcePermission
}

type AuthzSourceRule {
    permissions@1: []AuthzSourcePermission
    /// Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzSourceValues
}

type AuthzSpaceAdministrationRule {
    permissions@1: []AuthzSpaceAdministrationPermission
}

/// Only infrastructure policy can select several spaces, including
/// future spaces. Space grants take their scope from SpaceGrant.space_id.
type AuthzAllSpaces {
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

type AuthzClusterServiceAccountValues@C83 {
    values@1: []ClusterServiceAccount.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzServiceAccountValues@C44 {
    values@1: []SpaceServiceAccount.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

type AuthzSourceValues@C79 {
    values@1: []Source.id
    laws value {
        values_not_empty@1 {
            assert values.len() >= 1
        }
    }
}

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
    /// Reserve the next custodial key epoch for the grant's space.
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

enum AuthzClusterServiceAccountPermission {
    View@1
    Manage@2
    RunAs@3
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

enum AuthzDomainAllocationPermission { View@1 | Manage@2 }

enum AuthzClusterPermission {
    /// the settings, the node profiles, the Nix store resets and the counts
    /// of the state page, the backup status and the archive status
    View@1
    /// change the settings, write a node profile and assign it to a node,
    /// reset a Nix store
    Configure@2
}

enum AuthzUserPermission { View@1 }

/// A cluster admin is an approved user with cluster_access.manage.
/// An agent also needs delegated authority. Manage governs cluster
/// grants, invitations, approval, rejection and user recovery.
enum AuthzClusterAccessPermission { View@1 | Manage@2 }

enum AuthzSpaceAccessPermission { View@1 | Manage@2 }

/// Rotate the ingress and leader custodial keys and the guard key.
enum AuthzClusterCustodyPermission { Rotate@1 }

enum AuthzClusterSourcePermission { View@1 | Manage@2 }

enum AuthzSpaceSourcePermission { View@1 | Manage@2 }

/// Use a local source or one made available by its cluster owner.
enum AuthzSourcePermission { Use@1 }

/// Appoint a space administrator through an explicit SpaceGrant.
enum AuthzSpaceAdministrationPermission { Recover@1 }
