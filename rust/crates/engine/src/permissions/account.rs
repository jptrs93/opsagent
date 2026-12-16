//! Only the application can complete a proof. Pin the exact account revision
//! used for verification and recheck it against the writer before accepting.
use super::*;
use crate::{Mutation, series};
use datamodel::Record as _;
use datamodel::{
    block::{EventHeader, MutationHeader},
    operation_id::client,
};
use std::fmt;

#[derive(Debug, Clone, Copy)]
pub struct Revision {
    pub user: u64,
    pub version: u32,
}

#[derive(Debug)]
pub enum LoginKey {
    Embedded(Vec<u8>, Vec<u8>),
    Permanent(u64),
}

pub struct Record {
    pub permanent: Option<UserKey>,
    pub revision: Revision,
    pub hash: Option<String>,
    pub handle: Vec<u8>,
    pub name: String,
    pub keys: Vec<WebAuthnCredential>,
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Record")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Account {
    pub signing: Option<datamodel::protocols::SigningContext>,
    pub user_id: u64,
    pub name: Option<String>,
    pub email: Option<String>,
    pub has_password: bool,
    pub passkeys: Vec<KeyInfo>,
    pub status: UserStatus,
    pub cluster_admin: bool,
}
#[derive(Debug)]
pub struct KeyInfo {
    pub id: Vec<u8>,
    pub label: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

impl Account {
    fn from_user(user: User, cluster_admin: bool) -> Self {
        Self {
            signing: None,
            user_id: user.unredacted.id,
            name: user.redacted.name.map(|n| n.0),
            email: user.redacted.email.map(|e| e.0),
            has_password: user.redacted.password_hash.is_some(),
            status: user.unredacted.status,
            cluster_admin,
            passkeys: user
                .redacted
                .authentication
                .credentials
                .into_iter()
                .map(|c| KeyInfo {
                    id: c.id.0,
                    label: c.label,
                    created_at: c.created_at,
                    last_used_at: c.last_used_at,
                })
                .collect(),
        }
    }
}

#[derive(Debug)]
pub struct Policy {
    pub passkey_required: bool,
}

impl State<'_> {
    pub(crate) fn setting(&self, b: BoolSetting) -> Result<bool> {
        match b.value {
            BoolSettingValue::Bool(v) => Ok(v),
            BoolSettingValue::PlainValueRef(r) => {
                let value = match self {
                    Self::Committed(e) => e.version::<PlainValue>(r.plain_value_id, r.version.0)?,
                    Self::Writer(w) => w.version::<PlainValue>(r.plain_value_id, r.version.0)?,
                }
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
                value
                    .redacted
                    .value
                    .parse::<bool>()
                    .map_err(|_| Error::Denied)
            }
        }
    }
    pub(crate) fn policy(&self) -> Result<Policy> {
        let config = match self {
            Self::Committed(e) => e.latest::<SystemConfig>(1)?,
            Self::Writer(w) => w.latest::<SystemConfig>(1)?,
        };
        let Some(c) = config.and_then(|v| v.value) else {
            return Ok(Policy {
                passkey_required: false,
            });
        };
        Ok(Policy {
            passkey_required: self.setting(c.unredacted.settings.auth.require_passkey)?,
        })
    }

    pub(super) fn human(&self, caller: Caller, now: i64) -> Result<u64> {
        let Caller::UserSession(_) = caller else {
            return Err(Error::Denied);
        };
        let (Subject::User(id), _) = self.session(caller, now)? else {
            unreachable!()
        };
        Ok(id)
    }

    fn verified(&self, revision: Revision) -> Result<User> {
        let row = self.latest::<User>(revision.user)?;
        let user = row.value.ok_or(Error::Denied)?;
        if row.metadata.authorship.version.0 != revision.version
            || user.unredacted.status != UserStatus::Active
        {
            return Err(Error::Denied);
        }
        Ok(user)
    }
}

impl Engine {
    pub fn auth_policy(&self) -> Result<Policy> {
        State::Committed(self).policy()
    }

    pub fn account(&self, caller: Caller, now: i64) -> Result<Account> {
        let state = State::Committed(self);
        let id = state.human(caller, now)?;
        let admin = Permissions::load(&state, Subject::User(id), false)?.is_cluster_admin();
        Ok(Account::from_user(state.require(id)?, admin))
    }

    fn record(&self, id: u64) -> Result<Option<Record>> {
        let row = State::Committed(self).latest::<User>(id)?;
        let user = row.value.ok_or(Error::Denied)?;
        if user.unredacted.status != UserStatus::Active {
            return Ok(None);
        }
        Ok(Some(Record {
            permanent: None,
            revision: Revision {
                user: id,
                version: row.metadata.authorship.version.0,
            },
            hash: user.redacted.password_hash.map(|s| s.0),
            name: user.redacted.name.map(|s| s.0).unwrap_or_default(),
            handle: user.redacted.authentication.web_authn_id,
            keys: user.redacted.authentication.credentials,
        }))
    }

