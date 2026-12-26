//! Grants, grant templates and policies in the new shapes.
use crate::{
    Result,
    convert::Converter,
    schema::{self as old},
};
use datamodel::entities::core::*;

/// The permissions of one kind, each by its name.
macro_rules! permissions {
    ($function:ident, $kind:ident { $($name:ident),+ $(,)? }) => {
        fn $function(stated: &[i32]) -> Result<Vec<$kind>> {
            stated
                .iter()
                .map(|p| match old::$kind::try_from(*p) {
                    $(Ok(old::$kind::$name) => Ok($kind::$name),)+
                    _ => Err(format!(concat!(stringify!($kind), " {}"), p).into()),
                })
                .collect()
        }
    };
}

permissions!(
    deployment_permissions,
    AuthzDeploymentPermission {
        View,
        ViewLogs,
        Write,
        Delete,
        UseHostMounts,
        UseHostNetwork,
        UsePrivilegedPorts,
    }
);
permissions!(
    secret_permissions,
    AuthzSecretPermission {
        View,
        Reveal,
        Write,
        Delete
    }
);
permissions!(
    plain_value_permissions,
    AuthzPlainValuePermission {
        View,
        Write,
        Delete
    }
);
permissions!(
    asset_permissions,
    AuthzAssetPermission {
        View,
        Write,
        Delete
    }
);
permissions!(
    network_policy_permissions,
    AuthzNetworkPolicyPermission { View, Manage }
);
permissions!(
    service_account_permissions,
    AuthzServiceAccountPermission {
        View,
        Manage,
        RunAs
    }
);
permissions!(
    node_permissions,
    AuthzNodePermission {
        View,
        ViewLogs,
        Enrol,
        Update,
        Evict,
        Upgrade,
    }
);
permissions!(space_permissions, AuthzSpacePermission { Manage });
permissions!(
    node_access_policy_permissions,
    AuthzNodeAccessPolicyPermission { View, Manage }
);
permissions!(
    space_domain_policy_permissions,
    AuthzSpaceDomainPolicyPermission { View, Manage }
);
permissions!(
    cluster_permissions,
    AuthzClusterPermission { View, Configure }
);
permissions!(user_permissions, AuthzUserPermission { View });
permissions!(access_permissions, AuthzAccessPermission { View, Write });
permissions!(node_run_permissions, NodePermission { RunDeployments });

enum Spaces {
    Values(AuthzSpaceValues),
    All,
}

fn space_values(v: old::AuthzSpaceValues) -> AuthzSpaceValues {
    AuthzSpaceValues {
        values: v.values.into_iter().map(SpaceNumber).collect(),
    }
}

fn spaces(scope: Option<old::AuthzSpaceScope>) -> Result<Spaces> {
    let scope = scope.ok_or("a rule of no spaces")?;
    if scope.all_spaces {
        return Ok(Spaces::All);
    }
    let exact = scope.exact_spaces.ok_or("a rule of no spaces")?;
    Ok(Spaces::Values(AuthzSpaceValues {
        values: exact.values.into_iter().map(SpaceNumber).collect(),
    }))
}

/// A scope of spaces in each union that holds one.
macro_rules! of_spaces {
    ($union:ident, $spaces:expr) => {
        match $spaces {
            Spaces::Values(v) => $union::AuthzSpaceValues(v),
            Spaces::All => $union::AuthzAllSpaces(AuthzAllSpaces {}),
        }
    };
}

/// The scope of a template rule: an argument, or the spaces of a rule.
macro_rules! of_template_spaces {
    ($union:ident, $scope:expr) => {{
        use old::authz_template_space_scope::Value;
        match $scope.and_then(|s| s.value) {
            Some(Value::Argument(a)) => $union::AuthzArgument(argument(a)),
            Some(Value::Spaces(s)) => of_spaces!($union, spaces(Some(s))?),
            None => return Err("a template rule of no spaces".into()),
        }
    }};
}

fn argument(a: old::AuthzArgument) -> AuthzArgument {
    AuthzArgument {
        argument_id: PositiveU32(a.argument_id),
    }
}

enum Effect {
    Allow(AuthzAllow),
    Deny(AuthzDeny),
}

