use super::{State, Subject, grants::expand, index::GrantId};
use crate::Result;
use ClusterRuleKind as C;
use SpaceRuleKind as S;
use datamodel::{
    custody::Scope,
    entities::core::*,
    views::{Items, core::*},
};
use std::collections::BTreeMap;

pub(crate) enum Spaces<'a> {
    Listed(Items<'a, SpaceNumber>),
    All,
}

impl Spaces<'_> {
    pub(crate) fn include(&self, space: SpaceNumber) -> bool {
        match self {
            Self::Listed(values) => values.contains(&space),
            Self::All => true,
        }
    }
}

impl<'a> From<NodeAccessSelectorSpacesView<'a>> for Spaces<'a> {
    fn from(value: NodeAccessSelectorSpacesView<'a>) -> Self {
        match value {
            NodeAccessSelectorSpacesView::AuthzSpaceValues(v) => Self::Listed(v.values()),
            NodeAccessSelectorSpacesView::AuthzAllSpaces(_) => Self::All,
        }
    }
}

pub(super) fn gives_admin(rule: &ClusterRule) -> bool {
    matches!(rule.effect, ClusterRuleEffect::AuthzAllow(_))
        && matches!(&rule.kind, C::AuthzClusterAccessRule(r) if r.permissions.contains(&AuthzClusterAccessPermission::Manage))
}

/// A resolved view of enabled bindings at a single pre-write state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    subject: Subject,
    delegated: bool,
    cluster: Vec<ClusterRule>,
    spaces: BTreeMap<u64, Vec<SpaceRule>>,
}

impl Permissions {
    pub(super) fn load(state: &State<'_>, subject: Subject, delegated: bool) -> Result<Self> {
        let (engine, staged) = match state {
            State::Committed(e) => (*e, false),
            State::Writer(w) => (&*w.engine, true),
        };
        let index = &engine.indexes().laws.permissions;
        let all = matches!(subject, Subject::User(_)).then_some(Subject::AllUsers);
        let ids = std::iter::once(subject)
            .chain(all)
            .flat_map(|s| index.ids(s, staged));
        let mut cluster = vec![];
        let mut spaces = vec![];
        for id in ids {
            match id {
                GrantId::Cluster(id) => cluster.push(state.require_view::<ClusterGrant>(id)?),
                GrantId::Space(id) => spaces.push(state.require_view::<SpaceGrant>(id)?),
            }
        }
        Self::from_grants(
            subject,
            delegated,
            cluster.into_iter().map(Ok),
            spaces.into_iter().map(Ok),
            |id| state.require_view::<ClusterGrantTemplate>(id),
            |id| state.require_view::<SpaceGrantTemplate>(id),
        )
    }

    pub fn selects_cluster<B: AsRef<[u8]>>(&self, g: &ClusterGrantView<B>) -> bool {
        use ClusterGrantSubjectsView::*;
        match (self.subject, g.as_ref().subjects()) {
            (Subject::User(id), AuthzExactUsers(v)) => v.users().contains(&id),
            (Subject::User(id), AuthzAllUsers(v)) => !v.excluding().contains(&id),
            (Subject::ClusterServiceAccount(id), AuthzExactClusterServiceAccounts(v)) => {
                v.service_accounts().contains(&id)
            }
            _ => false,
        }
    }

    pub fn selects_space<B: AsRef<[u8]>>(&self, g: &SpaceGrantView<B>) -> bool {
        use SpaceGrantSubjectsView::*;
        match (self.subject, g.as_ref().subjects()) {
            (Subject::User(id), AuthzExactUsers(v)) => v.users().contains(&id),
            (Subject::User(id), AuthzAllUsers(v)) => !v.excluding().contains(&id),
            (Subject::ClusterServiceAccount(id), AuthzExactClusterServiceAccounts(v)) => {
                v.service_accounts().contains(&id)
            }
            (Subject::SpaceServiceAccount(id), AuthzExactServiceAccounts(v)) => {
                v.service_accounts().contains(&id)
            }
            _ => false,
        }
    }