    pub fn password_record(&self, name: String) -> Result<Option<Record>> {
        if self.auth_policy()?.passkey_required {
            return Err(Error::Denied);
        }
        let Some(&id) = self.indexes().laws.access.users.get(&NonEmptyString(name)) else {
            return Ok(None);
        };
        self.record(id)
    }
    pub fn passkey_record(&self, key: Vec<u8>) -> Result<Record> {
        let id = self
            .indexes()
            .laws
            .access
            .credentials
            .get(&NonEmptyBytes(key.clone()))
            .ok_or(Error::Denied)?;
        let mut record = self.record(*id)?.ok_or(Error::Denied)?;
        for (_, kid) in self
            .indexes()
            .laws
            .referring_to(series::USER, *id)
            .filter(|(s, _)| *s == series::USER_KEY)
        {
            let k = State::Committed(self).require::<UserKey>(kid)?;
            if matches!(&k.material,UserKeyMaterial::WebAuthnKey(w) if w.credential_id.0==key) {
                if k.revoked_at.is_some() {
                    return Err(Error::Denied);
                }
                record.permanent = Some(k);
                break;
            }
        }
        Ok(record)
    }
    pub fn own_record(&self, caller: Caller, now: i64) -> Result<Record> {
        let id = State::Committed(self).human(caller, now)?;
        self.record(id)?.ok_or(Error::Denied)
    }

    pub fn issue_session(
        &mut self,
        now: i64,
        revision: Revision,
        handle: String,
        hash: [u8; 32],
        passkey: Option<LoginKey>,
    ) -> Result<Identity> {
        self.write(now, |w| {
            let state = State::Writer(w);
            let mut user = state.verified(revision)?;
            let mut changes = vec![];
            let operation = if let Some(LoginKey::Permanent(id)) = passkey {
                let k = state.require::<UserKey>(id)?;
                if k.user_id != revision.user
                    || k.revoked_at.is_some()
                    || !matches!(k.material, UserKeyMaterial::WebAuthnKey(_))
                {
                    return Err(Error::Denied);
                }
                client::PASSKEY_LOGIN
            } else if let Some(LoginKey::Embedded(id, data)) = passkey {
                let key = user
                    .redacted
                    .authentication
                    .credentials
                    .iter_mut()
                    .find(|k| k.id.0 == id)
                    .ok_or(Error::Denied)?;
                key.data = NonEmptyBytes(data);
                key.last_used_at = Some(now);
                changes.push(w.put(user)?);
                client::PASSKEY_LOGIN
            } else {
                if user.redacted.password_hash.is_none() || state.policy()?.passkey_required {
                    return Err(Error::Denied);
                }
                client::PASSWORD_LOGIN
            };
            w.start_user_session(
                revision.user,
                handle,
                hash,
                w.primary_header(operation),
                changes,
            )
        })
    }

    pub fn change_account(
        &mut self,
        now: i64,
        caller: Caller,
        change: Change,
    ) -> Result<(Account, Vec<MutationHeader>)> {
        self.write(now, |w| {
            let state = State::Writer(w);
            let id = state.human(caller, now)?;
            let Caller::UserSession(session) = caller else {
                unreachable!()
            };
            let mut user = state.require::<User>(id)?;
            let operation_id = change.operation_id();
            let mutation = match change {
                Change::Revoke(other) => {
                    let mut row = state.require::<UserSession>(other)?;
                    if row.unredacted.user_id != id
                        || row.unredacted.revoked_at.is_some()
                        || !w.active_signers(id, other)?.is_empty()
                    {
                        return Err(Error::Denied);
                    }
                    row.unredacted.revoked_at = Some(now);
                    w.put(row)?
                }
                change => {
                    match change {
                        Change::Rename(name) => {
                            if name.is_empty() || name.trim() != name {
                                return Err(Error::Invalid("invalid name"));
                            }
                            user.redacted.name = Some(NonEmptyString(name))
                        }
                        Change::Password(revision, hash) => {
                            if revision.user != id {
                                return Err(Error::Denied);
                            }
                            user = state.verified(revision)?;
                            user.redacted.password_hash = hash.map(NonEmptyString);
                            if user.redacted.password_hash.is_none()
                                && user.redacted.authentication.credentials.is_empty()
                            {
                                return Err(Error::Denied);
                            }
                        }
                        Change::Register(revision, key, data) => {
                            if revision.user != id {
                                return Err(Error::Denied);
                            }
                            user = state.verified(revision)?;
                            user.redacted
                                .authentication
                                .credentials
                                .push(WebAuthnCredential {
                                    id: NonEmptyBytes(key),
                                    data: NonEmptyBytes(data),
                                    label: String::new(),
                                    created_at: now,
                                    last_used_at: None,
                                });
                        }
                        Change::DeleteKey(key) => {
                            let keys = &mut user.redacted.authentication.credentials;
                            let pos = keys
                                .iter()
                                .position(|k| k.id.0 == key)
                                .ok_or(Error::Denied)?;
                            keys.remove(pos);
                            if keys.is_empty()
                                && (user.redacted.password_hash.is_none()
                                    || state.policy()?.passkey_required)
                            {
                                return Err(Error::Denied);
                            }
                        }
                        Change::Revoke(_) => unreachable!(),
                    }
                    w.put(user.clone())?
                }
            };
            let admin = w.administrator(id)?;
            let delta = w.prepare_changes([mutation])?;
            let headers = w.apply(
                EventHeader {
                    author_kind: AuthorKind::User,
                    author: id,
                    session: Some(EventHeaderSession::UserSessionId(session)),
                    author_time: now,
                    operation_id,
                },
                None,
                delta,
            )?;
            Ok((Account::from_user(user, admin), headers))
        })
    }
}

