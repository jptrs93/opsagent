use super::{State, Subject, grants::expand};
use crate::{Error, Result, View};
use AuthzEntityKind as Kind;
use AuthzVerb as Verb;
use datamodel::entities::core::*;
use std::collections::BTreeMap;

fn selects<T: PartialEq>(exact: &Option<Vec<T>>, excluding: &Option<Vec<T>>, value: &T) -> bool {
    match exact {
        Some(list) => list.contains(value),
        None => excluding.as_ref().is_some_and(|list| !list.contains(value)),
    }
}

pub(super) fn kind_matches(s: &AuthzEntityTypeSelector, kind: Kind) -> bool {
    selects(&s.exact_entity_types, &s.all_entity_types_excluding, &kind)
}

fn space_matches(s: &AuthzSpaceSelector, space: u64) -> bool {
    selects(
        &s.exact_spaces,
        &s.all_spaces_excluding,
        &SpaceNumber(space),
    )
}

fn matches(s: &AuthzSelector, verb: Verb, kind: Kind, space: u64, id: u64) -> bool {
    if !selects(
        &s.permissions.exact_verbs,
        &s.permissions.all_verbs_excluding,
        &verb,
    ) || !space_matches(&s.spaces, space)
        || !kind_matches(&s.entity_types, kind)
    {
        return false;
    }
    let target = match kind {
        Kind::Deployment => AuthzEntityRefTarget::DeploymentId(id),
        Kind::ServiceAccount => AuthzEntityRefTarget::ServiceAccountId(id),
        _ => return s.entity_refs.all_entity_refs_excluding.is_some(),
    };
    selects(
        &s.entity_refs.exact_entity_refs,
        &s.entity_refs.all_entity_refs_excluding,
        &AuthzEntityRef { target },
    )
}

pub(super) fn gives_admin(rule: &AuthzRule) -> bool {
    matches!(rule.effect, AuthzRuleEffect::AuthzAllow(_))
        && matches(&rule.selector, Verb::Create, Kind::Access, 0, 0)
}

/// Resolved for an operation or a viewer scope. Refresh after grant or template changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    subject: Subject,
    delegated: bool,
    rules: Vec<AuthzRule>,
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
        let mut add = |grant: AuthzGrant| -> Result<()> {
            match grant.grant {
                AuthzGrantGrant::AuthzRule(rule) => rules.push(rule),
                AuthzGrantGrant::AuthzTemplateGrant(t) => {
                    let template = match templates.entry(t.template_id) {
                        std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                        std::collections::btree_map::Entry::Vacant(slot) => {
                            slot.insert(state.require::<AuthzGrantTemplate>(t.template_id)?)
                        }
                    };
                    rules.extend(expand(template, &t)?);
                }
            }
            Ok(())
        };
        for id in index.ids(subject, staged) {
            add(state.require(id)?)?;
        }
        if let Subject::User(user) = subject {
            for id in index.ids(Subject::AllUsers, staged) {
                let grant = state.require::<AuthzGrant>(id)?;
                if !grant
                    .users
                    .all_users_excluding
                    .as_ref()
                    .unwrap()
                    .contains(&user)
                {
                    add(grant)?;
                }
            }
        }
        Ok(Self {
            subject,
            delegated,
            rules,
        })
    }

    pub fn can(&self, verb: Verb, kind: Kind, space: u64, id: u64) -> bool {
        if space == 0
            && (matches!(kind, Kind::PlainValue | Kind::Asset)
                || (kind == Kind::Deployment && verb == Verb::Create))
            || space != 0 && kind == Kind::ServiceAccount
        {
            return false;
        }
        let mut allowed = self.subject == Subject::ServiceAccount(id)
            && kind == Kind::ServiceAccount
            && matches!(verb, Verb::View | Verb::RunAs);
        for rule in &self.rules {
            if !matches(&rule.selector, verb, kind, space, id) {
                continue;
            }
            match &rule.effect {
                AuthzRuleEffect::AuthzDeny(d) if self.delegated || !d.delegated_only => {
                    return false;
                }
                AuthzRuleEffect::AuthzAllow(a) if !self.delegated || a.delegation_allowed => {
                    allowed = true
                }
                _ => {}
            }
        }
        allowed
    }

    pub fn is_cluster_admin(&self) -> bool {
        matches!(self.subject, Subject::User(_))
            && !self.delegated
            && self.can(Verb::Create, Kind::Access, 0, 0)
    }

    pub fn space_visible(&self, space: u64) -> bool {
        self.rules.iter().any(|r| matches!(&r.effect, AuthzRuleEffect::AuthzAllow(a)
            if (!self.delegated || a.delegation_allowed) && space_matches(&r.selector.spaces, space)))
    }

    pub(super) fn node_visible(&self, view: &View<'_>, node: u64) -> Result<bool> {
        if self.can(Verb::View, Kind::Node, 0, node) {
            return Ok(true);
        }
        for id in view.open.space_ids() {
            if self.space_visible(id) && view.can_run(node, SpaceNumber(id))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn require(&self, verb: Verb, kind: Kind, space: u64, id: u64) -> Result<()> {
        if self.can(verb, kind, space, id) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
}
