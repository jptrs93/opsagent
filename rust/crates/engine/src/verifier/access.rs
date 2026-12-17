//! The grants, templates, policies and deployment dependency declarations
//! are all public. Resolve them against the pre-write state, including denies.
use super::proof::require;
use super::*;
use crate::permissions::{Permissions, Subject, Write, grants};
use datamodel::block::MutationKind::*;

impl CoreVerifier {
    pub(super) fn series_values(&self, s: u32) -> impl Iterator<Item = &Value> {
        self.rows
            .range((s, 0)..=(s, u64::MAX))
            .filter_map(|(_, r)| r.value.as_ref())
    }

    pub(super) fn permissions(&self, subject: Subject, delegated: bool) -> Result<Permissions> {
        let mut rules = vec![];
        for value in self.series_values(GRANT) {
            let Value::Whole(Entity::AuthzGrant(g)) = value else {
                unreachable!()
            };
            let applies = match (subject, &g.users) {
                (Subject::User(id), AuthzGrantUsers::AuthzAllUsers(a)) => {
                    !a.excluding.contains(&id)
                }
                (Subject::User(id), AuthzGrantUsers::AuthzExactUsers(a)) => a.users.contains(&id),
                (Subject::ServiceAccount(id), AuthzGrantUsers::AuthzExactServiceAccounts(a)) => {
                    a.service_accounts.contains(&id)
                }
                _ => false,
            };
            if !applies || g.disabled {
                continue;
            }
            match &g.grant {
                AuthzGrantGrant::AuthzRules(r) => rules.extend_from_slice(&r.rules),
                AuthzGrantGrant::AuthzTemplateGrant(t) => {
                    let Value::Whole(Entity::AuthzGrantTemplate(template)) =
                        self.get((GRANT_TEMPLATE, t.template_id))?
                    else {
                        unreachable!()
                    };
                    rules.extend(grants::expand(template, t)?);
                }
            }
        }
        Permissions::resolved(subject, delegated, rules, |id| {
            Ok(self.deployment(id)?.space_id.0)
        })
    }

    fn can_run(&self, node: &public::Node, space: SpaceNumber) -> bool {
        let mut allowed = false;
        for v in self.series_values(NODE_ACCESS_POLICY) {
            let Value::Whole(Entity::NodeAccessPolicy(p)) = v else {
                unreachable!()
            };
            if !p.disabled {
                match crate::policies::public_run_decision(p, node, space) {
                    Some(false) => return false,
                    Some(true) => allowed = true,
                    None => {}
                }
            }
        }
        allowed
    }

    fn can_publish(&self, space: SpaceNumber, name: &Hostname) -> bool {
        let mut allowed = false;
        for v in self.series_values(SPACE_DOMAIN_POLICY) {
            let Value::Whole(Entity::SpaceDomainPolicy(p)) = v else {
                unreachable!()
            };
            if !p.disabled && crate::policies::matches_domain(p, space, name) {
                if p.rule.effect == SpaceDomainEffect::Deny {
                    return false;
                }
                allowed = true;
            }
        }
        allowed
    }

