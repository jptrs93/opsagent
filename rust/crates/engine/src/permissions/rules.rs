use super::{State, Subject, grants::expand_view};
use crate::{Result, View};
use AuthzRuleKind as Kind;
use datamodel::entities::core::*;
use datamodel::views::{Items, core::*};
use std::collections::BTreeMap;

/// The spaces that a rule or a policy states.
pub(crate) enum Spaces<'a> {
    Listed(&'a [SpaceNumber]),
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

macro_rules! spaces {
    ($($ty:ident),+) => {
        $(impl<'a> From<&'a $ty> for Spaces<'a> {
            fn from(spaces: &'a $ty) -> Self {
                match spaces {
                    $ty::AuthzSpaceValues(v) => Self::Listed(&v.values),
                    $ty::AuthzAllSpaces(_) => Self::All,
                }
            }
        })+
    };
}

spaces!(
    AuthzSecretRuleSpaces,
    AuthzPlainValueRuleSpaces,
    AuthzAssetRuleSpaces,
    NodeAccessSelectorSpaces,
    SpaceDomainSelectorSpaces
);

impl<'a> From<&'a AuthzCustodyRuleSpaces> for Spaces<'a> {
    fn from(spaces: &'a AuthzCustodyRuleSpaces) -> Self {
        use AuthzCustodyRuleSpaces::*;
        match spaces {
            AuthzSpaceValues(v) => Self::Listed(&v.values),
            AuthzAllSpaces(_) | AuthzClusterScope(_) => Self::All,
        }
    }
}

pub(crate) enum SpacesView<'a> {
    Listed(Items<'a, SpaceNumber>),
    All,
}

impl SpacesView<'_> {
    pub(crate) fn include(&self, space: SpaceNumber) -> bool {
        match self {
            Self::Listed(values) => values.contains(&space),
            Self::All => true,
        }
    }
}

macro_rules! spaces_view {
    ($($ty:ident),+) => {
        $(impl<'a> From<$ty<'a>> for SpacesView<'a> {
            fn from(spaces: $ty<'a>) -> Self {
                match spaces {
                    $ty::AuthzSpaceValues(v) => Self::Listed(v.values()),
                    $ty::AuthzAllSpaces(_) => Self::All,
                }
            }
        })+
    };
}

spaces_view!(
    AuthzSecretRuleSpacesView,
    AuthzPlainValueRuleSpacesView,
    AuthzAssetRuleSpacesView,
    NodeAccessSelectorSpacesView,
    SpaceDomainSelectorSpacesView
);

impl<'a> From<AuthzCustodyRuleSpacesView<'a>> for SpacesView<'a> {
    fn from(spaces: AuthzCustodyRuleSpacesView<'a>) -> Self {
        use AuthzCustodyRuleSpacesView::*;
        match spaces {
            AuthzSpaceValues(v) => Self::Listed(v.values()),
            AuthzAllSpaces(_) | AuthzClusterScope(_) => Self::All,
        }
    }
}

fn spaces_include<'a, S>(spaces: &'a S, space: u64) -> bool
where
    Spaces<'a>: From<&'a S>,
{
    Spaces::from(spaces).include(SpaceNumber(space))
}

fn names(accounts: &AuthzServiceAccountRuleServiceAccounts, id: Option<u64>) -> bool {
    match accounts {
        AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(v) => {
            id.is_some_and(|id| v.values.contains(&id))
        }
        AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(_) => true,
    }
}

pub(crate) fn rule_spaces(kind: &Kind) -> Option<Spaces<'_>> {
    match kind {
        Kind::AuthzDeploymentRule(r) => match &r.scope {
            AuthzDeploymentRuleScope::AuthzSpaceValues(v) => Some(Spaces::Listed(&v.values)),
            AuthzDeploymentRuleScope::AuthzAllSpaces(_) => Some(Spaces::All),
            AuthzDeploymentRuleScope::AuthzDeploymentValues(_) => None,
        },
        Kind::AuthzSecretRule(r) => Some((&r.spaces).into()),
        Kind::AuthzCustodyRule(r) => Some((&r.spaces).into()),
        Kind::AuthzPlainValueRule(r) => Some((&r.spaces).into()),
        Kind::AuthzAssetRule(r) => Some((&r.spaces).into()),
        Kind::AuthzNetworkPolicyRule(_)
        | Kind::AuthzServiceAccountRule(_)
        | Kind::AuthzNodeRule(_)
        | Kind::AuthzSpaceRule(_)
        | Kind::AuthzNodeAccessPolicyRule(_)
        | Kind::AuthzSpaceDomainPolicyRule(_)
        | Kind::AuthzClusterRule(_)
        | Kind::AuthzUserRule(_)
        | Kind::AuthzAccessRule(_) => None,
    }
}

