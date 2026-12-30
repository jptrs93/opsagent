//! The writer and verifier enforce the same binding rules on the proposed state.
use super::rules::gives_admin;
use crate::{EntityRecord, EntityView, Result, View, hold, law, series::*};
use datamodel::{
    entities::core::*,
    laws::Law,
    views::{core::*, unredacted as visible},
};
use std::collections::BTreeSet;

fn identifier(s: &str) -> Result<()> {
    hold(
        s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        &law::IDENTIFIER_LOWER_SNAKE,
    )?;
    hold(s.len() <= 64, &law::IDENTIFIER_MAX_LENGTH)
}

fn stated_once<T: Ord>(values: impl Iterator<Item = T> + Clone, law: &'static Law) -> Result<()> {
    hold(
        values.clone().next().is_some()
            && values.clone().collect::<BTreeSet<_>>().len() == values.count(),
        law,
    )
}

fn cluster_rules(spec: &ClusterRules) -> Result<()> {
    use ClusterRuleKind::*;
    hold(!spec.rules.is_empty(), &law::CLUSTER_RULES_RULES_NOT_EMPTY)?;
    let once = &law::CLUSTER_RULE_PERMISSIONS_STATED_ONCE;
    for rule in &spec.rules {
        match &rule.kind {
            AuthzNodeRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzSpaceRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzNodeAccessPolicyRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzDomainAllocationRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzClusterRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzUserRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzClusterAccessRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                hold(
                    !matches!(rule.effect, ClusterRuleEffect::AuthzDeny(_)),
                    &law::CLUSTER_RULE_ADMINISTRATION,
                )?;
            }
            AuthzClusterServiceAccountRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                if let Some(v) = &r.targets {
                    stated_once(
                        v.values.iter(),
                        &law::AUTHZ_CLUSTER_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
                    )?;
                }
            }
            AuthzClusterSourceRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzClusterCustodyRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzSpaceAdministrationRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
        }
    }
    Ok(())
}

