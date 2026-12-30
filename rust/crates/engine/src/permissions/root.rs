//! What a holder of a root signing key reads: the administrators of the
//! cluster. The writer rechecks the current grant before applying a signed
//! administrator recovery.
use super::*;
use datamodel::protocols::RootAdmin;

impl State<'_> {
    pub(crate) fn root_admin(&self, id: u64) -> Result<Option<RootAdmin>> {
        if !Permissions::load(self, Subject::User(id), false)?.is_cluster_admin() {
            return Ok(None);
        }
        let row = self.latest::<User>(id)?;
        let user = row.value.ok_or(Error::Denied)?;
        super::granted(matches!(
            user.unredacted.status,
            UserStatus::Active | UserStatus::RecoveringLocked
        ))?;
        Ok(Some(RootAdmin {
            user_id: id,
            name: self
                .require_view::<UserProfile>(id)?
                .redacted()
                .name()
                .unwrap_or_default()
                .to_owned(),
            status: user.unredacted.status,
            user,
            user_version: row.metadata.authorship.version.0,
            credentials: self.live_keys(id)?,
        }))
    }
}

impl Engine {
    pub fn root_admins(&self) -> Result<Vec<RootAdmin>> {
        let state = State::Committed(self);
        let mut result = vec![];
        for &id in &self.indexes().laws.access.approved_users {
            if let Some(admin) = state.root_admin(id)? {
                result.push(admin);
            }
        }
        Ok(result)
    }
}