pub(crate) fn rule_spaces_view<'a>(kind: &AuthzRuleKindView<'a>) -> Option<SpacesView<'a>> {
    use AuthzRuleKindView as Kind;
    match kind {
        Kind::AuthzDeploymentRule(r) => match r.scope() {
            AuthzDeploymentRuleScopeView::AuthzSpaceValues(v) => {
                Some(SpacesView::Listed(v.values()))
            }
            AuthzDeploymentRuleScopeView::AuthzAllSpaces(_) => Some(SpacesView::All),
            AuthzDeploymentRuleScopeView::AuthzDeploymentValues(_) => None,
        },
        Kind::AuthzSecretRule(r) => Some(r.spaces().into()),
        Kind::AuthzCustodyRule(r) => Some(r.spaces().into()),
        Kind::AuthzPlainValueRule(r) => Some(r.spaces().into()),
        Kind::AuthzAssetRule(r) => Some(r.spaces().into()),
        Kind::AuthzNetworkPolicyRule(_)
        | Kind::AuthzServiceAccountRule(_)
        | Kind::AuthzNodeRule(_)
        | Kind::AuthzSpaceRule(_)
        | Kind::AuthzNodeAccessPolicyRule(_)
        | Kind::AuthzSpaceDomainPolicyRule(_)
        | Kind::AuthzClusterRule(_)
        | Kind::AuthzUserRule(_)
        | Kind::AuthzAccessRule(_) => None,
    }
}

pub(super) fn gives_admin(rule: &AuthzRule) -> bool {
    matches!(rule.effect, AuthzRuleEffect::AuthzAllow(_))
        && matches!(&rule.kind, Kind::AuthzAccessRule(r)
            if r.permissions.contains(&AuthzAccessPermission::Write))
}

/// Resolved for an operation or a viewer scope. Refresh after grant or template changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    subject: Subject,
    delegated: bool,
    rules: Vec<AuthzRule>,
    /// The space of each deployment that a rule names. A deployment never changes space.
    named: BTreeMap<u64, u64>,
}

impl Permissions {
    pub(super) fn load(state: &State<'_>, subject: Subject, delegated: bool) -> Result<Self> {
        let (engine, staged) = match state {
            State::Committed(e) => (*e, false),
            State::Writer(w) => (&*w.engine, true),
        };
        let index = &engine.indexes().laws.permissions;
        let mut rules = Vec::new();
        let mut templates = BTreeMap::new();
        let mut add = |grant: AuthzGrantView| -> Result<()> {
            match grant.grant() {
                AuthzGrantGrantView::AuthzRules(r) => rules.extend(r.to_owned_record()?.rules),
                AuthzGrantGrantView::AuthzTemplateGrant(t) => {
                    let template = match templates.entry(t.template_id()) {
                        std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                        std::collections::btree_map::Entry::Vacant(slot) => {
                            slot.insert(state.require_view::<AuthzGrantTemplate>(t.template_id())?)
                        }
                    };
                    rules.extend(expand_view(template, &t)?);
                }
            }
            Ok(())
        };
        for id in index.ids(subject, staged) {
            add(state.require_view::<AuthzGrant>(id)?)?;
        }
        if let Subject::User(user) = subject {
            for id in index.ids(Subject::AllUsers, staged) {
                let grant = state.require_view::<AuthzGrant>(id)?;
                let AuthzGrantUsersView::AuthzAllUsers(all) = grant.users() else {
                    unreachable!()
                };
                if !all.excluding().any(|u| u == user) {
                    add(grant)?;
                }
            }
        }
        Self::resolved(subject, delegated, rules, |id| {
            Ok(state
                .require_view::<Deployment>(id)?
                .unredacted()
                .space_id()
                .0)
        })
    }

