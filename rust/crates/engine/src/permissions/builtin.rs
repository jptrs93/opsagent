//! Built-in templates are immutable, bind independently and carry no
//! delegation. New permission families must be added explicitly.
use datamodel::entities::core::*;

pub fn cluster_admin() -> ClusterGrantTemplate {
    use ClusterRuleKind as K;
    let rules = [
        K::AuthzNodeRule(AuthzNodeRule {
            permissions: {
                use AuthzNodePermission::*;
                vec![View, ViewLogs, Enrol, Update, Evict, Upgrade]
            },
        }),
        K::AuthzSpaceRule(AuthzSpaceRule {
            permissions: vec![AuthzSpacePermission::Manage],
        }),
        K::AuthzNodeAccessPolicyRule(AuthzNodeAccessPolicyRule {
            permissions: {
                use AuthzNodeAccessPolicyPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzDomainAllocationRule(AuthzDomainAllocationRule {
            permissions: {
                use AuthzDomainAllocationPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzClusterRule(AuthzClusterRule {
            permissions: {
                use AuthzClusterPermission::*;
                vec![View, Configure]
            },
        }),
        K::AuthzUserRule(AuthzUserRule {
            permissions: vec![AuthzUserPermission::View],
        }),
        K::AuthzClusterAccessRule(AuthzClusterAccessRule {
            permissions: {
                use AuthzClusterAccessPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzClusterSourceRule(AuthzClusterSourceRule {
            permissions: {
                use AuthzClusterSourcePermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzClusterServiceAccountRule(AuthzClusterServiceAccountRule {
            permissions: {
                use AuthzClusterServiceAccountPermission::*;
                vec![View, Manage, RunAs]
            },
            targets: None,
        }),
        K::AuthzClusterCustodyRule(AuthzClusterCustodyRule {
            permissions: vec![AuthzClusterCustodyPermission::Rotate],
        }),
        K::AuthzSpaceAdministrationRule(AuthzSpaceAdministrationRule {
            permissions: vec![AuthzSpaceAdministrationPermission::Recover],
        }),
    ]
    .into_iter()
    .map(|kind| ClusterRule {
        effect: ClusterRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: false,
        }),
        kind,
    })
    .collect();
    ClusterGrantTemplate {
        id: 1,
        name: Identifier("cluster_admin".into()),
        builtin: ClusterTemplateBuiltin::ClusterAdmin,
        spec: ClusterRules { rules },
    }
}

pub fn space_admin() -> SpaceGrantTemplate {
    use SpaceRuleKind as K;
    let rules = [
        K::AuthzSpaceAccessRule(AuthzSpaceAccessRule {
            permissions: {
                use AuthzSpaceAccessPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzDeploymentRule(AuthzDeploymentRule {
            targets: None,
            permissions: {
                use AuthzDeploymentPermission::*;
                vec![View, ViewLogs, Write, Delete, ManageIngress]
            },
        }),
        K::AuthzSecretRule(AuthzSecretRule {
            permissions: {
                use AuthzSecretPermission::*;
                vec![View, Reveal, Write, Delete]
            },
        }),
        K::AuthzPlainValueRule(AuthzPlainValueRule {
            permissions: {
                use AuthzPlainValuePermission::*;
                vec![View, Write, Delete]
            },
        }),
        K::AuthzAssetRule(AuthzAssetRule {
            permissions: {
                use AuthzAssetPermission::*;
                vec![View, Write, Delete]
            },
        }),
        K::AuthzNetworkPolicyRule(AuthzNetworkPolicyRule {
            permissions: {
                use AuthzNetworkPolicyPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzServiceAccountRule(AuthzServiceAccountRule {
            targets: None,
            permissions: {
                use AuthzServiceAccountPermission::*;
                vec![View, Manage, RunAs]
            },
        }),
        K::AuthzSpaceSourceRule(AuthzSpaceSourceRule {
            permissions: {
                use AuthzSpaceSourcePermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzSourceRule(AuthzSourceRule {
            targets: None,
            permissions: vec![AuthzSourcePermission::Use],
        }),
    ]
    .into_iter()
    .map(|kind| SpaceRule {
        effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: false,
        }),
        kind,
    })
    .collect();
    SpaceGrantTemplate {
        id: 1,
        name: Identifier("space_admin".into()),
        builtin: SpaceTemplateBuiltin::SpaceAdmin,
        space_id: None,
        spec: SpaceRules { rules },
    }
}

pub fn user_visibility() -> ClusterGrant {
    ClusterGrant {
        id: 1,
        name: Some(Identifier("default_user_visibility".into())),
        disabled: false,
        builtin: ClusterGrantBuiltin::UserVisibility,
        subjects: ClusterGrantSubjects::AuthzAllUsers(AuthzAllUsers { excluding: vec![] }),
        terms: ClusterGrantTerms {
            grant: ClusterGrantTermsGrant::ClusterRules(ClusterRules {
                rules: vec![ClusterRule {
                    effect: ClusterRuleEffect::AuthzAllow(AuthzAllow {
                        delegation_allowed: true,
                    }),
                    kind: ClusterRuleKind::AuthzUserRule(AuthzUserRule {
                        permissions: vec![AuthzUserPermission::View],
                    }),
                }],
            }),
        },
    }
}
