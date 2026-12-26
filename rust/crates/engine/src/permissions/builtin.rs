//! The grant templates and the grant that every tenant starts with. Each lists
//! its permissions: a permission added to a kind later is in neither template
//! until it is added here.
use datamodel::entities::core::*;

#[derive(Clone)]
enum Spaces {
    All,
    Argument,
}

macro_rules! template_spaces {
    ($($ty:ident),+) => {
        $(impl From<Spaces> for $ty {
            fn from(spaces: Spaces) -> Self {
                match spaces {
                    Spaces::All => Self::AuthzAllSpaces(AuthzAllSpaces {}),
                    Spaces::Argument => Self::AuthzArgument(AuthzArgument {
                        argument_id: PositiveU32(1),
                    }),
                }
            }
        })+
    };
}

template_spaces!(
    AuthzDeploymentTemplateRuleScope,
    AuthzSecretTemplateRuleSpaces,
    AuthzPlainValueTemplateRuleSpaces,
    AuthzAssetTemplateRuleSpaces
);

fn every_space() -> Spaces {
    Spaces::All
}

fn allow(delegation_allowed: bool, kind: AuthzTemplateRuleKind) -> AuthzTemplateRule {
    AuthzTemplateRule {
        effect: AuthzTemplateRuleEffect::AuthzAllow(AuthzAllow { delegation_allowed }),
        kind,
    }
}

fn in_spaces(
    delegation_allowed: bool,
    spaces: Spaces,
    deployment: Vec<AuthzDeploymentPermission>,
    secret: Vec<AuthzSecretPermission>,
) -> Vec<AuthzTemplateRule> {
    use AuthzTemplateRuleKind as K;
    [
        K::AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule {
            permissions: deployment,
            scope: spaces.clone().into(),
        }),
        K::AuthzSecretTemplateRule(AuthzSecretTemplateRule {
            permissions: secret,
            spaces: spaces.clone().into(),
        }),
        K::AuthzPlainValueTemplateRule(AuthzPlainValueTemplateRule {
            permissions: {
                use AuthzPlainValuePermission::*;
                vec![View, Write, Delete]
            },
            spaces: spaces.clone().into(),
        }),
        K::AuthzAssetTemplateRule(AuthzAssetTemplateRule {
            permissions: {
                use AuthzAssetPermission::*;
                vec![View, Write, Delete]
            },
            spaces: spaces.into(),
        }),
    ]
    .into_iter()
    .map(|kind| allow(delegation_allowed, kind))
    .collect()
}

fn for_the_cluster() -> Vec<AuthzTemplateRule> {
    use AuthzTemplateRuleKind as K;
    [
        K::AuthzServiceAccountTemplateRule(AuthzServiceAccountTemplateRule {
            permissions: {
                use AuthzServiceAccountPermission::*;
                vec![View, Manage, RunAs]
            },
            service_accounts:
                AuthzServiceAccountTemplateRuleServiceAccounts::AuthzAllServiceAccounts(
                    AuthzAllServiceAccounts {},
                ),
        }),
        K::AuthzNetworkPolicyRule(AuthzNetworkPolicyRule {
            permissions: {
                use AuthzNetworkPolicyPermission::*;
                vec![View, Manage]
            },
        }),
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
        K::AuthzSpaceDomainPolicyRule(AuthzSpaceDomainPolicyRule {
            permissions: {
                use AuthzSpaceDomainPolicyPermission::*;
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
        K::AuthzAccessRule(AuthzAccessRule {
            permissions: {
                use AuthzAccessPermission::*;
                vec![View, Write]
            },
        }),
    ]
    .into_iter()
    .map(|kind| allow(false, kind))
    .collect()
}

// An agent session reads no logs, uses no host feature, and deletes and reveals no secret.
fn agent(spaces: Spaces) -> Vec<AuthzTemplateRule> {
    in_spaces(
        true,
        spaces,
        {
            use AuthzDeploymentPermission::*;
            vec![View, Write, Delete]
        },
        {
            use AuthzSecretPermission::*;
            vec![View, Write]
        },
    )
}

fn every_secret_permission() -> Vec<AuthzSecretPermission> {
    use AuthzSecretPermission::*;
    vec![View, Reveal, Write, Delete]
}

pub fn custody_rotation() -> AuthzTemplateRule {
    allow(
        false,
        AuthzTemplateRuleKind::AuthzCustodyTemplateRule(AuthzCustodyTemplateRule {
            permissions: vec![AuthzCustodyPermission::Rotate],
            spaces: AuthzCustodyTemplateRuleSpaces::AuthzClusterScope(AuthzClusterScope {}),
        }),
    )
}

pub fn templates() -> [AuthzGrantTemplate; 2] {
    let cluster_admin = [
        in_spaces(
            false,
            every_space(),
            {
                use AuthzDeploymentPermission::*;
                vec![
                    View,
                    ViewLogs,
                    Write,
                    Delete,
                    UseHostMounts,
                    UseHostNetwork,
                    UsePrivilegedPorts,
                    ManageIngress,
                ]
            },
            every_secret_permission(),
        ),
        for_the_cluster(),
        agent(every_space()),
        vec![custody_rotation()],
    ]
    .concat();
    let space_admin = [
        in_spaces(
            false,
            Spaces::Argument,
            {
                use AuthzDeploymentPermission::*;
                vec![View, ViewLogs, Write, Delete, ManageIngress]
            },
            every_secret_permission(),
        ),
        agent(Spaces::Argument),
    ]
    .concat();
    [
        AuthzGrantTemplate {
            id: 1,
            name: Identifier("cluster_admin".into()),
            builtin: true,
            spec: AuthzGrantTemplateSpec {
                arguments: vec![],
                rules: cluster_admin,
            },
        },
        AuthzGrantTemplate {
            id: 2,
            name: Identifier("space_admin".into()),
            builtin: true,
            spec: AuthzGrantTemplateSpec {
                arguments: vec![AuthzTemplateArgument {
                    id: PositiveU32(1),
                    name: Identifier("spaces".into()),
                    kind: AuthzArgumentKind::Space,
                }],
                rules: space_admin,
            },
        },
    ]
}

pub fn user_visibility() -> AuthzGrant {
    AuthzGrant {
        id: 1,
        name: Some(Identifier("default_user_visibility".into())),
        disabled: false,
        builtin: AuthzGrantBuiltin::UserVisibility,
        users: AuthzGrantUsers::AuthzAllUsers(AuthzAllUsers { excluding: vec![] }),
        grant: AuthzGrantGrant::AuthzRules(AuthzRules {
            rules: vec![AuthzRule {
                effect: AuthzRuleEffect::AuthzAllow(AuthzAllow {
                    delegation_allowed: true,
                }),
                kind: AuthzRuleKind::AuthzUserRule(AuthzUserRule {
                    permissions: vec![AuthzUserPermission::View],
                }),
            }],
        }),
    }
}