    pub(crate) fn resolved(
        subject: Subject,
        delegated: bool,
        rules: Vec<AuthzRule>,
        space: impl Fn(u64) -> Result<u64>,
    ) -> Result<Self> {
        let mut named = BTreeMap::new();
        for rule in &rules {
            if let Kind::AuthzDeploymentRule(AuthzDeploymentRule {
                scope: AuthzDeploymentRuleScope::AuthzDeploymentValues(d),
                ..
            }) = &rule.kind
            {
                for &id in &d.values {
                    named.insert(id, space(id)?);
                }
            }
        }
        Ok(Self {
            subject,
            delegated,
            rules,
            named,
        })
    }

    fn applies(&self, rule: &AuthzRule) -> bool {
        match &rule.effect {
            AuthzRuleEffect::AuthzAllow(a) => !self.delegated || a.delegation_allowed,
            AuthzRuleEffect::AuthzDeny(d) => self.delegated || !d.delegated_only,
        }
    }

    fn holds(&self, mut allowed: bool, covers: impl Fn(&Kind) -> bool) -> bool {
        for rule in &self.rules {
            if !covers(&rule.kind) || !self.applies(rule) {
                continue;
            }
            match rule.effect {
                AuthzRuleEffect::AuthzDeny(_) => return false,
                AuthzRuleEffect::AuthzAllow(_) => allowed = true,
            }
        }
        allowed
    }

