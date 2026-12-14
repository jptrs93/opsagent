//! Authentication binds a caller to a credential. Only the engine resolves
//! that binding against tenant state and decides what it may do.
use crate::{
    Engine, EntityRecord, Error, Operation, Result, Version, WriteContext, series, submission::*,
};
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession, MutationHeader},
    entities::core::*,
};
pub mod account;
pub(crate) mod grants;
mod index;
pub mod root;
mod rules;
mod writes;
pub(crate) use index::GrantIndex;
use index::Subject;
pub use rules::Permissions;

pub(crate) fn internal_secret(secret: &Secret) -> bool {
    secret.space_id.0 == 0 && secret.fs.key.0.starts_with("internal.")
}

/// Trusted input from credential verification, independent of the request header.
/// IDs of sessions and links are scoped to this engine's tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    UserSession(u64),
    AgentSession(u64),
    InstanceSession(u64),
    Node(u64),
    UserInvite(u64),
    NodeInvite(u64),
    AgentSessionInvite(u64),
}

/// The session binding and the principal it authorizes for writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub caller: Caller,
    pub principal_id: u64,
    pub expires_at: i64,
}

pub(crate) enum State<'a> {
    Committed(&'a Engine),
    Writer(&'a WriteContext<'a>),
}

impl State<'_> {
    fn latest<T: EntityRecord>(&self, id: u64) -> Result<Version<T>> {
        match self {
            Self::Committed(e) => e.latest(id)?,
            Self::Writer(w) => w.latest(id)?,
        }
        .ok_or(Error::Denied)
    }

    fn require<T: EntityRecord>(&self, id: u64) -> Result<T> {
        self.latest(id)?.value.ok_or(Error::Denied)
    }

    fn session(&self, caller: Caller, now: i64) -> Result<(Subject, i64)> {
        let (subject, expiry) = match caller {
            Caller::UserSession(id) => {
                let s = self.require::<UserSession>(id)?;
                if s.revoked_at.is_some() {
                    return Err(Error::Denied);
                }
                (Subject::User(s.user_id), s.expires_at)
            }
            Caller::AgentSession(id) => {
                let s = self.require::<AgentSession>(id)?;
                if s.status != AgentSessionStatus::Approved {
                    return Err(Error::Denied);
                }
                (
                    Subject::User(s.user_id),
                    s.token.ok_or(Error::Denied)?.expires_at,
                )
            }
            Caller::InstanceSession(id) => {
                let row = self.latest::<InstanceSession>(id)?;
                let s = row.value.ok_or(Error::Denied)?;
                let instance = self.require::<Instance>(s.instance_id)?;
                if instance.node_id != s.node_id
                    || matches!(
                        instance.state,
                        InstanceTarget::Pending | InstanceTarget::Finalized
                    )
                {
                    return Err(Error::Denied);
                }
                self.require::<Node>(s.node_id)?;
                self.require::<ServiceAccount>(s.service_account_id)?;
                let d = instance.deployment;
                let record = match self {
                    Self::Committed(e) => e.version::<Deployment>(d.deployment_id, d.version.0)?,
                    Self::Writer(w) => w.version::<Deployment>(d.deployment_id, d.version.0)?,
                };
                let deployment = record.and_then(|v| v.value).ok_or(Error::Denied)?;
                if deployment.spec.service_account != Some(s.service_account_id) {
                    return Err(Error::Denied);
                }
                (
                    Subject::ServiceAccount(s.service_account_id),
                    row.metadata.acceptance.time.saturating_add(12 * 3_600_000),
                )
            }
            _ => return Err(Error::Denied),
        };
        if now >= expiry {
            return Err(Error::Denied);
        }
        if let Subject::User(id) = subject
            && self.require::<User>(id)?.status != UserStatus::Active
        {
            return Err(Error::Denied);
        }
        Ok((subject, expiry))
    }
}

