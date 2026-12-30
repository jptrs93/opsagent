//! Space and cluster accounts allocate their IDs independently.
use crate::{
    block::AuthorKind,
    entities::core::{ServiceAccountRef, ServiceAccountRefAccount::*},
    operations::EntityType,
    views::core::ServiceAccountRefView,
};

impl ServiceAccountRef {
    pub fn space(id: u64) -> Self {
        Self {
            account: SpaceServiceAccountId(id),
        }
    }

    pub fn cluster(id: u64) -> Self {
        Self {
            account: ClusterServiceAccountId(id),
        }
    }

    pub fn id(&self) -> u64 {
        match self.account {
            SpaceServiceAccountId(id) | ClusterServiceAccountId(id) => id,
        }
    }

    pub fn entity_key(&self) -> (u32, u64) {
        match self.account {
            SpaceServiceAccountId(id) => (EntityType::SpaceServiceAccount as u32, id),
            ClusterServiceAccountId(id) => (EntityType::ClusterServiceAccount as u32, id),
        }
    }

    pub fn author_kind(&self) -> AuthorKind {
        match self.account {
            SpaceServiceAccountId(_) => AuthorKind::SpaceServiceAccount,
            ClusterServiceAccountId(_) => AuthorKind::ClusterServiceAccount,
        }
    }
}

impl<B: AsRef<[u8]>> ServiceAccountRefView<B> {
    pub fn id(&self) -> u64 {
        self.owned().id()
    }

    pub fn entity_key(&self) -> (u32, u64) {
        self.owned().entity_key()
    }

    pub fn author_kind(&self) -> AuthorKind {
        self.owned().author_kind()
    }
}

impl AuthorKind {
    pub fn is_service_account(self) -> bool {
        matches!(
            self,
            Self::SpaceServiceAccount | Self::ClusterServiceAccount
        )
    }
}