    /// A create states no deployment, and only a rule without exact deployments covers it.
    pub fn deployment(
        &self,
        permission: AuthzDeploymentPermission,
        space: u64,
        id: Option<u64>,
    ) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzDeploymentRule(r)
            if r.permissions.contains(&permission)
                && match &r.scope {
                    AuthzDeploymentRuleScope::AuthzSpaceValues(v) => {
                        v.values.contains(&SpaceNumber(space))
                    }
                    AuthzDeploymentRuleScope::AuthzAllSpaces(_) => true,
                    AuthzDeploymentRuleScope::AuthzDeploymentValues(d) => {
                        id.is_some_and(|id| d.values.contains(&id))
                    }
                })
        })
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
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzSecretRule(r)
                if r.permissions.contains(&permission) && spaces_include(&r.spaces, space))
        })
    }

    /// Only a cluster scope covers the ingress scope and the leader scope.
    pub fn custody(
        &self,
        permission: AuthzCustodyPermission,
        scope: datamodel::custody::Scope,
    ) -> bool {
        use datamodel::custody::Scope;
        self.holds(false, |kind| {
            let Kind::AuthzCustodyRule(r) = kind else {
                return false;
            };
            r.permissions.contains(&permission)
                && match scope {
                    Scope::Space(space) => spaces_include(&r.spaces, space.0),
                    Scope::Ingress | Scope::Leader => {
                        matches!(r.spaces, AuthzCustodyRuleSpaces::AuthzClusterScope(_))
                    }
                }
        })
    }

    pub fn plain_value(&self, permission: AuthzPlainValuePermission, space: u64) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzPlainValueRule(r)
                if r.permissions.contains(&permission) && spaces_include(&r.spaces, space))
        })
    }

    pub fn asset(&self, permission: AuthzAssetPermission, space: u64) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzAssetRule(r)
                if r.permissions.contains(&permission) && spaces_include(&r.spaces, space))
        })
    }

    pub fn network_policy(&self, permission: AuthzNetworkPolicyPermission) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzNetworkPolicyRule(r)
                if r.permissions.contains(&permission))
        })
    }

    /// A create states no account, and only a rule without exact accounts covers it.
    pub fn service_account(
        &self,
        permission: AuthzServiceAccountPermission,
        id: Option<u64>,
    ) -> bool {
        use AuthzServiceAccountPermission::*;
        let own = id.is_some_and(|id| self.subject == Subject::ServiceAccount(id))
            && matches!(permission, View | RunAs);
        self.holds(own, |kind| {
            matches!(kind, Kind::AuthzServiceAccountRule(r)
                if r.permissions.contains(&permission) && names(&r.service_accounts, id))
        })
    }

    pub fn node(&self, permission: AuthzNodePermission) -> bool {
        self.holds(
            false,
            |kind| matches!(kind, Kind::AuthzNodeRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn space(&self, permission: AuthzSpacePermission) -> bool {
        self.holds(
            false,
            |kind| matches!(kind, Kind::AuthzSpaceRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn node_access_policy(&self, permission: AuthzNodeAccessPolicyPermission) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzNodeAccessPolicyRule(r)
                if r.permissions.contains(&permission))
        })
    }

    pub fn space_domain_policy(&self, permission: AuthzSpaceDomainPolicyPermission) -> bool {
        self.holds(false, |kind| {
            matches!(kind, Kind::AuthzSpaceDomainPolicyRule(r)
                if r.permissions.contains(&permission))
        })
    }

    pub fn cluster(&self, permission: AuthzClusterPermission) -> bool {
        self.holds(
            false,
            |kind| matches!(kind, Kind::AuthzClusterRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn user(&self, permission: AuthzUserPermission) -> bool {
        self.holds(
            false,
            |kind| matches!(kind, Kind::AuthzUserRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn access(&self, permission: AuthzAccessPermission) -> bool {
        self.holds(
            false,
            |kind| matches!(kind, Kind::AuthzAccessRule(r) if r.permissions.contains(&permission)),
        )
    }

    pub fn is_cluster_admin(&self) -> bool {
        matches!(self.subject, Subject::User(_)) && self.access(AuthzAccessPermission::Write)
    }

    /// Any permission, after the denies, on anything in the space or on what is made there later.
    pub fn space_visible(&self, space: u64) -> bool {
        if self.space(AuthzSpacePermission::Manage) {
            return true;
        }
        self.rules.iter().any(|rule| {
            matches!(rule.effect, AuthzRuleEffect::AuthzAllow(_))
                && self.applies(rule)
                && match &rule.kind {
                    Kind::AuthzDeploymentRule(r) => match &r.scope {
                        AuthzDeploymentRuleScope::AuthzSpaceValues(_)
                        | AuthzDeploymentRuleScope::AuthzAllSpaces(_) => {
                            rule_spaces(&rule.kind).unwrap().include(SpaceNumber(space))
                                && r.permissions
                                    .iter()
                                    .any(|&p| self.deployment(p, space, None))
                        }
                        AuthzDeploymentRuleScope::AuthzDeploymentValues(d) => {
                            d.values.iter().any(|&id| {
                                self.named[&id] == space
                                    && r.permissions
                                        .iter()
                                        .any(|&p| self.deployment(p, space, Some(id)))
                            })
                        }
                    },
                    Kind::AuthzSecretRule(r) => {
                        spaces_include(&r.spaces, space)
                            && r.permissions.iter().any(|&p| self.secret(p, Some(space)))
                    }
                    Kind::AuthzCustodyRule(r) => {
                        spaces_include(&r.spaces, space)
                            && r.permissions.iter().any(|&p| {
                                self.custody(
                                    p,
                                    datamodel::custody::Scope::Space(SpaceNumber(space)),
                                )
                            })
                    }
                    Kind::AuthzPlainValueRule(r) => {
                        spaces_include(&r.spaces, space)
                            && r.permissions.iter().any(|&p| self.plain_value(p, space))
                    }
                    Kind::AuthzAssetRule(r) => {
                        spaces_include(&r.spaces, space)
                            && r.permissions.iter().any(|&p| self.asset(p, space))
                    }
                    _ => false,
                }
        })
    }

    pub fn views_deployments_in(&self, space: u64) -> bool {
        use AuthzDeploymentPermission::View;
        self.deployment(View, space, None)
            || self
                .named
                .iter()
                .any(|(&id, &owner)| owner == space && self.deployment(View, space, Some(id)))
    }

    pub(super) fn node_visible(&self, view: &View<'_>, node: u64) -> Result<bool> {
        if self.node(AuthzNodePermission::View) {
            return Ok(true);
        }
        for id in view.open.space_ids() {
            if self.views_deployments_in(id) && view.can_run(node, SpaceNumber(id))? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
