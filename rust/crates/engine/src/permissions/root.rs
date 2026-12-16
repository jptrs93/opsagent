//! The worker has verified possession of the indicated root key. Recheck
//! revocation on the thread that commits the operation.
use super::*;
use crate::series;
use datamodel::{block::EventHeader, operation_id::client};

#[derive(Debug)]
pub struct Admin {
    pub user_id: u64,
    pub name: String,
    pub status: UserStatus,
}
#[derive(Debug)]
pub enum Target {
    Create { name: String, handle: Vec<u8> },
    Recover(u64),
}

impl State<'_> {
    fn active_root(&self, id: u64) -> Result<RootKey> {
        let root = self.require::<RootKey>(id)?;
        if root.revoked_at.is_some() {
            return Err(Error::Denied);
        }
        Ok(root)
    }
    fn rotation(&self, caller: Caller, now: i64) -> Result<u64> {
        let user = self.human(caller, now)?;
        super::granted(Permissions::load(self, Subject::User(user), false)?.is_cluster_admin())?;
        Ok(user)
    }
}

impl Engine {
    pub fn root_records(&self) -> Result<Vec<RootKey>> {
        self.indexes()
            .laws
            .access
            .root_keys
            .iter()
            .map(|id| State::Committed(self).active_root(*id))
            .collect()
    }

    pub fn verify_root(&self, id: u64) -> Result<bool> {
        let row = State::Committed(self).latest::<RootKey>(id)?;
        if row.value.ok_or(Error::Denied)?.revoked_at.is_some() {
            return Err(Error::Denied);
        }
        Ok(row.metadata.authorship.author_kind != AuthorKind::User)
    }

    pub fn root_admins(&self, key: u64) -> Result<Vec<Admin>> {
        let state = State::Committed(self);
        state.active_root(key)?;
        let mut result = vec![];
        for &id in &self.indexes().laws.access.approved_users {
            if Permissions::load(&state, Subject::User(id), false)?.is_cluster_admin() {
                let user = state.require::<User>(id)?;
                result.push(Admin {
                    user_id: id,
                    name: user.redacted.name.map(|v| v.0).unwrap_or_default(),
                    status: user.unredacted.status,
                });
            }
        }
        Ok(result)
    }

    pub fn authorize_rotation(&self, caller: Caller, now: i64) -> Result<()> {
        State::Committed(self).rotation(caller, now).map(|_| ())
    }

    pub fn rotate_root(
        &mut self,
        now: i64,
        caller: Caller,
        expected: &[u64],
        replacement: datamodel::protocols::PreparedRoot,
    ) -> Result<()> {
        self.write(now, |w| {
            let user = State::Writer(w).rotation(caller, now)?;
            let Caller::UserSession(session) = caller else {
                unreachable!()
            };
            let current = w.view().laws().access.root_ids().collect::<Vec<_>>();
            if current != expected {
                return Err(Error::Invalid("root keys changed"));
            }
            let mut changes = vec![];
            for id in current {
                let mut old = State::Writer(w).active_root(id)?;
                old.revoked_at = Some(now);
                changes.push(w.put(old)?);
            }
            if replacement.root.id != w.next_id(series::ROOT_KEY)
                || w.established_keys()?
                    .into_iter()
                    .ne(replacement.custody.iter().map(|r| r.unredacted.key_id))
            {
                return Err(Error::Invalid("recovery inventory changed"));
            }
            changes.push(w.put(replacement.root)?);
            for id in w.live_ids(series::SECRET_KEYSLOT) {
                if matches!(
                    w.view().require::<SecretKeyslot>(id)?.unredacted.recipient,
                    datamodel::partitions::unredacted::SecretKeyslotRecipient::Recovery(_)
                ) {
                    changes.push(w.delete(datamodel::operations::EntityType::SecretKeyslot, id)?);
                }
            }
            for id in w.live_ids(series::CUSTODIAL_KEY_RECOVERY) {
                changes
                    .push(w.delete(datamodel::operations::EntityType::CustodialKeyRecovery, id)?);
            }
            for (i, mut s) in replacement.slots.into_iter().enumerate() {
                s.unredacted.id = w.next_id(series::SECRET_KEYSLOT) + i as u64;
                changes.push(w.put(s)?)
            }
            for (i, mut r) in replacement.custody.into_iter().enumerate() {
                r.unredacted.id = w.next_id(series::CUSTODIAL_KEY_RECOVERY) + i as u64;
                changes.push(w.put(r)?)
            }
            let delta = w.prepare_changes(changes)?;
            w.apply(
                EventHeader {
                    author_kind: AuthorKind::User,
                    author: user,
                    session: Some(EventHeaderSession::UserSessionId(session)),
                    author_time: now,
                    operation_id: client::ROTATE_ROOT_KEY,
                },
                None,
                delta,
            )?;
            Ok(())
        })
    }

    pub fn root_login(
        &mut self,
        now: i64,
        key: u64,
        target: Target,
        password: Option<String>,
        handle: String,
        hash: [u8; 32],
    ) -> Result<Identity> {
        self.write(now, |w| {
            State::Writer(w).active_root(key)?;
            let mut changes = vec![];
            let (user, operation_id) = match target {
                Target::Create { name, handle } => {
                    if name.trim() != name || name.is_empty() {
                        return Err(Error::Invalid("invalid name"));
                    }
                    let template = State::Writer(w).require::<AuthzGrantTemplate>(1)?;
                    if !template.builtin || template.name.0 != "cluster_admin" {
                        return Err(Error::Invalid("missing cluster admin template"));
                    }
                    let id = w.next_id(series::USER);
                    let user = User::from(datamodel::entities::core::LogicalUser {
                        id,
                        name: Some(NonEmptyString(name)),
                        email: None,
                        authentication: UserAuthentication {
                            web_authn_id: handle,
                            credentials: vec![],
                        },
                        password_hash: password.map(NonEmptyString),
                        status: UserStatus::Active,
                        invite: None,
                    });
                    let grant = AuthzGrant {
                        id: w.next_id(series::GRANT),
                        name: None,
                        disabled: false,
                        builtin: AuthzGrantBuiltin::None,
                        users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers {
                            users: vec![id],
                        }),
                        grant: AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
                            template_id: 1,
                            args: vec![],
                        }),
                    };
                    changes.push(w.put(user)?);
                    changes.push(w.put(grant)?);
                    (id, client::CREATE_ROOT_ADMIN)
                }
                Target::Recover(id) => {
                    let mut user = w.require_approved_user(id)?;
                    if !w.administrator(id)? {
                        return Err(Error::Denied);
                    }
                    let previous = user.clone();
                    user.redacted.authentication.credentials.clear();
                    user.redacted.password_hash = password.map(NonEmptyString);
                    user.unredacted.status = UserStatus::Active;
                    if user != previous {
                        changes.push(w.put(user)?);
                    }
                    w.end_sessions(id)?;
                    (id, client::RECOVER_ROOT_ADMIN)
                }
            };
            let header = EventHeader {
                author_kind: AuthorKind::RootKey,
                author: key,
                session: None,
                author_time: now,
                operation_id,
            };
            w.start_user_session(user, handle, hash, header, changes)
        })
    }
}