fn effect(e: Option<old::AuthzEffect>) -> Result<Effect> {
    use old::authz_effect::Value;
    Ok(match e.and_then(|e| e.value) {
        Some(Value::Allow(a)) => Effect::Allow(AuthzAllow {
            delegation_allowed: a.delegation_allowed,
        }),
        Some(Value::Deny(d)) => Effect::Deny(AuthzDeny {
            delegated_only: d.delegated_only,
        }),
        None => return Err("a rule of no effect".into()),
    })
}

fn rule(r: old::AuthzRule) -> Result<AuthzRule> {
    use old::authz_rule_kind::Value;
    let kind = match r.kind.and_then(|k| k.value).ok_or("a rule of no kind")? {
        Value::Deployment(d) => {
            use old::authz_deployment_scope::Value as Scope;
            AuthzRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
                permissions: deployment_permissions(&d.permissions)?,
                scope: match d.scope.and_then(|s| s.value) {
                    Some(Scope::Spaces(s)) => {
                        of_spaces!(AuthzDeploymentRuleScope, spaces(Some(s))?)
                    }
                    Some(Scope::Deployments(v)) => {
                        AuthzDeploymentRuleScope::AuthzDeploymentValues(AuthzDeploymentValues {
                            values: v.values,
                        })
                    }
                    None => return Err("a deployment rule of no scope".into()),
                },
            })
        }
        Value::Secret(v) => AuthzRuleKind::AuthzSecretRule(AuthzSecretRule {
            permissions: secret_permissions(&v.permissions)?,
            spaces: of_spaces!(AuthzSecretRuleSpaces, spaces(v.spaces)?),
        }),
        Value::PlainValue(v) => AuthzRuleKind::AuthzPlainValueRule(AuthzPlainValueRule {
            permissions: plain_value_permissions(&v.permissions)?,
            spaces: of_spaces!(AuthzPlainValueRuleSpaces, spaces(v.spaces)?),
        }),
        Value::Asset(v) => AuthzRuleKind::AuthzAssetRule(AuthzAssetRule {
            permissions: asset_permissions(&v.permissions)?,
            spaces: of_spaces!(AuthzAssetRuleSpaces, spaces(v.spaces)?),
        }),
        Value::ServiceAccount(v) => {
            AuthzRuleKind::AuthzServiceAccountRule(AuthzServiceAccountRule {
                permissions: service_account_permissions(&v.permissions)?,
                service_accounts: match v.service_accounts {
                    Some(accounts) => {
                        AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(
                            AuthzServiceAccountValues {
                                values: accounts.values,
                            },
                        )
                    }
                    None => AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(
                        AuthzAllServiceAccounts {},
                    ),
                },
            })
        }
        Value::NetworkPolicy(v) => {
            AuthzRuleKind::AuthzNetworkPolicyRule(shared::network_policy(v)?)
        }
        Value::Node(v) => AuthzRuleKind::AuthzNodeRule(shared::node(v)?),
        Value::Space(v) => AuthzRuleKind::AuthzSpaceRule(shared::space(v)?),
        Value::NodeAccessPolicy(v) => {
            AuthzRuleKind::AuthzNodeAccessPolicyRule(shared::node_access_policy(v)?)
        }
        Value::SpaceDomainPolicy(v) => {
            AuthzRuleKind::AuthzSpaceDomainPolicyRule(shared::space_domain_policy(v)?)
        }
        Value::Cluster(v) => AuthzRuleKind::AuthzClusterRule(shared::cluster(v)?),
        Value::User(v) => AuthzRuleKind::AuthzUserRule(shared::user(v)?),
        Value::Access(v) => AuthzRuleKind::AuthzAccessRule(shared::access(v)?),
    };
    Ok(AuthzRule {
        effect: match effect(r.effect)? {
            Effect::Allow(a) => AuthzRuleEffect::AuthzAllow(a),
            Effect::Deny(d) => AuthzRuleEffect::AuthzDeny(d),
        },
        kind,
    })
}

/// The rules with no scope, which a grant and a template state alike.
mod shared {
    use super::*;

    pub(super) fn network_policy(v: old::AuthzNetworkPolicyRule) -> Result<AuthzNetworkPolicyRule> {
        Ok(AuthzNetworkPolicyRule {
            permissions: network_policy_permissions(&v.permissions)?,
        })
    }

    pub(super) fn node(v: old::AuthzNodeRule) -> Result<AuthzNodeRule> {
        Ok(AuthzNodeRule {
            permissions: node_permissions(&v.permissions)?,
        })
    }

