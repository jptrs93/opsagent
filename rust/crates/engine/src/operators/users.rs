//! User lifecycle. Recovery is authenticated by the caller, with the target
//! and credential changes resolved inside one writer call.
use crate::operations::system;
use crate::{Engine, Error, Result, WriteContext};
use datamodel::{
    block::{AuthorKind, EventHeader},
    entities::core::*,
};

impl Engine {
    /// The caller verifies possession of the recovery link. Password hashing
    /// happens before entering the writer.
    pub fn redeem_recovery(
        &mut self,
        now: i64,
        id: u64,
        password_hash: Option<NonEmptyString>,
        verify: impl FnOnce(&UserRecovery) -> Result<()>,
    ) -> Result<u64> {
        self.replace_link_credentials(now, id, password_hash, None, verify)
    }

    pub fn replace_link_credentials(
        &mut self,
        now: i64,
        id: u64,
        password_hash: Option<NonEmptyString>,
        credential: Option<WebAuthnKey>,
        verify: impl FnOnce(&UserRecovery) -> Result<()>,
    ) -> Result<u64> {
        self.write(now, |w| {
            let mut link = w.view().require::<UserRecovery>(id)?;
            verify(&link)?;
            if link.unredacted.revoked_at.is_some()
                || link.unredacted.redeemed_at.is_some()
                || link.unredacted.expires_at <= now
            {
                return Err(Error::Request("recovery closed"));
            }
            let mut user = w.require_approved_user(link.unredacted.user_id)?;
            let user_id = user.unredacted.id;
            link.unredacted.redeemed_at = Some(w.time());
            let header = EventHeader {
                author_kind: AuthorKind::UserRecovery,
                author: id,
                session: None,
                author_time: now,
                operation_id: datamodel::operation_id::client::REDEEM_RECOVERY,
            };
            w.check_new_credentials(password_hash.is_some(), credential.is_some())?;
            user.redacted.password_hash = password_hash;
            user.unredacted.status = UserStatus::RecoveringLocked;
            let mut changes = vec![w.put(user)?, w.put(link)?];
            changes.extend(w.revoke_keys(user_id)?);
            if let Some(key) = credential {
                changes.push(w.put(UserKey {
                    id: w.next_id(crate::series::USER_KEY),
                    user_id,
                    material: UserKeyMaterial::WebAuthnKey(key),
                    revoked_at: None,
                    label: String::new(),
                })?);
            }
            let delta = w.prepare_changes(changes)?;
            w.apply(header, None, delta)?;
            w.end_sessions(user_id)?;
            Ok(user_id)
        })
    }

    /// Credential verification supplies the key. The engine checks its target.
    pub fn recover_with_root_key(
        &mut self,
        now: i64,
        key: u64,
        user: u64,
        password_hash: Option<NonEmptyString>,
        verify: impl FnOnce(&RootKey) -> Result<()>,
    ) -> Result<()> {
        self.write(now, |w| {
            let root = w.view().require::<RootKey>(key)?;
            if root.revoked_at.is_some() {
                return Err(Error::Denied);
            }
            let mut user = w.require_approved_user(user)?;
            verify(&root)?;
            if !w.administrator(user.unredacted.id)? {
                return Err(Error::Denied);
            }
            let header = EventHeader {
                author_kind: AuthorKind::RootKey,
                author: key,
                session: None,
                author_time: now,
                operation_id: datamodel::operation_id::client::RECOVER_ROOT_ADMIN,
            };
            let id = user.unredacted.id;
            user.redacted.password_hash = password_hash;
            user.unredacted.status = UserStatus::Active;
            let mut changes = vec![w.put(user)?];
            changes.extend(w.revoke_keys(id)?);
            let delta = w.prepare_changes(changes)?;
            w.apply(header, None, delta)?;
            w.end_sessions(id)
        })
    }
}

impl WriteContext<'_> {
    pub(crate) fn user_invite_used(&mut self, mut invite: UserInvite) -> Result<()> {
        invite.unredacted.uses += 1;
        let delta = self.prepare_changes([self.put(invite)?])?;
        self.apply(
            self.primary_header(system::CONSUME_USER_INVITE),
            None,
            delta,
        )?;
        Ok(())
    }

    /// A recovery that the primary writes replaces every key of the user.
    pub(crate) fn revoke_keys(&self, user: u64) -> Result<Vec<crate::Mutation>> {
        let at = self.time();
        crate::permissions::State::Writer(self)
            .live_keys(user)?
            .into_iter()
            .map(|mut key| {
                key.revoked_at = Some(at);
                self.put(key)
            })
            .collect()
    }

    pub(crate) fn require_approved_user(&self, id: u64) -> Result<User> {
        let user = self.view().require::<User>(id)?;
        if !matches!(
            user.unredacted.status,
            UserStatus::Active | UserStatus::RecoveringLocked
        ) {
            return Err(Error::Request("recovery requires an approved user"));
        }
        Ok(user)
    }
}