pub enum Change {
    Rename(String),
    Revoke(u64),
    Password(Revision, Option<String>),
    Register(Revision, Vec<u8>, Vec<u8>),
    DeleteKey(Vec<u8>),
}
impl Change {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Rename(_) => client::RENAME_ACCOUNT,
            Self::Revoke(_) => client::REVOKE_SESSION,
            Self::Password(..) => client::CHANGE_PASSWORD,
            Self::Register(..) => client::PASSKEY_REGISTER,
            Self::DeleteKey(_) => client::DELETE_PASSKEY,
        }
    }
}
impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Change").field(&self.operation_id()).finish()
    }
}

impl WriteContext<'_> {
    pub(crate) fn check_new_credentials(
        &self,
        has_password: bool,
        has_passkey: bool,
    ) -> Result<()> {
        granted(if State::Writer(self).policy()?.passkey_required {
            has_passkey
        } else {
            has_password
        })
    }
}

impl Engine {
    pub fn accept_credentials(&mut self, now: i64, invite: u64, user: User) -> Result<u64> {
        self.write(now, |w| {
            w.check_new_credentials(
                user.redacted.password_hash.is_some(),
                !user.redacted.authentication.credentials.is_empty(),
            )?;
            let op = Operation {
                header: EventHeader {
                    author_kind: AuthorKind::UserInvite,
                    author: invite,
                    session: None,
                    operation_id: client::ACCEPT_INVITE,
                    author_time: now,
                },
                changes: vec![Mutation::Create(user.into())],
                signature: None,
            };
            let changes = w.submit(op, |w, op| w.authorize(Caller::UserInvite(invite), op))?;
            Ok(changes[0].entity_id)
        })
    }

    pub fn create_agent(
        &mut self,
        now: i64,
        caller: Caller,
        handle: String,
        token: AgentToken,
    ) -> Result<u64> {
        self.write(now, |w| {
            let user_id = State::Writer(w).human(caller, now)?;
            let Caller::UserSession(session) = caller else {
                unreachable!()
            };
            let id = w.next_id(series::AGENT_SESSION);
            let row = AgentSession::from(datamodel::entities::reported::LogicalAgentSession {
                requested_signing_key: None,
                id,
                user_id,
                session_id: NonEmptyString(handle),
                status: AgentSessionStatus::Approved,
                approved_at: Some(now),
                requesting_address: String::new(),
                approval_code: None,
                token: Some(token),
                invite: None,
            });
            let delta = w.prepare_changes([Mutation::Create(row.into())])?;
            w.apply(
                EventHeader {
                    author_kind: AuthorKind::User,
                    author: user_id,
                    session: Some(EventHeaderSession::UserSessionId(session)),
                    author_time: now,
                    operation_id: client::CREATE_AGENT_SESSION,
                },
                None,
                delta,
            )?;
            Ok(id)
        })
    }