    pub(super) fn space(v: old::AuthzSpaceRule) -> Result<AuthzSpaceRule> {
        Ok(AuthzSpaceRule {
            permissions: space_permissions(&v.permissions)?,
        })
    }

    pub(super) fn node_access_policy(
        v: old::AuthzNodeAccessPolicyRule,
    ) -> Result<AuthzNodeAccessPolicyRule> {
        Ok(AuthzNodeAccessPolicyRule {
            permissions: node_access_policy_permissions(&v.permissions)?,
        })
    }

    pub(super) fn space_domain_policy(
        v: old::AuthzSpaceDomainPolicyRule,
    ) -> Result<AuthzSpaceDomainPolicyRule> {
        Ok(AuthzSpaceDomainPolicyRule {
            permissions: space_domain_policy_permissions(&v.permissions)?,
        })
    }

    pub(super) fn cluster(v: old::AuthzClusterRule) -> Result<AuthzClusterRule> {
        Ok(AuthzClusterRule {
            permissions: cluster_permissions(&v.permissions)?,
        })
    }

    pub(super) fn user(v: old::AuthzUserRule) -> Result<AuthzUserRule> {
        Ok(AuthzUserRule {
            permissions: user_permissions(&v.permissions)?,
        })
    }

    pub(super) fn access(v: old::AuthzAccessRule) -> Result<AuthzAccessRule> {
        Ok(AuthzAccessRule {
            permissions: access_permissions(&v.permissions)?,
        })
    }
}

/// `admin` is a built-in admin template, whose allow rules of deployments
/// gain the management of ingress: the Go primary had no such permission
/// and let a deployment writer state the ingress.
fn template_rule(r: old::AuthzTemplateRule, admin: bool) -> Result<AuthzTemplateRule> {
    use old::authz_template_rule_kind::Value;
    let effect = effect(r.effect)?;
    let kind = match r.kind.and_then(|k| k.value).ok_or("a rule of no kind")? {
        Value::Deployment(d) => {
            use old::authz_template_deployment_scope::Value as Scope;
            let mut permissions = deployment_permissions(&d.permissions)?;
            if admin && matches!(&effect, Effect::Allow(a) if !a.delegation_allowed) {
                permissions.push(AuthzDeploymentPermission::ManageIngress);
            }
            AuthzTemplateRuleKind::AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule {
                permissions,
                scope: match d.scope.and_then(|s| s.value) {
                    Some(Scope::Argument(a)) => {
                        AuthzDeploymentTemplateRuleScope::AuthzArgument(argument(a))
                    }
                    Some(Scope::Spaces(s)) => {
                        of_spaces!(AuthzDeploymentTemplateRuleScope, spaces(Some(s))?)
                    }
                    Some(Scope::Deployments(v)) => {
                        AuthzDeploymentTemplateRuleScope::AuthzDeploymentValues(
                            AuthzDeploymentValues { values: v.values },
                        )
                    }
                    None => return Err("a deployment rule of no scope".into()),
                },
            })
        }
        Value::Secret(v) => {
            AuthzTemplateRuleKind::AuthzSecretTemplateRule(AuthzSecretTemplateRule {
                permissions: secret_permissions(&v.permissions)?,
                spaces: of_template_spaces!(AuthzSecretTemplateRuleSpaces, v.spaces),
            })
        }
        Value::PlainValue(v) => {
            AuthzTemplateRuleKind::AuthzPlainValueTemplateRule(AuthzPlainValueTemplateRule {
                permissions: plain_value_permissions(&v.permissions)?,
                spaces: of_template_spaces!(AuthzPlainValueTemplateRuleSpaces, v.spaces),
            })
        }
        Value::Asset(v) => AuthzTemplateRuleKind::AuthzAssetTemplateRule(AuthzAssetTemplateRule {
            permissions: asset_permissions(&v.permissions)?,
            spaces: of_template_spaces!(AuthzAssetTemplateRuleSpaces, v.spaces),
        }),
        Value::ServiceAccount(v) => {
            use AuthzServiceAccountTemplateRuleServiceAccounts as Accounts;
            use old::authz_template_account_scope::Value as Scope;
            AuthzTemplateRuleKind::AuthzServiceAccountTemplateRule(
                AuthzServiceAccountTemplateRule {
                    permissions: service_account_permissions(&v.permissions)?,
                    service_accounts: match v.service_accounts.map(|s| s.value) {
                        None => Accounts::AuthzAllServiceAccounts(AuthzAllServiceAccounts {}),
                        Some(Some(Scope::Argument(a))) => Accounts::AuthzArgument(argument(a)),
                        Some(Some(Scope::ServiceAccounts(v))) => {
                            Accounts::AuthzServiceAccountValues(AuthzServiceAccountValues {
                                values: v.values,
                            })
                        }
                        Some(None) => return Err("a service account rule of no scope".into()),
                    },
                },
            )
        }
        Value::NetworkPolicy(v) => {
            AuthzTemplateRuleKind::AuthzNetworkPolicyRule(shared::network_policy(v)?)
        }
        Value::Node(v) => AuthzTemplateRuleKind::AuthzNodeRule(shared::node(v)?),
        Value::Space(v) => AuthzTemplateRuleKind::AuthzSpaceRule(shared::space(v)?),
        Value::NodeAccessPolicy(v) => {
            AuthzTemplateRuleKind::AuthzNodeAccessPolicyRule(shared::node_access_policy(v)?)
        }
        Value::SpaceDomainPolicy(v) => {
            AuthzTemplateRuleKind::AuthzSpaceDomainPolicyRule(shared::space_domain_policy(v)?)
        }
        Value::Cluster(v) => AuthzTemplateRuleKind::AuthzClusterRule(shared::cluster(v)?),
        Value::User(v) => AuthzTemplateRuleKind::AuthzUserRule(shared::user(v)?),
        Value::Access(v) => AuthzTemplateRuleKind::AuthzAccessRule(shared::access(v)?),
    };
    Ok(AuthzTemplateRule {
        effect: match effect {
            Effect::Allow(a) => AuthzTemplateRuleEffect::AuthzAllow(a),
            Effect::Deny(d) => AuthzTemplateRuleEffect::AuthzDeny(d),
        },
        kind,
    })
}