    pub(crate) fn from_grants<B: AsRef<[u8]>>(
        subject: Subject,
        delegated: bool,
        cluster: impl Iterator<Item = Result<ClusterGrantView<B>>>,
        spaces: impl Iterator<Item = Result<SpaceGrantView<B>>>,
        cluster_template: impl Fn(u64) -> Result<ClusterGrantTemplateView<B>>,
        space_template: impl Fn(u64) -> Result<SpaceGrantTemplateView<B>>,
    ) -> Result<Self> {
        let mut p = Self {
            subject,
            delegated,
            cluster: vec![],
            spaces: BTreeMap::new(),
        };
        for g in cluster {
            let g = g?;
            let g = g.as_ref();
            if g.disabled() || !p.selects_cluster(&g) {
                continue;
            }
            let spec = match g.terms().grant() {
                ClusterGrantTermsGrantView::ClusterRules(r) => r.to_owned_record()?,
                ClusterGrantTermsGrantView::ClusterGrantTemplateId(id) => {
                    cluster_template(id)?.as_ref().spec().to_owned_record()?
                }
            };
            p.cluster.extend(spec.rules);
        }
        for g in spaces {
            let g = g?;
            let g = g.as_ref();
            if g.disabled() || !p.selects_space(&g) {
                continue;
            }
            let rules = match g.terms().grant() {
                SpaceGrantTermsGrantView::SpaceRules(r) => r.to_owned_record()?.rules,
                SpaceGrantTermsGrantView::SpaceTemplateBinding(b) => {
                    let template = space_template(b.template_id())?;
                    expand(
                        template.as_ref().spec().to_owned_record()?,
                        &b.to_owned_record()?,
                    )
                }
            };
            p.spaces.entry(g.space_id().0).or_default().extend(rules);
        }
        Ok(p)
    }

    fn cluster_holds(&self, mut allowed: bool, covers: impl Fn(&C) -> bool) -> bool {
        for r in &self.cluster {
            if covers(&r.kind) {
                match &r.effect {
                    ClusterRuleEffect::AuthzDeny(d) if self.delegated || !d.delegated_only => {
                        return false;
                    }
                    ClusterRuleEffect::AuthzAllow(a) if !self.delegated || a.delegation_allowed => {
                        allowed = true
                    }
                    _ => {}
                }
            }
        }
        allowed
    }

    fn rules(&self, space: u64) -> &[SpaceRule] {
        self.spaces.get(&space).map_or(&[], Vec::as_slice)
    }

    fn space_holds(&self, space: u64, mut allowed: bool, covers: impl Fn(&S) -> bool) -> bool {
        for r in self.rules(space) {
            if covers(&r.kind) {
                match &r.effect {
                    SpaceRuleEffect::AuthzDeny(d) if self.delegated || !d.delegated_only => {
                        return false;
                    }
                    SpaceRuleEffect::AuthzAllow(a) if !self.delegated || a.delegation_allowed => {
                        allowed = true
                    }
                    _ => {}
                }
            }
        }
        allowed
    }