impl Engine {
    /// Repository validation requires deployment creation in a live space.
    pub fn authorize_repository(&self, caller: Caller, now: i64) -> Result<()> {
        let state = State::Committed(self);
        let (subject, _) = state.session(caller, now)?;
        let permissions =
            Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))?;
        if self
            .live(crate::series::SPACE)
            .any(|id| permissions.can(AuthzVerb::Create, AuthzEntityKind::Deployment, id, 0))
        {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }

    /// Only changes to records consulted by session() can invalidate a connection
    /// before its expiry. Queries and writes resolve permissions independently.
    pub fn sessions_changed(changes: &crate::EntityChanges) -> bool {
        use crate::series::*;
        changes.iter().any(|(&series, rows)| {
            // Creating a new session cannot invalidate existing bindings.
            rows.values().any(|change| change.previous.is_some())
                && matches!(
                    series,
                    USER | USER_SESSION
                        | AGENT_SESSION
                        | INSTANCE_SESSION
                        | INSTANCE
                        | NODE
                        | SERVICE_ACCOUNT
                )
        })
    }

    /// Resolve the principal in the same committed read as the session checks.
    pub fn session_identity(&self, caller: Caller, now: i64) -> Result<Identity> {
        let (subject, expires_at) = State::Committed(self).session(caller, now)?;
        let principal_id = match subject {
            Subject::User(id) | Subject::ServiceAccount(id) => id,
            Subject::AllUsers => unreachable!("a session has one principal"),
        };
        Ok(Identity {
            caller,
            principal_id,
            expires_at,
        })
    }

    /// Authenticated session ceiling for connections reading the committed head.
    pub fn session_expiry(&self, caller: Caller, now: i64) -> Result<i64> {
        State::Committed(self)
            .session(caller, now)
            .map(|(_, expiry)| expiry)
    }
}

impl WriteContext<'_> {
    pub(crate) fn authorize(&self, caller: Caller, op: &Operation) -> Result<()> {
        use EventHeaderSession::*;
        let h = &op.header;
        let state = State::Writer(self);
        let invite = |kind, id, operation_id| {
            if h.session.is_none()
                && (h.author_kind, h.author, h.operation_id) == (kind, id, operation_id)
            {
                Ok(())
            } else {
                Err(Error::Denied)
            }
        };
        let session = match caller {
            Caller::UserSession(id) => UserSessionId(id),
            Caller::AgentSession(id) => AgentSessionId(id),
            Caller::InstanceSession(id) => InstanceSessionId(id),
            Caller::UserInvite(id) => {
                return invite(AuthorKind::UserInvite, id, ACCEPT_INVITE);
            }
            Caller::NodeInvite(id) => {
                return invite(AuthorKind::NodeInvite, id, ENROLLMENT_REQUEST);
            }
            Caller::AgentSessionInvite(id) => {
                return invite(AuthorKind::AgentSessionInvite, id, REQUEST_AGENT_SESSION);
            }
            Caller::Node(id) => {
                if h.session.is_some()
                    || h.author_kind != AuthorKind::Node
                    || h.author != id
                    || !matches!(
                        h.operation_id,
                        NODE_REPORT
                            | NODE_STATUS
                            | CREATE_INSTANCE_SESSION
                            | INSTANCE_STATUSES
                            | ACME_ATTEMPT_FAILURE
                            | ACME_ATTEMPT_REPORT
                            | ACME_ATTEMPT_CERTIFICATE
                    )
                {
                    return Err(Error::Denied);
                }
                return crate::resources::member(&state.require::<Node>(id)?);
            }
        };
        if h.session.as_ref() != Some(&session) {
            return Err(Error::Denied);
        }
        let (subject, _) = state.session(caller, self.now)?;
        match subject {
            Subject::User(id) if h.author_kind == AuthorKind::User && id == h.author => {}
            Subject::ServiceAccount(id)
                if h.author_kind == AuthorKind::ServiceAccount && id == h.author => {}
            _ => return Err(Error::Denied),
        }
        Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))?
            .authorize(self, op)
    }

    pub(crate) fn administrator(&self, user: u64) -> Result<bool> {
        Ok(Permissions::load(&State::Writer(self), Subject::User(user), false)?.is_cluster_admin())
    }
}

