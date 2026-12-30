//! The application verifies the login challenge. Recheck the account revision
//! and the exact credential immediately before issuing the bearer.
use super::*;
use crate::{Mutation, series};
use datamodel::views::core::{
    BoolSettingValueView, BoolSettingView, UserKeyMaterialView, UserKeyView, UserProfileView,
    UserView,
};
use datamodel::{block::EventHeader, operation_id::client};
use std::fmt;

#[derive(Debug, Clone, Copy)]
pub struct Revision {
    pub user: u64,
    pub version: u32,
    pub profile_version: u32,
}

/// The exact active credential selected by a login exchange.
pub struct LoginRecord {
    pub key: UserKey,
    pub revision: Revision,
}

impl fmt::Debug for LoginRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRecord")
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
    fn from_user(
        user: UserView,
        profile: UserProfileView,
        cluster_admin: bool,
        passkeys: Vec<KeyInfo>,
    ) -> Self {
        let visible = user.unredacted();
        let hidden = profile.redacted();
        Self {
            signing: None,
            user_id: visible.id(),
            name: hidden.name().map(str::to_owned),
            email: hidden.email().map(str::to_owned),
            status: visible.status(),
            cluster_admin,
            passkeys,
        }
    }
}

impl State<'_> {
    pub(crate) fn setting(&self, b: BoolSettingView<&[u8]>) -> Result<bool> {
        match b.value() {
            BoolSettingValueView::Bool(v) => Ok(v),
            BoolSettingValueView::PlainValueRef(r) => {
                let value = match self {
                    Self::Committed(e) => {
                        e.version_view::<PlainValue>(r.plain_value_id(), r.version().0)?
                    }
                    Self::Writer(w) => {
                        w.version_view::<PlainValue>(r.plain_value_id(), r.version().0)?
                    }
                }
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
                value
                    .redacted()
                    .value()
                    .parse::<bool>()
                    .map_err(|_| Error::Denied)
            }
        }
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

    fn referring(&self, user: u64, series: u32) -> Vec<u64> {
        let refs: Vec<_> = match self {
            Self::Committed(e) => e
                .indexes()
                .laws
                .references
                .committed_referring_to(series::USER, user)
                .collect(),
            Self::Writer(w) => w.view().referring_to(series::USER, user).collect(),
        };
        let mut ids: Vec<_> = refs
            .into_iter()
            .filter(|(s, _)| *s == series)
            .map(|(_, id)| id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// A credential list is in key ID order. Only materialise an owned
    /// key when the response or the authentication exchange needs it.
    fn live_key_views(&self, user: u64) -> impl Iterator<Item = Result<UserKeyView>> + '_ {
        self.referring(user, series::USER_KEY)
            .into_iter()
            .filter_map(|id| {
                self.require_view::<UserKey>(id)
                    .map(|k| (k.status() == UserKeyStatus::Active).then_some(k))
                    .transpose()
            })
    }

    pub(crate) fn live_keys(&self, user: u64) -> Result<Vec<UserKey>> {
        self.live_key_views(user)
            .map(|k| Ok(k?.to_owned_record()?))
            .collect()
    }

    fn time_of<T: EntityRecord + ViewRecord>(&self, id: u64) -> Result<i64> {
        let first = match self {
            Self::Committed(e) => e.version_view::<T>(id, 1)?,
            Self::Writer(w) => w.version_view::<T>(id, 1)?,
        };
        Ok(first.ok_or(Error::Denied)?.metadata.acceptance.time)
    }

    /// A passkey was last used at the newest sign-in that names it.
    fn key_info(&self, user: u64) -> Result<Vec<KeyInfo>> {
        let mut used = std::collections::BTreeMap::new();
        for id in self.referring(user, series::USER_SESSION) {
            if let Some(key) = self
                .require_view::<UserSession>(id)?
                .unredacted()
                .user_key_id()
            {
                let at = self.time_of::<UserSession>(id)?;
                used.entry(key)
                    .and_modify(|held: &mut i64| *held = at.max(*held))
                    .or_insert(at);
            }
        }
        let mut passkeys = Vec::new();
        for key in self.live_key_views(user) {
            let key = key?;
            if let UserKeyMaterialView::WebAuthnKey(w) = key.material() {
                passkeys.push(KeyInfo {
                    id: w.credential_id().to_vec(),
                    label: key.label().to_owned(),
                    created_at: self.time_of::<UserKey>(key.id())?,
                    last_used_at: used.get(&key.id()).copied(),
                });
            }
        }
        Ok(passkeys)
    }

    fn check_revision(&self, revision: Revision) -> Result<()> {
        let row = self.latest_view::<User>(revision.user)?;
        let user = row.value.ok_or(Error::Denied)?;
        if row.metadata.authorship.version.0 != revision.version
            || self
                .latest_view::<UserProfile>(revision.user)?
                .metadata
                .authorship
                .version
                .0
                != revision.profile_version
            || user.unredacted().status() != UserStatus::Active
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
}

impl Engine {
    pub fn account(&self, caller: Caller, now: i64) -> Result<Account> {
        let state = State::Committed(self);
        let id = state.human(caller, now)?;
        let admin = Permissions::load(&state, Subject::User(id), false)?.is_cluster_admin();
        Ok(Account::from_user(
            state.require_view::<User>(id)?,
            state.require_view::<UserProfile>(id)?,
            admin,
            state.key_info(id)?,
        ))
    }

    fn login_record(
        &self,
        id: u64,
        matches_key: impl Fn(UserKeyMaterialView<'_>) -> bool,
    ) -> Result<LoginRecord> {
        let state = State::Committed(self);
        let row = state.latest_view::<User>(id)?;
        let user = row.value.ok_or(Error::Denied)?;
        granted(user.unredacted().status() == UserStatus::Active)?;
        for key in state.live_key_views(id) {
            let key = key?;
            if matches_key(key.material()) {
                return Ok(LoginRecord {
                    key: key.to_owned_record()?,
                    revision: Revision {
                        user: id,
                        version: row.metadata.authorship.version.0,
                        profile_version: state
                            .latest_view::<UserProfile>(id)?
                            .metadata
                            .authorship
                            .version
                            .0,
                    },
                });
            }
        }
        Err(Error::Denied)
    }

    /// Native login identifies the exact permanent key by owner and public
    /// material. A passkey may only be used through its WebAuthn ceremony.
    pub fn key_record(&self, name: &str, public_key: &[u8]) -> Result<LoginRecord> {
        let id = self
            .indexes()
            .laws
            .access
            .users
            .get(&NonEmptyString(name.into()))
            .ok_or(Error::Denied)?;
        self.login_record(*id, |material| match material {
            UserKeyMaterialView::ExternalSigningKey(k) => k.public_key() == public_key,
            UserKeyMaterialView::P256SigningKey(k) => k.public_key() == public_key,
            UserKeyMaterialView::WebAuthnKey(_) => false,
        })
    }

    pub fn passkey_record(&self, key: Vec<u8>) -> Result<LoginRecord> {
        let credential = NonEmptyBytes(key);
        let id = self
            .indexes()
            .laws
            .access
            .credentials
            .get(&credential)
            .ok_or(Error::Denied)?;
        self.login_record(*id, |material| matches!(material, UserKeyMaterialView::WebAuthnKey(w) if w.credential_id() == credential.0))
    }

    pub fn issue_session(
        &mut self,
        now: i64,
        revision: Revision,
        handle: String,
        hash: [u8; 32],
        key_id: u64,
    ) -> Result<Identity> {
        self.write(now, |w| {
            let state = State::Writer(w);
            state.check_revision(revision)?;
            let k = state.require_view::<UserKey>(key_id)?;
            granted(k.user_id() == revision.user && k.status() == UserKeyStatus::Active)?;
            let operation = match k.material() {
                UserKeyMaterialView::WebAuthnKey(_) => client::PASSKEY_LOGIN,
                UserKeyMaterialView::ExternalSigningKey(_)
                | UserKeyMaterialView::P256SigningKey(_) => client::KEY_LOGIN,
            };
            w.start_user_session(
                revision.user,
                handle,
                hash,
                key_id,
                w.leader_header(operation),
            )
        })
    }
}

impl WriteContext<'_> {
    pub(crate) fn require_leader_statement(&self, h: &EventHeader, signed: bool) -> Result<()> {
        granted(
            h.author_kind == AuthorKind::ControlPrincipal
                && h.author == u64::from(::control::leader(&self.verified().state).id)
                && h.session.is_none()
                && !signed,
        )
    }

    pub(crate) fn check_signer_after_revocation(&self, key: &UserKey) -> Result<()> {
        let view = self.view();
        if view
            .require_view::<User>(key.user_id)?
            .unredacted()
            .status()
            != UserStatus::Active
        {
            return Ok(());
        }
        let indexed = view
            .referring_to(series::USER, key.user_id)
            .filter_map(|(ty, id)| (ty == series::USER_KEY).then_some(id));
        let staged = self.created_ids(series::USER_KEY);
        for id in indexed.chain(staged).filter(|id| *id != key.id) {
            let other = view.require_view::<UserKey>(id)?;
            if other.user_id() == key.user_id && other.status() == UserKeyStatus::Active {
                return Ok(());
            }
        }
        Err(Error::Law(&crate::law::USER_KEY_RETAIN_SIGNING_KEY))
    }
}

impl Engine {
    pub fn collect_agent(
        &mut self,
        now: i64,
        id: u64,
        activation: Option<Operation>,
    ) -> Result<AgentSessionStatus> {
        use AgentSessionStatus::*;
        self.write(now, |w| {
            let latest = State::Writer(w).latest::<AgentSession>(id)?;
            let mut row = latest.value.ok_or(Error::Denied)?;
            match row.unredacted.status {
                Active => return Err(Error::Denied),
                Pending if w.request_expired(id)? => return Err(Error::Denied),
                Approved => {}
                status => return Ok(status),
            }
            if !datamodel::authority::agent_collection_open(
                latest.metadata.acceptance.time,
                now.max(w.time()),
            ) || row.unredacted.token.is_none()
                || State::Writer(w)
                    .require_view::<User>(row.unredacted.user_id)?
                    .unredacted()
                    .status()
                    != UserStatus::Active
            {
                return Err(Error::Denied);
            }
            let op = activation
                .filter(|op| op.header.operation_id == client::COLLECT_AGENT_SESSION)
                .ok_or(Error::Denied)?;
            w.activate_agent_key(&row, op)?;
            row.unredacted.status = Active;
            let delta = w.prepare_changes([w.put(row)?])?;
            w.apply(
                w.leader_header(crate::operations::system::ACTIVATE_AGENT_SESSION),
                None,
                delta,
            )?;
            Ok(Active)
        })
    }
}

impl WriteContext<'_> {
    fn start_user_session(
        &mut self,
        user: u64,
        handle: String,
        hash: [u8; 32],
        key: u64,
        header: EventHeader,
    ) -> Result<Identity> {
        let id = self.next_id(series::USER_SESSION);
        let lifetime = datamodel::authority::MAX_USER_SESSION_LIFETIME;
        let expires_at = self.time().saturating_add(lifetime);
        let delta = self.prepare_changes([Mutation::Create(
            UserSession::from(datamodel::entities::reported::LogicalUserSession {
                id,
                session_id: NonEmptyString(handle),
                user_id: user,
                lifetime,
                status: UserSessionStatus::Active,
                requesting_address: String::new(),
                user_agent: String::new(),
                token_hash: Some(NonEmptyBytes(hash.to_vec())),
                user_key_id: Some(key),
            })
            .into(),
        )])?;
        self.apply(header, None, delta)?;
        Ok(bind_session(
            self.verified(),
            Caller::UserSession(id),
            Subject::User(user),
            expires_at,
            self.block_seq(),
        ))
    }
}