    pub fn cluster(&self, p: AuthzClusterPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzClusterRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn cluster_access(&self, p: AuthzClusterAccessPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzClusterAccessRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn user(&self, p: AuthzUserPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzUserRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn node(&self, p: AuthzNodePermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzNodeRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn node_access_policy(&self, p: AuthzNodeAccessPolicyPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzNodeAccessPolicyRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn space(&self, p: AuthzSpacePermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzSpaceRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn domain_allocation(&self, p: AuthzDomainAllocationPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzDomainAllocationRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn cluster_source(&self, p: AuthzClusterSourcePermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzClusterSourceRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn cluster_custody(&self, p: AuthzClusterCustodyPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzClusterCustodyRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn space_administration(&self, p: AuthzSpaceAdministrationPermission) -> bool {
        self.cluster_holds(
            false,
            |k| matches!(k, C::AuthzSpaceAdministrationRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn plain_value(&self, p: AuthzPlainValuePermission, space: u64) -> bool {
        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzPlainValueRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn asset(&self, p: AuthzAssetPermission, space: u64) -> bool {
        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzAssetRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn space_access(&self, p: AuthzSpaceAccessPermission, space: u64) -> bool {
        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzSpaceAccessRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn network_policy(&self, p: AuthzNetworkPolicyPermission, space: u64) -> bool {
        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzNetworkPolicyRule(r) if r.permissions.contains(&p)),
        )
    }
    pub fn space_source(&self, p: AuthzSpaceSourcePermission, space: u64) -> bool {
        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzSpaceSourceRule(r) if r.permissions.contains(&p)),
        )
    }
    /// No space: a system secret, under the permissions of the cluster.
    pub fn secret(&self, permission: AuthzSecretPermission, space: Option<u64>) -> bool {
        let Some(space) = space else {
            use AuthzSecretPermission::*;
            return match permission {
                View => self.cluster(AuthzClusterPermission::View),
                Reveal | Write | Delete => self.cluster(AuthzClusterPermission::Configure),
            };
        };

        self.space_holds(
            space,
            false,
            |k| matches!(k, S::AuthzSecretRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn custody(&self, p: AuthzCustodyPermission, scope: Scope) -> bool {
        match scope {
            Scope::Space(id) => self.space_holds(
                id.0,
                false,
                |k| matches!(k, S::AuthzCustodyRule(r) if r.permissions.contains(&p)),
            ),
            Scope::Leader | Scope::Ingress => {
                self.cluster_custody(AuthzClusterCustodyPermission::Rotate)
            }
        }
    }

    pub fn cluster_service_account(
        &self,
        p: AuthzClusterServiceAccountPermission,
        id: Option<u64>,
    ) -> bool {
        let own = p == AuthzClusterServiceAccountPermission::View
            && id.is_some_and(|id| self.subject == Subject::ClusterServiceAccount(id));
        self.cluster_holds(own, |kind| {
            let C::AuthzClusterServiceAccountRule(r) = kind else {
                return false;
            };
            r.permissions.contains(&p)
                && r.targets
                    .as_ref()
                    .is_none_or(|v| id.is_some_and(|id| v.values.contains(&id)))
        })
    }

    pub fn service_account(
        &self,
        p: AuthzServiceAccountPermission,
        space: u64,
        id: Option<u64>,
    ) -> bool {
        use AuthzServiceAccountPermission::*;
        let own = id.is_some_and(|id| self.subject == Subject::SpaceServiceAccount(id))
            && matches!(p, View | RunAs);
        self.space_holds(space, own, |kind| {
            let S::AuthzServiceAccountRule(r) = kind else {
                return false;
            };
            r.permissions.contains(&p)
                && r.targets
                    .as_ref()
                    .is_none_or(|v| id.is_some_and(|id| v.values.contains(&id)))
        })
    }

    pub fn deployment(&self, p: AuthzDeploymentPermission, space: u64, id: Option<u64>) -> bool {
        self.space_holds(space, false, |kind| {
            let S::AuthzDeploymentRule(r) = kind else {
                return false;
            };
            r.permissions.contains(&p)
                && r.targets
                    .as_ref()
                    .is_none_or(|v| id.is_some_and(|id| v.values.contains(&id)))
        })
    }

    pub fn source(&self, p: AuthzSourcePermission, space: u64, id: u64) -> bool {
        self.source_target(p, space, Some(id))
    }

    fn source_target(&self, p: AuthzSourcePermission, space: u64, id: Option<u64>) -> bool {
        self.space_holds(space, false, |kind| {
            let S::AuthzSourceRule(r) = kind else {
                return false;
            };
            r.permissions.contains(&p)
                && r.targets
                    .as_ref()
                    .is_none_or(|v| id.is_some_and(|id| v.values.contains(&id)))
        })
    }

    pub(super) fn manages_access(&self, space: Option<SpaceNumber>, existing: bool) -> bool {
        if !matches!(self.subject, Subject::User(_)) {
            return false;
        }
        match space {
            Some(s) => {
                self.space_access(AuthzSpaceAccessPermission::Manage, s.0)
                    && (!existing || self.space_access(AuthzSpaceAccessPermission::View, s.0))
            }
            None => {
                self.cluster_access(AuthzClusterAccessPermission::Manage)
                    && (!existing || self.cluster_access(AuthzClusterAccessPermission::View))
            }
        }
    }

    pub fn can_recover_space(&self) -> bool {
        !self.delegated
            && matches!(self.subject, Subject::User(_))
            && self.space_administration(AuthzSpaceAdministrationPermission::Recover)
    }

    pub(super) fn recovers_space(&self, g: &SpaceGrantView) -> bool {
        let SpaceGrantTermsGrantView::SpaceTemplateBinding(binding) = g.terms().grant() else {
            return false;
        };
        self.can_recover_space()
            && !g.disabled()
            && matches!(g.subjects(), SpaceGrantSubjectsView::AuthzExactUsers(u) if u.users().len() == 1)
            && binding.template_id() == 1
            && binding.deployments().is_none()
            && binding.service_accounts().is_none()
            && binding.sources().is_none()
    }

    pub fn is_cluster_admin(&self) -> bool {
        matches!(self.subject, Subject::User(_))
            && self.cluster_access(AuthzClusterAccessPermission::Manage)
    }

    pub fn space_visible(&self, space: u64) -> bool {
        self.space(AuthzSpacePermission::Manage)
            || self.can_recover_space()
            || self.rules(space).iter().any(|r| {
                if !matches!(r.effect, SpaceRuleEffect::AuthzAllow(_)) {
                    return false;
                }
                match &r.kind {
                    S::AuthzPlainValueRule(r) => {
                        r.permissions.iter().any(|&p| self.plain_value(p, space))
                    }
                    S::AuthzAssetRule(r) => r.permissions.iter().any(|&p| self.asset(p, space)),
                    S::AuthzSpaceAccessRule(r) => {
                        r.permissions.iter().any(|&p| self.space_access(p, space))
                    }
                    S::AuthzNetworkPolicyRule(r) => {
                        r.permissions.iter().any(|&p| self.network_policy(p, space))
                    }
                    S::AuthzSpaceSourceRule(r) => {
                        r.permissions.iter().any(|&p| self.space_source(p, space))
                    }
                    S::AuthzSecretRule(r) => {
                        r.permissions.iter().any(|&p| self.secret(p, Some(space)))
                    }
                    S::AuthzCustodyRule(r) => r
                        .permissions
                        .iter()
                        .any(|&p| self.custody(p, Scope::Space(SpaceNumber(space)))),
                    S::AuthzDeploymentRule(r) => r.permissions.iter().any(|&p| match &r.targets {
                        None => self.deployment(p, space, None),
                        Some(t) => t
                            .values
                            .iter()
                            .any(|&id| self.deployment(p, space, Some(id))),
                    }),
                    S::AuthzServiceAccountRule(r) => {
                        r.permissions.iter().any(|&p| match &r.targets {
                            None => self.service_account(p, space, None),
                            Some(t) => t
                                .values
                                .iter()
                                .any(|&id| self.service_account(p, space, Some(id))),
                        })
                    }
                    S::AuthzSourceRule(r) => r.permissions.iter().any(|&p| match &r.targets {
                        None => self.source_target(p, space, None),
                        Some(t) => t
                            .values
                            .iter()
                            .any(|&id| self.source_target(p, space, Some(id))),
                    }),
                }
            })
    }

    pub fn views_deployments_in(&self, space: u64) -> bool {
        use AuthzDeploymentPermission::View;
        self.deployment(View, space, None)
            || self.rules(space).iter().any(|rule| {
                let S::AuthzDeploymentRule(d) = &rule.kind else {
                    return false;
                };
                d.targets.as_ref().is_some_and(|t| {
                    t.values
                        .iter()
                        .any(|&id| self.deployment(View, space, Some(id)))
                })
            })
    }
    pub(crate) fn node_visible(
        &self,
        spaces: impl Iterator<Item = SpaceNumber>,
        can_run: impl Fn(SpaceNumber) -> Result<bool>,
    ) -> Result<bool> {
        if self.node(AuthzNodePermission::View) {
            return Ok(true);
        }
        for space in spaces {
            if self.views_deployments_in(space.0) && can_run(space)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