    pub fn collect_agent(
        &mut self,
        now: i64,
        id: u64,
        token: AgentToken,
        activation: Option<Operation>,
    ) -> Result<AgentSessionStatus> {
        self.write(now, |w| {
            let mut row = State::Writer(w).require::<AgentSession>(id)?;
            if row.unredacted.token.is_some()
                || (row.unredacted.status == AgentSessionStatus::Pending
                    && w.request_expired(id)?)
                || row
                    .unredacted
                    .approved_at
                    .is_some_and(|at| now.saturating_sub(at) >= 15 * 60_000)
            {
                return Err(Error::Denied);
            }
            if row.unredacted.status != AgentSessionStatus::Approved {
                return Ok(row.unredacted.status);
            }
            if State::Writer(w)
                .require::<User>(row.unredacted.user_id)?
                .unredacted
                .status
                != UserStatus::Active
            {
                return Err(Error::Denied);
            }
            let (private, public) = datamodel::partitions::split_agent_token(token);
            let mut op = match (row.unredacted.requested_signing_key, activation) {
                (None, None) => Operation {
                    header: w.primary_header(client::COLLECT_AGENT_SESSION),
                    changes: vec![],
                    signature: None,
                },
                (Some(pk), Some(op)) => {
                    let [
                        Mutation::Update {
                            entity: crate::Entity::AgentSigningKey(k),
                            ..
                        },
                    ] = op.changes.as_slice()
                    else {
                        return Err(Error::Denied);
                    };
                    let h = &op.header;
                    let proof = datamodel::authority::WriteProof::decode(
                        &op.signature.as_ref().ok_or(Error::Denied)?.0,
                    )
                    .map_err(|_| Error::Denied)?;
                    if h.operation_id != client::COLLECT_AGENT_SESSION
                        || h.author_kind != AuthorKind::User
                        || h.session != Some(EventHeaderSession::AgentSessionId(id))
                        || h.author != row.unredacted.user_id
                        || proof.key_id != k.id
                        || k.agent_session_id != id
                        || k.public_key != pk
                        || k.user_id != h.author
                        || k.revoked_at.is_some()
                        || k.expires_at > public.expires_at
                        || !k.activated_at.is_some_and(|t| {
                            (row.unredacted.approved_at.unwrap()..=w.time()).contains(&t)
                        })
                    {
                        return Err(Error::Denied);
                    }
                    op
                }
                _ => return Err(Error::Denied),
            };
            row.redacted.token = Some(private);
            row.unredacted.token = Some(public);
            op.changes.push(w.put(row)?);
            let delta = w.prepare_changes(op.changes)?;
            w.apply(op.header, op.signature, delta)?;
            Ok(AgentSessionStatus::Approved)
        })
    }

    pub fn revoke_agent(&mut self, now: i64, caller: Caller, id: u64) -> Result<()> {
        self.write(now, |w| {
            let state = State::Writer(w);
            let (Subject::User(user), _) = state.session(caller, now)? else {
                return Err(Error::Denied);
            };
            let session = match caller {
                Caller::UserSession(s) => EventHeaderSession::UserSessionId(s),
                Caller::AgentSession(s) if s == id => EventHeaderSession::AgentSessionId(s),
                _ => return Err(Error::Denied),
            };
            let mut row = state.require::<AgentSession>(id)?;
            if row.unredacted.user_id != user || w.live_agent_key(user, id)? {
                return Err(Error::Denied);
            }
            row.unredacted.status = match row.unredacted.status {
                AgentSessionStatus::Pending => AgentSessionStatus::Rejected,
                AgentSessionStatus::Approved => AgentSessionStatus::Revoked,
                _ => return Err(Error::Denied),
            };
            let delta = w.prepare_changes([w.put(row)?])?;
            w.apply(
                EventHeader {
                    author_kind: AuthorKind::User,
                    author: user,
                    session: Some(session),
                    author_time: now,
                    operation_id: client::REVOKE_AGENT_SESSION,
                },
                None,
                delta,
            )?;
            Ok(())
        })
    }
}

impl WriteContext<'_> {
    pub(super) fn start_user_session(
        &mut self,
        user: u64,
        handle: String,
        hash: [u8; 32],
        header: EventHeader,
        mut changes: Vec<Mutation>,
    ) -> Result<Identity> {
        let now = self.now;
        let id = self.next_id(series::USER_SESSION);
        let expires_at = now.saturating_add(2 * 24 * 3_600_000);
        changes.push(Mutation::Create(
            UserSession::from(datamodel::entities::reported::LogicalUserSession {
                id,
                session_id: NonEmptyString(handle),
                user_id: user,
                expires_at,
                revoked_at: None,
                requesting_address: String::new(),
                user_agent: String::new(),
                token_hash: Some(NonEmptyBytes(hash.to_vec())),
            })
            .into(),
        ));
        let delta = self.prepare_changes(changes)?;
        self.apply(header, None, delta)?;
        Ok(Identity {
            caller: Caller::UserSession(id),
            principal_id: user,
            expires_at,
        })
    }
}
