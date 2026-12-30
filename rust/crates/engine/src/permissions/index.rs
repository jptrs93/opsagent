//! Keep enabled grants by subject and by entity kind. The two types can
//! have the same ID. A broad user grant occurs once in the index.
use crate::{EntityView, staging::Staged};
use datamodel::views::core::{
    ClusterGrantSubjectsView as Cluster, ServiceAccountRefAccountView, ServiceAccountRefView,
    SpaceGrantSubjectsView as Space,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Subject {
    User(u64),
    SpaceServiceAccount(u64),
    ClusterServiceAccount(u64),
    AllUsers,
}

impl<B: AsRef<[u8]>> From<ServiceAccountRefView<B>> for Subject {
    fn from(account: ServiceAccountRefView<B>) -> Self {
        match account.as_ref().account() {
            ServiceAccountRefAccountView::SpaceServiceAccountId(id) => {
                Self::SpaceServiceAccount(id)
            }
            ServiceAccountRefAccountView::ClusterServiceAccountId(id) => {
                Self::ClusterServiceAccount(id)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GrantId {
    Cluster(u64),
    Space(u64),
}

type Key = (Subject, GrantId);

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct GrantIndex {
    committed: BTreeSet<Key>,
    pub(crate) staged: Staged<(Key, bool)>,
}

impl GrantIndex {
    pub(crate) fn stage(&mut self, entity: &EntityView, add: bool) {
        let mut put = |subject, grant| self.staged.entries.push(((subject, grant), add));
        match entity {
            EntityView::ClusterGrant(g) if !g.disabled() => {
                let key = GrantId::Cluster(g.id());
                match g.subjects() {
                    Cluster::AuthzExactUsers(v) => {
                        v.users().for_each(|id| put(Subject::User(id), key))
                    }
                    Cluster::AuthzAllUsers(_) => put(Subject::AllUsers, key),
                    Cluster::AuthzExactClusterServiceAccounts(v) => v
                        .service_accounts()
                        .for_each(|id| put(Subject::ClusterServiceAccount(id), key)),
                }
            }
            EntityView::SpaceGrant(g) if !g.disabled() => {
                let key = GrantId::Space(g.id());
                match g.subjects() {
                    Space::AuthzExactUsers(v) => {
                        v.users().for_each(|id| put(Subject::User(id), key))
                    }
                    Space::AuthzAllUsers(_) => put(Subject::AllUsers, key),
                    Space::AuthzExactClusterServiceAccounts(v) => v
                        .service_accounts()
                        .for_each(|id| put(Subject::ClusterServiceAccount(id), key)),
                    Space::AuthzExactServiceAccounts(v) => v
                        .service_accounts()
                        .for_each(|id| put(Subject::SpaceServiceAccount(id), key)),
                }
            }
            _ => {}
        }
    }

    pub(super) fn ids(&self, subject: Subject, staged: bool) -> impl Iterator<Item = GrantId> + '_ {
        static EMPTY: std::sync::LazyLock<Staged<(Key, bool)>> =
            std::sync::LazyLock::new(Staged::default);
        let changes = if staged { &self.staged } else { &EMPTY };
        changes
            .range(
                &self.committed,
                (subject, GrantId::Cluster(0))..=(subject, GrantId::Space(u64::MAX)),
            )
            .map(|(_, id)| id)
    }

    pub(crate) fn apply(&mut self) {
        self.staged.apply_set(&mut self.committed);
    }
}