impl Engine {
    pub fn permissions(&self, caller: Caller, now: i64) -> Result<Permissions> {
        let state = State::Committed(self);
        let (subject, _) = state.session(caller, now)?;
        Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))
    }

    pub fn deployment_source(
        &self,
        caller: Caller,
        now: i64,
        id: u64,
    ) -> Result<ContainerSpecSource> {
        let deployment = State::Committed(self).require::<Deployment>(id)?;
        self.permissions(caller, now)?.require(
            AuthzVerb::View,
            AuthzEntityKind::Deployment,
            deployment.space_id.0,
            id,
        )?;
        let DeploymentSpecWorkload::ContainerSpec(container) = deployment.spec.workload;
        Ok(container.source)
    }

    /// Each accepted request advances one repository's reset version, even
    /// when several requests share a pending block and its clock.
    pub fn reset_nix_store(
        &mut self,
        now: i64,
        caller: Caller,
        repo: &str,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            let state = State::Writer(w);
            let (subject, _) = state.session(caller, now)?;
            Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))?
                .require(AuthzVerb::Update, AuthzEntityKind::Cluster, 0, 0)?;
            let (author_kind, author, session) = match (subject, caller) {
                (Subject::User(user), Caller::UserSession(id)) => (
                    AuthorKind::User,
                    user,
                    EventHeaderSession::UserSessionId(id),
                ),
                (Subject::User(user), Caller::AgentSession(id)) => (
                    AuthorKind::User,
                    user,
                    EventHeaderSession::AgentSessionId(id),
                ),
                (Subject::ServiceAccount(service), Caller::InstanceSession(id)) => (
                    AuthorKind::ServiceAccount,
                    service,
                    EventHeaderSession::InstanceSessionId(id),
                ),
                _ => unreachable!("session resolves its own subject"),
            };
            let repo = repo.trim();
            let id = w
                .view()
                .laws()
                .names
                .reset(repo)
                .unwrap_or_else(|| w.next_id(series::NIX_STORE_RESET));
            let reset = NixStoreReset {
                id,
                repo: repo.to_owned(),
            };
            let delta = w.prepare_changes([w.put(reset)?])?;
            w.apply(
                EventHeader {
                    author_kind,
                    author,
                    session: Some(session),
                    author_time: now,
                    operation_id: datamodel::operation_id::client::RESET_NIX_STORE,
                },
                None,
                delta,
            )
        })
    }

    pub fn download_asset(&self, caller: Caller, now: i64, r: AssetRef) -> Result<Asset> {
        let asset = self
            .version::<Asset>(r.asset_id, r.version.0)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        self.permissions(caller, now)?.require(
            AuthzVerb::View,
            AuthzEntityKind::Asset,
            asset.space_id.0,
            asset.id,
        )?;
        Ok(asset)
    }

    pub fn reveal_secret(&self, caller: Caller, now: i64, r: SecretRef) -> Result<SealedSecret> {
        let secret = self
            .version::<Secret>(r.secret_id, r.version.0)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        if internal_secret(&secret) {
            return Err(Error::Denied);
        }
        self.permissions(caller, now)?.require(
            AuthzVerb::Reveal,
            AuthzEntityKind::Secret,
            secret.space_id.0,
            secret.id,
        )?;
        secret.sealed.ok_or(Error::Denied)
    }
}

impl State<'_> {
    pub(crate) fn authorize_upload(&self, caller: Caller, now: i64) -> Result<i64> {
        let (subject, expiry) = self.session(caller, now)?;
        let permissions =
            Permissions::load(self, subject, matches!(caller, Caller::AgentSession(_)))?;
        let engine = match self {
            Self::Committed(e) => *e,
            Self::Writer(w) => &*w.engine,
        };
        for space in engine.live(series::SPACE) {
            if [AuthzVerb::Create, AuthzVerb::Update]
                .into_iter()
                .any(|verb| permissions.can(verb, AuthzEntityKind::Asset, space, 0))
                && self.latest::<Space>(space)?.value.is_some()
            {
                return Ok(expiry);
            }
        }
        Err(Error::Denied)
    }
}
