//! Enabled grants by subject. Broad grants are kept once per tenant.
use crate::{Entity, staging::Staged};
use datamodel::entities::core::{AuthzGrant, AuthzGrantUsers};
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
        match &grant.users {
            AuthzGrantUsers::AuthzExactUsers(v) => {
                for &id in &v.users {
                    put(Subject::User(id));
                }
            }
            AuthzGrantUsers::AuthzAllUsers(_) => put(Subject::AllUsers),
            AuthzGrantUsers::AuthzExactServiceAccounts(v) => {
                for &id in &v.service_accounts {
                    put(Subject::ServiceAccount(id));
                }
            }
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