pub(crate) fn grant_source(s: Option<old::AuthzGrantSource>) -> Result<AuthzGrantGrant> {
    use old::{authz_argument_values::Value as Values, authz_grant_source::Value};
    Ok(
        match s.and_then(|s| s.value).ok_or("a grant of no source")? {
            Value::Rules(rules) => AuthzGrantGrant::AuthzRules(AuthzRules {
                rules: rules.rules.into_iter().map(rule).collect::<Result<_>>()?,
            }),
            Value::Template(t) => AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
                template_id: t.template_id,
                args: t
                    .args
                    .into_iter()
                    .map(|arg| {
                        Ok(AuthzArgumentBinding {
                            argument_id: PositiveU32(arg.argument_id),
                            values: match arg.values.and_then(|v| v.value) {
                                Some(Values::Spaces(v)) => {
                                    AuthzArgumentBindingValues::AuthzSpaceValues(space_values(v))
                                }
                                Some(Values::Deployments(v)) => {
                                    AuthzArgumentBindingValues::AuthzDeploymentValues(
                                        AuthzDeploymentValues { values: v.values },
                                    )
                                }
                                Some(Values::ServiceAccounts(v)) => {
                                    AuthzArgumentBindingValues::AuthzServiceAccountValues(
                                        AuthzServiceAccountValues { values: v.values },
                                    )
                                }
                                None => return Err("an argument of no values".into()),
                            },
                        })
                    })
                    .collect::<Result<_>>()?,
            }),
        },
    )
}

fn peer(p: Option<old::NetworkPolicyPeer>) -> Result<NetworkPolicyPeer> {
    use old::network_policy_peer_target::Value;
    Ok(NetworkPolicyPeer {
        target: match p.and_then(|p| p.target).and_then(|t| t.value) {
            Some(Value::Space(s)) => NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(s.space_id),
            }),
            Some(Value::Deployment(d)) => NetworkPolicyPeerTarget::DeploymentPeer(DeploymentPeer {
                deployment_id: d.deployment_id,
            }),
            None => return Err("a network policy of no peer".into()),
        },
    })
}