fn space_rules(spec: &SpaceRules) -> Result<()> {
    use SpaceRuleKind::*;
    hold(!spec.rules.is_empty(), &law::SPACE_RULES_RULES_NOT_EMPTY)?;
    let once = &law::SPACE_RULE_PERMISSIONS_STATED_ONCE;
    for rule in &spec.rules {
        match &rule.kind {
            AuthzDeploymentRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                if let Some(v) = &r.targets {
                    stated_once(
                        v.values.iter(),
                        &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
                    )?;
                }
            }
            AuthzSecretRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzPlainValueRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzAssetRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzNetworkPolicyRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzServiceAccountRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                if let Some(v) = &r.targets {
                    stated_once(
                        v.values.iter(),
                        &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
                    )?;
                }
            }
            AuthzCustodyRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzSpaceAccessRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                hold(
                    !matches!(rule.effect, SpaceRuleEffect::AuthzDeny(_)),
                    &law::SPACE_RULE_ADMINISTRATION,
                )?;
            }
            AuthzSpaceSourceRule(r) => {
                stated_once(r.permissions.iter(), once)?;
            }
            AuthzSourceRule(r) => {
                stated_once(r.permissions.iter(), once)?;
                if let Some(v) = &r.targets {
                    stated_once(v.values.iter(), &law::AUTHZ_SOURCE_VALUES_VALUES_NOT_EMPTY)?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn validate(value: &EntityView, before: Option<&EntityView>) -> Result<()> {
    match value {
        EntityView::ClusterGrant(g) => {
            if let Some(n) = g.name() {
                identifier(n)?;
            }
            if let Some(old) = before.map(ClusterGrant::viewed) {
                hold(
                    old.builtin() == g.builtin(),
                    &law::CLUSTER_GRANT_BUILTIN_FIXED,
                )?;
                hold(
                    old.builtin() == ClusterGrantBuiltin::None,
                    &law::CLUSTER_GRANT_BUILTIN_READ_ONLY,
                )?;
            }
        }
        EntityView::SpaceGrant(g) => {
            if let Some(n) = g.name() {
                identifier(n)?;
            }
            hold(
                before.is_none_or(|v| SpaceGrant::viewed(v).space_id() == g.space_id()),
                &law::SPACE_GRANT_ONE_SPACE,
            )?;
        }
        EntityView::ClusterGrantTemplate(t) => {
            identifier(t.name())?;
            if let Some(old) = before.map(ClusterGrantTemplate::viewed) {
                hold(
                    old.builtin() == t.builtin(),
                    &law::CLUSTER_GRANT_TEMPLATE_BUILTIN_FIXED,
                )?;
                hold(
                    old.builtin() == ClusterTemplateBuiltin::None,
                    &law::CLUSTER_GRANT_TEMPLATE_BUILTIN_READ_ONLY,
                )?;
            }
            cluster_rules(&t.spec().to_owned_record()?)?;
        }
        EntityView::SpaceGrantTemplate(t) => {
            identifier(t.name())?;
            if let Some(old) = before.map(SpaceGrantTemplate::viewed) {
                hold(
                    old.space_id() == t.space_id() && old.builtin() == t.builtin(),
                    &law::SPACE_GRANT_TEMPLATE_FIXED,
                )?;
                hold(
                    old.builtin() == SpaceTemplateBuiltin::None,
                    &law::SPACE_GRANT_TEMPLATE_BUILTIN_READ_ONLY,
                )?;
            }
            space_rules(&t.spec().to_owned_record()?)?;
        }
        _ => unreachable!(),
    }
    Ok(())
}

pub(crate) fn expand(spec: SpaceRules, binding: &SpaceTemplateBinding) -> Vec<SpaceRule> {
    use SpaceRuleKind::*;
    let mut rules = spec.rules;
    for rule in &mut rules {
        match &mut rule.kind {
            AuthzDeploymentRule(r) => {
                if let Some(limit) = &binding.deployments {
                    match &mut r.targets {
                        Some(v) => v.values.retain(|id| limit.values.contains(id)),
                        None => r.targets = Some(limit.clone()),
                    }
                }
            }
            AuthzServiceAccountRule(r) => {
                if let Some(limit) = &binding.service_accounts {
                    match &mut r.targets {
                        Some(v) => v.values.retain(|id| limit.values.contains(id)),
                        None => r.targets = Some(limit.clone()),
                    }
                }
            }
            AuthzSourceRule(r) => {
                if let Some(limit) = &binding.sources {
                    match &mut r.targets {
                        Some(v) => v.values.retain(|id| limit.values.contains(id)),
                        None => r.targets = Some(limit.clone()),
                    }
                }
            }

            _ => {}
        }
    }
    rules
}

pub(crate) trait State {
    fn approved(&self, id: u64) -> Result<bool>;
    fn target(&self, kind: u32, id: u64, space: SpaceNumber, added: bool) -> Result<bool>;
    fn template(&self, id: u64) -> Result<SpaceGrantTemplate>;
    fn cluster_template(&self, id: u64) -> Result<ClusterGrantTemplate>;
}

impl State for View<'_> {
    fn approved(&self, id: u64) -> Result<bool> {
        Ok(self.laws().access.approved(id))
    }
    fn target(&self, kind: u32, id: u64, space: SpaceNumber, added: bool) -> Result<bool> {
        Ok(match kind {
            DEPLOYMENT => self.require_view::<Deployment>(id)?.unredacted().space_id() == space,
            SPACE_SERVICE_ACCOUNT => {
                self.require_view::<SpaceServiceAccount>(id)?.space_id() == space
            }
            SOURCE => {
                let src = self.require_view::<Source>(id)?;
                src.space_id().map_or_else(
                    || !added || src.available_to().contains(&space),
                    |s| s == space,
                )
            }
            _ => unreachable!(),
        })
    }
    fn cluster_template(&self, id: u64) -> Result<ClusterGrantTemplate> {
        self.require_view::<ClusterGrantTemplate>(id)?
            .to_owned_record()
            .map_err(Into::into)
    }

    fn template(&self, id: u64) -> Result<SpaceGrantTemplate> {
        self.require_view::<SpaceGrantTemplate>(id)?
            .to_owned_record()
            .map_err(Into::into)
    }
}

fn users(state: &impl State, users: AuthzExactUsersView<&[u8]>) -> Result<()> {
    hold(!users.users().is_empty(), &law::AUTHZ_EXACT_USERS_NOT_EMPTY)?;
    stated_once(users.users(), &law::AUTHZ_EXACT_USERS_DISTINCT)?;
    for id in users.users() {
        hold(state.approved(id)?, &law::AUTHZ_EXACT_USERS_APPROVED)?;
    }
    Ok(())
}

fn exclusions(v: AuthzAllUsersView<&[u8]>) -> Result<()> {
    hold(
        v.excluding().collect::<BTreeSet<_>>().len() == v.excluding().len(),
        &law::AUTHZ_ALL_USERS_DISTINCT,
    )
}

fn cluster_accounts(accounts: AuthzExactClusterServiceAccountsView<&[u8]>) -> Result<()> {
    hold(
        !accounts.service_accounts().is_empty(),
        &law::AUTHZ_EXACT_CLUSTER_SERVICE_ACCOUNTS_NOT_EMPTY,
    )?;
    stated_once(
        accounts.service_accounts(),
        &law::AUTHZ_EXACT_CLUSTER_SERVICE_ACCOUNTS_DISTINCT,
    )
}

pub(crate) fn cluster(
    state: &impl State,
    terms: ClusterGrantTermsView<&[u8]>,
    accounts: bool,
) -> Result<()> {
    let spec = match terms.grant() {
        ClusterGrantTermsGrantView::ClusterRules(r) => {
            let spec = r.to_owned_record()?;
            cluster_rules(&spec)?;
            spec
        }
        ClusterGrantTermsGrantView::ClusterGrantTemplateId(id) => {
            if !accounts {
                return Ok(());
            }
            state.cluster_template(id)?.spec
        }
    };
    if accounts {
        let manages = spec.rules.iter().any(|r| {
            gives_admin(r)
                || matches!(&r.kind, ClusterRuleKind::AuthzSpaceAdministrationRule(a)
                if matches!(r.effect, ClusterRuleEffect::AuthzAllow(_))
                    && a.permissions.contains(&AuthzSpaceAdministrationPermission::Recover))
        });
        hold(!manages, &law::CLUSTER_GRANT_SCOPE)?;
    }
    Ok(())
}

pub(crate) fn space(
    state: &impl State,
    owner: SpaceNumber,
    terms: SpaceGrantTermsView<&[u8]>,
    accounts: bool,
) -> Result<()> {
    use SpaceRuleKind::*;
    let rules = match terms.grant() {
        SpaceGrantTermsGrantView::SpaceRules(r) => {
            let spec = r.to_owned_record()?;
            space_rules(&spec)?;
            spec.rules
        }
        SpaceGrantTermsGrantView::SpaceTemplateBinding(b) => {
            let t = state.template(b.template_id())?;
            hold(
                t.space_id.is_none_or(|s| s == owner),
                &law::SPACE_GRANT_SCOPE,
            )?;
            let law = &law::SPACE_TEMPLATE_BINDING_APPLICABLE_TARGETS;
            if let Some(v) = b.deployments() {
                stated_once(v.values(), &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY)?;
                hold(
                    t.spec
                        .rules
                        .iter()
                        .any(|r| matches!(r.kind, AuthzDeploymentRule(_))),
                    law,
                )?;
            }
            if let Some(v) = b.service_accounts() {
                stated_once(
                    v.values(),
                    &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
                )?;
                hold(
                    t.spec
                        .rules
                        .iter()
                        .any(|r| matches!(r.kind, AuthzServiceAccountRule(_))),
                    law,
                )?;
            }
            if let Some(v) = b.sources() {
                stated_once(v.values(), &law::AUTHZ_SOURCE_VALUES_VALUES_NOT_EMPTY)?;
                hold(
                    t.spec
                        .rules
                        .iter()
                        .any(|r| matches!(r.kind, AuthzSourceRule(_))),
                    law,
                )?;
            }
            t.spec.rules
        }
    };
    if accounts {
        let manages = rules.iter().any(|r| {
            matches!(&r.kind, AuthzSpaceAccessRule(a)
                if a.permissions.contains(&AuthzSpaceAccessPermission::Manage))
        });
        hold(!manages, &law::SPACE_GRANT_SCOPE)?;
    }
    Ok(())
}

fn targets(
    state: &impl State,
    owner: Option<SpaceNumber>,
    refs: BTreeSet<(u32, u64)>,
    previous: BTreeSet<(u32, u64)>,
) -> Result<()> {
    for (kind, id) in refs {
        if matches!(kind, DEPLOYMENT | SOURCE | SPACE_SERVICE_ACCOUNT) {
            let space = owner.ok_or(crate::Error::Law(&law::SPACE_GRANT_TEMPLATE_LOCAL_TARGETS))?;
            hold(
                state.target(kind, id, space, !previous.contains(&(kind, id)))?,
                &law::SPACE_GRANT_SCOPE,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn check(
    state: &impl State,
    value: &EntityView,
    before: Option<&EntityView>,
) -> Result<()> {
    let owner = match value {
        EntityView::ClusterGrant(g) => {
            match g.subjects() {
                ClusterGrantSubjectsView::AuthzExactUsers(v) => users(state, v)?,
                ClusterGrantSubjectsView::AuthzAllUsers(v) => exclusions(v)?,
                ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(v) => {
                    cluster_accounts(v)?
                }
            }
            return cluster(
                state,
                g.terms(),
                matches!(
                    g.subjects(),
                    ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
                ),
            );
        }
        EntityView::SpaceGrant(g) => {
            let accounts = match g.subjects() {
                SpaceGrantSubjectsView::AuthzExactUsers(v) => {
                    users(state, v)?;
                    false
                }
                SpaceGrantSubjectsView::AuthzAllUsers(v) => {
                    exclusions(v)?;
                    false
                }
                SpaceGrantSubjectsView::AuthzExactClusterServiceAccounts(v) => {
                    cluster_accounts(v)?;
                    true
                }
                SpaceGrantSubjectsView::AuthzExactServiceAccounts(v) => {
                    hold(
                        !v.service_accounts().is_empty(),
                        &law::AUTHZ_EXACT_SERVICE_ACCOUNTS_NOT_EMPTY,
                    )?;
                    stated_once(
                        v.service_accounts(),
                        &law::AUTHZ_EXACT_SERVICE_ACCOUNTS_DISTINCT,
                    )?;
                    true
                }
            };
            space(state, g.space_id(), g.terms(), accounts)?;
            Some(g.space_id())
        }
        EntityView::SpaceGrantTemplate(t) => t.space_id(),
        _ => unreachable!(),
    };
    let refs = |value| {
        let mut keys = BTreeSet::new();
        crate::references::references(value, |k| {
            keys.insert(k);
        });
        keys
    };
    targets(
        state,
        owner,
        refs(value),
        before.map(refs).unwrap_or_default(),
    )
}

pub(crate) fn check_invite(
    state: &impl State,
    invite: &visible::UserInviteView<&[u8]>,
) -> Result<()> {
    for offer in invite.grants() {
        match offer.suggestion() {
            SuggestedGrantSuggestionView::ClusterGrantTerms(t) => cluster(state, t, false)?,
            SuggestedGrantSuggestionView::SuggestedSpaceGrant(g) => {
                space(state, g.space_id(), g.terms(), false)?;
                let mut keys = BTreeSet::new();
                crate::references::space_terms(g.terms(), &mut |k| {
                    keys.insert(k);
                });
                targets(state, Some(g.space_id()), keys, BTreeSet::new())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn check_cluster_dependants(view: &View<'_>, template: u64) -> Result<()> {
    for (kind, id) in view.referring_to(CLUSTER_GRANT_TEMPLATE, template) {
        if kind == CLUSTER_GRANT {
            let g = view.require_view::<ClusterGrant>(id)?;
            cluster(
                view,
                g.terms(),
                matches!(
                    g.subjects(),
                    ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
                ),
            )?;
        }
    }
    Ok(())
}

pub(crate) fn check_dependants(view: &View<'_>, template: u64) -> Result<()> {
    for (kind, id) in view.referring_to(SPACE_GRANT_TEMPLATE, template) {
        if kind == SPACE_GRANT {
            let g = view.require_view::<SpaceGrant>(id)?;
            space(
                view,
                g.space_id(),
                g.terms(),
                matches!(
                    g.subjects(),
                    SpaceGrantSubjectsView::AuthzExactServiceAccounts(_)
                        | SpaceGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
                ),
            )?;
        }
    }
    Ok(())
}

pub(crate) fn gives_administration(
    g: &ClusterGrantView<&[u8]>,
    template: impl FnOnce(u64) -> Result<ClusterRules>,
) -> Result<bool> {
    if g.disabled()
        || matches!(
            g.subjects(),
            ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
        )
    {
        return Ok(false);
    }
    let spec = match g.terms().grant() {
        ClusterGrantTermsGrantView::ClusterRules(r) => r.to_owned_record()?,
        ClusterGrantTermsGrantView::ClusterGrantTemplateId(id) => template(id)?,
    };
    Ok(spec.rules.iter().any(gives_admin))
}

pub(crate) fn has_admin(view: &View<'_>) -> Result<bool> {
    let access = &view.laws().access;
    for id in access.enabled_grant_ids() {
        let g = view.require_view::<ClusterGrant>(id)?;
        if !gives_administration(&g.as_ref(), |id| {
            Ok(view
                .require_view::<ClusterGrantTemplate>(id)?
                .spec()
                .to_owned_record()?)
        })? {
            continue;
        }
        let selects = match g.subjects() {
            ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_) => false,
            ClusterGrantSubjectsView::AuthzExactUsers(v) => {
                v.users().any(|user| access.approved(user))
            }
            ClusterGrantSubjectsView::AuthzAllUsers(v) => access
                .approved_ids()
                .any(|user| !v.excluding().contains(&user)),
        };
        if selects {
            return Ok(true);
        }
    }
    Ok(false)
}