    pub(super) fn check_policy(&self, key: Key) -> Result<()> {
        let Some(value) = self.rows[&key].value.as_ref() else {
            return Ok(());
        };
        match value {
            Value::Deployment(d) => {
                let Value::Node(n) = self.get((NODE, deployments::host(d)))? else {
                    unreachable!()
                };
                require(self.can_run(n, d.space_id))
            }
            Value::Whole(Entity::Ingress(i)) => {
                let d = self.deployment(i.deployment_id().ok_or(Error::Malformed)?)?;
                require(self.can_publish(d.space_id, &i.hostname))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn check_policies(&self, changes: &BTreeSet<Key>) -> Result<()> {
        let placement = changes.iter().any(|k| k.0 == NODE_ACCESS_POLICY);
        let domain = changes.iter().any(|k| k.0 == SPACE_DOMAIN_POLICY);
        for &k in changes {
            self.check_policy(k)?;
        }
        for (s, changed) in [(DEPLOYMENT, placement), (INGRESS, domain)] {
            if changed {
                for (&k, _) in self.rows.range((s, 0)..=(s, u64::MAX)) {
                    self.check_policy(k)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn authorized_change(&self, p: &Permissions, m: &CoreMutation) -> Result<()> {
        let h = &m.header;
        let key = (h.entity_type, h.entity_id);
        let id = h.entity_id;
        let write = match h.kind {
            Create => Write::Create,
            Update => Write::Update,
            Delete => Write::Delete,
            Clone => return Err(Error::Denied),
        };
        let before = if h.kind == Create {
            None
        } else {
            Some(self.get(key)?)
        };
        let after = m
            .unredacted
            .as_deref()
            .map(|b| Value::decode(key.0, b))
            .transpose()?;
        let existing = before.is_some();
        let target = before.or(after.as_ref()).ok_or(Error::Malformed)?;
        require(match target {
            Value::Whole(Entity::Space(_)) => p.space(AuthzSpacePermission::Manage),
            Value::Whole(Entity::AuthzGrant(g)) => {
                g.builtin == AuthzGrantBuiltin::None
                    && !matches!(&after,Some(Value::Whole(Entity::AuthzGrant(g))) if g.builtin!=AuthzGrantBuiltin::None)
                    && (!existing || p.access(AuthzAccessPermission::View))
                    && p.access(AuthzAccessPermission::Write)
            }
            Value::Whole(Entity::AuthzGrantTemplate(t)) => {
                !t.builtin
                    && !matches!(&after,Some(Value::Whole(Entity::AuthzGrantTemplate(t))) if t.builtin)
                    && p.access(AuthzAccessPermission::Write)
            }
            Value::Whole(Entity::ServiceAccount(_)) => {
                use AuthzServiceAccountPermission as P;
                (!existing || p.service_account(P::View, Some(id)))
                    && p.service_account(P::Manage, existing.then_some(id))
            }
            Value::Whole(Entity::NodeAccessPolicy(_)) => {
                (!existing || p.node_access_policy(AuthzNodeAccessPolicyPermission::View))
                    && p.node_access_policy(AuthzNodeAccessPolicyPermission::Manage)
            }
            Value::Whole(Entity::SpaceDomainPolicy(_)) => {
                (!existing || p.space_domain_policy(AuthzSpaceDomainPolicyPermission::View))
                    && p.space_domain_policy(AuthzSpaceDomainPolicyPermission::Manage)
            }
            Value::Whole(Entity::NetworkPolicy(_)) => {
                (!existing || p.network_policy(AuthzNetworkPolicyPermission::View))
                    && p.network_policy(AuthzNetworkPolicyPermission::Manage)
            }
            Value::NodeProfile(_) | Value::SystemConfig(_) => {
                (!existing || p.cluster(AuthzClusterPermission::View))
                    && p.cluster(AuthzClusterPermission::Configure)
            }
            Value::NodeInvite(_) => p.node(AuthzNodePermission::Enrol),
            Value::UserInvite(_) | Value::UserRecovery(_) => p.is_cluster_admin(),
            Value::Node(n) => {
                use AuthzNodePermission as P;
                use NodeLifecycleStatus::*;
                let Some(Value::Node(new)) = &after else {
                    return Err(Error::Denied);
                };
                let visible = p.node(P::View)
                    || self.series_values(SPACE).any(|v| {
                        let Value::Whole(Entity::Space(s)) = v else {
                            unreachable!()
                        };
                        p.views_deployments_in(s.id.0) && self.can_run(n, s.id)
                    });
                visible
                    && p.node(match (n.status, new.status) {
                        (EnrollmentRequested, to) if to != EnrollmentRequested => P::Enrol,
                        (from, MemberEvicted) if from != MemberEvicted => P::Evict,
                        _ => P::Update,
                    })
                    && ((new.release == n.release && new.proxy() == n.proxy())
                        || p.node(P::Upgrade))
                    && (new.profile == n.profile || p.cluster(AuthzClusterPermission::Configure))
            }
            Value::PlainValue(v) => p.plain_value_write(write, v.space_id.0),
            Value::VaultDirectory(v) => {
                p.plain_value_write(write, v.space_id.0)
                    || p.secret_write(write, Some(v.space_id.0))
            }
            Value::Secret(v) => p.secret_write(write, v.space_id.map(|s| s.0)),
            Value::Asset(v) => p.asset_write(write, v.space_id.0),
            Value::AssetDirectory(v) => p.asset_write(write, v.space_id.0),
            Value::Deployment(d) => {
                use AuthzDeploymentPermission as P;
                let space = d.space_id.0;
                if let Some(Value::Deployment(new)) = &after {
                    p.visible_features(existing.then_some(d.as_ref()), new)?;
                    for r in &new.dependencies.secrets {
                        self.secret_view(p, r.secret_id)?;
                    }
                    for r in &new.dependencies.plain_values {
                        let Value::PlainValue(v) = self.get((PLAIN_VALUE, r.plain_value_id))?
                        else {
                            unreachable!()
                        };
                        require(p.plain_value(AuthzPlainValuePermission::View, v.space_id.0))?;
                    }
                    for r in &new.dependencies.assets {
                        let Value::Asset(v) = self.get((ASSET, r.asset_id))? else {
                            unreachable!()
                        };
                        require(p.asset(AuthzAssetPermission::View, v.space_id.0))?;
                    }
                }
                (!existing || p.deployment(P::View, space, Some(id)))
                    && p.deployment(
                        if h.kind == Delete {
                            P::Delete
                        } else {
                            P::Write
                        },
                        space,
                        existing.then_some(id),
                    )
            }
            Value::Whole(Entity::Ingress(_)) => {
                for v in before.into_iter().chain(after.as_ref()) {
                    let Value::Whole(Entity::Ingress(i)) = v else {
                        return Err(Error::Malformed);
                    };
                    let id = i.deployment_id().ok_or(Error::Malformed)?;
                    p.ingress_in(i, self.deployment(id)?.space_id, id)?;
                }
                if let Some(Value::Whole(Entity::Ingress(i))) = &after
                    && let Some(r) = i.certificate_secret()
                {
                    self.secret_view(p, r.secret_id)?;
                }
                true
            }
            _ => false,
        })
    }

    pub(super) fn secret_view(&self, p: &Permissions, id: u64) -> Result<()> {
        let Value::Secret(v) = self.get((SECRET, id))? else {
            unreachable!()
        };
        require(p.secret(AuthzSecretPermission::View, v.space_id.map(|s| s.0)))
    }
}