impl Converter<'_> {
    /// A policy names spaces or all of them. The Go primary could name all
    /// but some, which becomes the spaces of the cut that are not named.
    fn policy_spaces(&mut self, s: Option<old::AuthzSpaceSelector>) -> Result<Spaces> {
        let s = s.ok_or("a policy of no spaces")?;
        let excluded = s.all_spaces_excluding.as_ref().map(|l| l.values.as_slice());
        if let Some(excluded) = excluded.filter(|e| !e.is_empty()) {
            let values: Vec<_> = self
                .spaces
                .iter()
                .filter(|id| !excluded.contains(id))
                .map(|id| SpaceNumber(*id))
                .collect();
            if values.is_empty() || values.len() > 256 {
                return Err("the spaces a policy leaves out cannot be stated".into());
            }
            self.report.expanded_policies += 1;
            return Ok(Spaces::Values(AuthzSpaceValues { values }));
        }
        spaces(Some(old::AuthzSpaceScope {
            exact_spaces: s.exact_spaces,
            all_spaces: s.all_spaces_excluding.is_some(),
        }))
    }

    pub(crate) fn grant_template(
        &mut self,
        id: u64,
        t: old::AuthzGrantTemplate,
    ) -> Result<AuthzGrantTemplate> {
        let spec = t.spec.unwrap_or_default();
        let cluster_admin = t.builtin && t.name == "cluster_admin";
        let admin = cluster_admin || (t.builtin && t.name == "space_admin");
        let mut rules = spec
            .rules
            .into_iter()
            .map(|r| template_rule(r, admin))
            .collect::<Result<Vec<_>>>()?;
        if cluster_admin {
            rules.push(engine::builtin::custody_rotation());
        }
        Ok(AuthzGrantTemplate {
            id,
            name: Identifier(t.name),
            builtin: t.builtin,
            spec: AuthzGrantTemplateSpec {
                arguments: spec
                    .arguments
                    .into_iter()
                    .map(|a| {
                        Ok(AuthzTemplateArgument {
                            id: PositiveU32(a.id),
                            name: Identifier(a.name),
                            kind: match old::AuthzArgumentKind::try_from(a.kind) {
                                Ok(old::AuthzArgumentKind::Space) => AuthzArgumentKind::Space,
                                Ok(old::AuthzArgumentKind::Deployment) => {
                                    AuthzArgumentKind::Deployment
                                }
                                Ok(old::AuthzArgumentKind::ServiceAccount) => {
                                    AuthzArgumentKind::ServiceAccount
                                }
                                _ => return Err(format!("argument kind {}", a.kind).into()),
                            },
                        })
                    })
                    .collect::<Result<_>>()?,
                rules,
            },
        })
    }

    pub(crate) fn grant(&mut self, id: u64, g: old::AuthzGrant) -> Result<AuthzGrant> {
        let users = g.users.ok_or("a grant of no users")?;
        Ok(AuthzGrant {
            id,
            name: g.name.map(Identifier),
            disabled: g.disabled,
            builtin: match old::AuthzGrantBuiltin::try_from(g.builtin) {
                Ok(old::AuthzGrantBuiltin::None) => AuthzGrantBuiltin::None,
                Ok(old::AuthzGrantBuiltin::UserVisibility) => AuthzGrantBuiltin::UserVisibility,
                _ => return Err(format!("grant builtin {}", g.builtin).into()),
            },
            users: match (
                users.exact_users,
                users.exact_service_accounts,
                users.all_users_excluding,
            ) {
                (Some(l), None, None) => {
                    AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: l.values })
                }
                (None, Some(l), None) => {
                    AuthzGrantUsers::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
                        service_accounts: l.values,
                    })
                }
                (None, None, Some(l)) => AuthzGrantUsers::AuthzAllUsers(AuthzAllUsers {
                    excluding: l.values,
                }),
                _ => return Err("a grant states one selection of users".into()),
            },
            grant: grant_source(g.grant)?,
        })
    }

    pub(crate) fn network_policy(
        &mut self,
        id: u64,
        p: old::NetworkPolicy,
    ) -> Result<NetworkPolicy> {
        Ok(NetworkPolicy {
            id,
            action: match old::NetworkPolicyAction::try_from(p.action) {
                Ok(old::NetworkPolicyAction::Allow) => NetworkPolicyAction::Allow,
                _ => return Err(format!("network policy action {}", p.action).into()),
            },
            source: peer(p.source)?,
            destination: peer(p.destination)?,
            ports: p
                .ports
                .into_iter()
                .map(|port| {
                    let range = port.range.ok_or("a port match of no range")?;
                    Ok(NetPortMatch {
                        protocol: match old::NetProtocol::try_from(port.protocol) {
                            Ok(old::NetProtocol::Tcp) => NetProtocol::Tcp,
                            Ok(old::NetProtocol::Udp) => NetProtocol::Udp,
                            _ => return Err(format!("protocol {}", port.protocol).into()),
                        },
                        range: PortRange {
                            start: Port(range.start),
                            end: Port(range.end),
                        },
                    })
                })
                .collect::<Result<_>>()?,
        })
    }

    pub(crate) fn node_access_policy(
        &mut self,
        id: u64,
        p: old::NodeAccessPolicy,
    ) -> Result<NodeAccessPolicy> {
        use old::node_access_effect::Value as Effect;
        let nodes = p.nodes.ok_or("a node access policy of no nodes")?;
        let rule = p.rule.ok_or("a node access policy of no rule")?;
        let selector = rule.selector.ok_or("a node access policy of no selector")?;
        let permissions = selector
            .permissions
            .ok_or("a node access policy of no permissions")?;
        Ok(NodeAccessPolicy {
            id,
            name: Name(p.name),
            disabled: p.disabled,
            builtin: match old::NodeAccessBuiltin::try_from(p.builtin) {
                Ok(old::NodeAccessBuiltin::Default) => NodeAccessBuiltin::Default,
                _ => NodeAccessBuiltin::None,
            },
            nodes: match nodes.exact_nodes {
                Some(l) => NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: l.values }),
                None => NodeAccessPolicyNodes::AllNodes(AllNodes {
                    excluding: nodes.all_nodes_excluding.unwrap_or_default().values,
                }),
            },
            rule: NodeAccessRule {
                effect: match rule.effect.and_then(|e| e.value) {
                    Some(Effect::Allow(_)) => NodeAccessEffect::Allow,
                    _ => NodeAccessEffect::Deny,
                },
                selector: NodeAccessSelector {
                    permissions: match permissions.exact_permissions {
                        Some(l) => NodeAccessSelectorPermissions::ExactNodePermissions(
                            ExactNodePermissions {
                                permissions: node_run_permissions(&l.values)?,
                            },
                        ),
                        None => {
                            NodeAccessSelectorPermissions::AllNodePermissions(AllNodePermissions {
                                excluding: node_run_permissions(
                                    &permissions
                                        .all_permissions_excluding
                                        .unwrap_or_default()
                                        .values,
                                )?,
                            })
                        }
                    },
                    spaces: of_spaces!(
                        NodeAccessSelectorSpaces,
                        self.policy_spaces(selector.spaces)?
                    ),
                },
            },
        })
    }

    pub(crate) fn space_domain_policy(
        &mut self,
        id: u64,
        p: old::SpaceDomainPolicy,
    ) -> Result<SpaceDomainPolicy> {
        use old::space_domain_effect::Value as Effect;
        let rule = p.rule.ok_or("a space domain policy of no rule")?;
        let selector = rule
            .selector
            .ok_or("a space domain policy of no selector")?;
        let domains = selector
            .domains
            .ok_or("a space domain policy of no domains")?;
        let patterns = |l: old::DomainList| l.values.into_iter().map(DomainPattern).collect();
        Ok(SpaceDomainPolicy {
            id,
            name: Name(p.name),
            disabled: p.disabled,
            rule: SpaceDomainRule {
                effect: match rule.effect.and_then(|e| e.value) {
                    Some(Effect::Allow(_)) => SpaceDomainEffect::Allow,
                    _ => SpaceDomainEffect::Deny,
                },
                selector: SpaceDomainSelector {
                    spaces: of_spaces!(
                        SpaceDomainSelectorSpaces,
                        self.policy_spaces(selector.spaces)?
                    ),
                    domains: match domains.exact_domains {
                        Some(l) => SpaceDomainSelectorDomains::ExactDomains(ExactDomains {
                            domains: patterns(l),
                        }),
                        None => SpaceDomainSelectorDomains::AllDomains(AllDomains {
                            excluding: patterns(domains.all_domains_excluding.unwrap_or_default()),
                        }),
                    },
                },
            },
        })
    }
}
