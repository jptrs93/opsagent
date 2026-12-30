//! A filtered view over a published engine. The cursor belongs to a single
//! authenticated caller and is discarded on reconnect or branch replacement.
use datamodel::{
    authorisation::{Facts, Update, commitment},
    entities::core::{AuthzClusterAccessPermission, AuthzSpaceAccessPermission},
    protocols::AuthorisationHead,
};
use engine::{Engine, Permissions};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct AuthorisationScope {
    previous: Option<(AuthorisationHead, Arc<Facts>)>,
}

#[derive(Debug, PartialEq)]
pub enum Publication {
    Withdrawn,
    Unchanged,
    Update(Box<Update>),
}

impl AuthorisationScope {
    pub fn publish(
        &mut self,
        engine: &Engine,
        permissions: &Permissions,
        scope: u64,
    ) -> Publication {
        let visible = if scope == 0 {
            permissions.cluster_access(AuthzClusterAccessPermission::View)
        } else {
            permissions.space_access(AuthzSpaceAccessPermission::View, scope)
        };
        if !visible {
            self.previous = None;
            return Publication::Withdrawn;
        }
        let head = engine.authorisation_head(scope);
        if self.previous.as_ref().is_some_and(|(p, _)| *p == head)
            && (scope == 0 || engine.indexes().entities.live(engine::series::SPACE, scope))
        {
            return Publication::Unchanged;
        }
        let Some(evidence) = engine.authorisation_evidence(scope) else {
            self.previous = None;
            return Publication::Withdrawn;
        };
        let facts = engine.authorisation_facts(scope);
        let previous = self.previous.as_ref().filter(|(p, _)| p.scope == scope);
        let mut changes = std::collections::BTreeMap::new();
        for (&key, &value) in facts.iter() {
            if previous.is_none_or(|(_, old)| old.get(&key) != Some(&value)) {
                changes.insert(key, Some(value));
            }
        }
        if let Some((_, old)) = previous {
            for key in old.keys().filter(|k| !facts.contains_key(*k)) {
                changes.insert(*key, None);
            }
        }
        let update = Update {
            previous: previous.map(|(h, _)| commitment(h)),
            changes,
            evidence,
        };
        self.previous = Some((head, facts));
        Publication::Update(Box::new(update))
    }
}
