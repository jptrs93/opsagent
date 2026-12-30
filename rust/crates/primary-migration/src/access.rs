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

permissions!(node_run_permissions, NodePermission { RunDeployments });

enum Spaces {
    Values(AuthzSpaceValues),
    All,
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

/// Only an unparameterised binding to the built-in cluster template
/// has a unique translation without a space assignment.
pub(crate) fn grant_source(s: Option<old::AuthzGrantSource>) -> Result<ClusterGrantTerms> {
    use old::authz_grant_source::Value;
    match s.and_then(|v| v.value) {
        Some(Value::Template(t)) if t.template_id == 1 && t.args.is_empty() => {
            Ok(ClusterGrantTerms {
                grant: ClusterGrantTermsGrant::ClusterGrantTemplateId(1),
            })
        }
        _ => Err("the legacy grant needs an explicit cluster or space binding".into()),
    }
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
    ) -> Result<datamodel::operations::Entity> {
        match (id, t.builtin, t.name.as_str()) {
            (1, true, "cluster_admin") => Ok(engine::builtin::cluster_admin().into()),
            (1, true, "space_admin") => Ok(engine::builtin::space_admin().into()),
            _ => Err("custom legacy template needs an explicit scope".into()),
        }
    }

    pub(crate) fn grant(&mut self, id: u64, g: old::AuthzGrant) -> Result<ClusterGrant> {
        if g.builtin == old::AuthzGrantBuiltin::UserVisibility as i32 && id == 1 && !g.disabled {
            return Ok(engine::builtin::user_visibility());
        }
        let users = g.users.ok_or("a grant of no users")?;
        Ok(ClusterGrant {
            id,
            name: g.name.map(Identifier),
            disabled: g.disabled,
            builtin: match old::AuthzGrantBuiltin::try_from(g.builtin) {
                Ok(old::AuthzGrantBuiltin::None) => ClusterGrantBuiltin::None,
                Ok(old::AuthzGrantBuiltin::UserVisibility) => ClusterGrantBuiltin::UserVisibility,
                _ => return Err(format!("grant builtin {}", g.builtin).into()),
            },
            subjects: match (
                users.exact_users,
                users.exact_service_accounts,
                users.all_users_excluding,
            ) {
                (Some(l), None, None) => {
                    ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: l.values })
                }
                (None, None, Some(l)) => ClusterGrantSubjects::AuthzAllUsers(AuthzAllUsers {
                    excluding: l.values,
                }),
                _ => return Err("a grant states one selection of users".into()),
            },
            terms: grant_source(g.grant)?,
        })
    }

    pub(crate) fn network_policy(
        &mut self,
        id: u64,
        p: old::NetworkPolicy,
    ) -> Result<NetworkPolicy> {
        let destination = peer(p.destination)?;
        let space_id = match destination.target {
            NetworkPolicyPeerTarget::SpacePeer(ref p) => p.space_id,
            _ if self.spaces.len() == 1 => SpaceNumber(self.spaces[0]),
            _ => return Err("cannot infer the owner of a legacy network policy".into()),
        };
        Ok(NetworkPolicy {
            space_id,
            id,
            action: match old::NetworkPolicyAction::try_from(p.action) {
                Ok(old::NetworkPolicyAction::Allow) => NetworkPolicyAction::Allow,
                _ => return Err(format!("network policy action {}", p.action).into()),
            },
            source: peer(p.source)?,
            destination,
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
    ) -> Result<DomainAllocation> {
        use old::space_domain_effect::Value as Effect;
        let rule = p.rule.ok_or("a space domain policy of no rule")?;
        let selector = rule
            .selector
            .ok_or("a space domain policy of no selector")?;
        let domains = selector
            .domains
            .ok_or("a space domain policy of no domains")?;
        let Spaces::Values(spaces) = self.policy_spaces(selector.spaces)? else {
            return Err("a shared domain policy cannot become an exclusive allocation".into());
        };
        let [space_id] = spaces.values.as_slice() else {
            return Err("domain allocation requires exactly one owner".into());
        };
        if p.disabled || !matches!(rule.effect.and_then(|e| e.value), Some(Effect::Allow(_))) {
            return Err("a disabled or negative policy cannot grant domain ownership".into());
        }
        let domains = domains
            .exact_domains
            .ok_or("domain allocation requires explicit names")?;
        Ok(DomainAllocation {
            id,
            space_id: *space_id,
            domains: domains.values.into_iter().map(DomainPattern).collect(),
        })
    }
}
