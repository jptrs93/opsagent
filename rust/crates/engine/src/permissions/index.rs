//! Enabled grants by subject. Broad grants are kept once per tenant.
use crate::{Entity, staging::Staged};
use datamodel::entities::core::AuthzGrant;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Subject {
    User(u64),
    ServiceAccount(u64),
    AllUsers,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct GrantIndex {
    committed: BTreeSet<(Subject, u64)>,
    pub(crate) staged: Staged<((Subject, u64), bool)>,
}

impl GrantIndex {
    pub(crate) fn stage(&mut self, entity: &Entity, add: bool) {
        if let Entity::AuthzGrant(grant) = entity
            && !grant.disabled
        {
            self.selectors(grant, add);
        }
    }

    fn selectors(&mut self, grant: &AuthzGrant, add: bool) {
        let mut put = |subject| self.staged.entries.push(((subject, grant.id), add));
        if let Some(ids) = &grant.users.exact_users {
            for &id in ids {
                put(Subject::User(id));
            }
        } else if let Some(ids) = &grant.users.exact_service_accounts {
            for &id in ids {
                put(Subject::ServiceAccount(id));
            }
        } else {
            put(Subject::AllUsers);
        }
    }

    pub(super) fn ids(&self, subject: Subject, staged: bool) -> impl Iterator<Item = u64> + '_ {
        static EMPTY: std::sync::LazyLock<Staged<((Subject, u64), bool)>> =
            std::sync::LazyLock::new(Staged::default);
        let changes = if staged { &self.staged } else { &EMPTY };
        changes
            .range(&self.committed, (subject, 0)..=(subject, u64::MAX))
            .map(|(_, id)| id)
    }

    pub(crate) fn apply(&mut self) {
        self.staged.apply_set(&mut self.committed);
    }
}
