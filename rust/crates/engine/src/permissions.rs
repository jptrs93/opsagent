//! Authentication binds a caller to a credential. Only the engine resolves
//! that binding against tenant state and decides what it may do.
use crate::{
    Engine, EntityRecord, Error, Operation, Result, Version, WriteContext, series, submission::*,
};
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession, MutationHeader},
    entities::{core::*, reported::*},
};
pub mod account;
pub mod builtin;
pub(crate) mod grants;
mod index;
mod links;
pub mod root;
mod rules;
mod writes;
pub(crate) use index::GrantIndex;
pub(crate) use index::Subject;
pub use rules::Permissions;
pub(crate) use rules::{Spaces, rule_spaces};
pub(crate) use writes::Write;

pub(crate) fn granted(held: bool) -> Result<()> {
    if held { Ok(()) } else { Err(Error::Denied) }
}

pub(crate) fn internal_secret(secret: &Secret) -> bool {
    secret.unredacted.space_id.is_none() && secret.unredacted.key.0.starts_with("internal.")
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
                if s.unredacted.revoked_at.is_some() {
                    return Err(Error::Denied);
                }
                (Subject::User(s.unredacted.user_id), s.unredacted.expires_at)
            }
            Caller::AgentSession(id) => {
                let s = self.require::<AgentSession>(id)?;
                if s.unredacted.status != AgentSessionStatus::Approved {
                    return Err(Error::Denied);
                }
                (
                    Subject::User(s.unredacted.user_id),
                    s.unredacted.token.ok_or(Error::Denied)?.expires_at,
                )
            }
            Caller::InstanceSession(id) => {
                let row = self.latest::<InstanceSession>(id)?;
                let s = row.value.ok_or(Error::Denied)?;
                let instance = self.require::<Instance>(s.unredacted.instance_id)?;
                if instance.node_id != s.unredacted.node_id
                    || matches!(
                        instance.state,
                        InstanceTarget::Pending | InstanceTarget::Finalized
                    )
                {
                    return Err(Error::Denied);
                }
                self.require::<Node>(s.unredacted.node_id)?;
                self.require::<ServiceAccount>(s.unredacted.service_account_id)?;
                let d = instance.deployment;
                let record = match self {
                    Self::Committed(e) => e.version::<Deployment>(d.deployment_id, d.version.0)?,
                    Self::Writer(w) => w.version::<Deployment>(d.deployment_id, d.version.0)?,
                };
                let deployment = record.and_then(|v| v.value).ok_or(Error::Denied)?;
                if deployment.unredacted.spec.as_container().service_account
                    != Some(s.unredacted.service_account_id)
                {
                    return Err(Error::Denied);
                }
                (
                    Subject::ServiceAccount(s.unredacted.service_account_id),
                    row.metadata.acceptance.time.saturating_add(12 * 3_600_000),
                )
            }
            _ => return Err(Error::Denied),
        };
        if now >= expiry {
            return Err(Error::Denied);
        }
        if let Subject::User(id) = subject
            && self.require::<User>(id)?.unredacted.status != UserStatus::Active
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
        granted(
            self.live(crate::series::SPACE)
                .any(|id| permissions.deployment(AuthzDeploymentPermission::Write, id, None)),
        )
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

    pub fn deployment_source(&self, caller: Caller, now: i64, id: u64) -> Result<ContainerSource> {
        let deployment = State::Committed(self).require::<Deployment>(id)?;
        granted(self.permissions(caller, now)?.deployment(
            AuthzDeploymentPermission::View,
            deployment.unredacted.space_id.0,
            Some(id),
        ))?;
        let datamodel::partitions::redacted::DeploymentSpec::ContainerSpec(container) =
            deployment.redacted.spec;
        Ok(container.container.source)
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
            granted(
                Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))?
                    .cluster(AuthzClusterPermission::Configure),
            )?;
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
                .unwrap_or_else(|| w.next_id(series::NIX_STORE_GENERATION));
            let reset = NixStoreGeneration {
                id,
                repo: NonEmptyString(repo.to_owned()),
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
        granted(
            self.permissions(caller, now)?
                .asset(AuthzAssetPermission::View, asset.unredacted.space_id.0),
        )?;
        Ok(asset)
    }

    pub fn reveal_secret(&self, caller: Caller, now: i64, r: SecretRef) -> Result<SecretSealed> {
        let secret = self
            .version::<Secret>(r.secret_id, r.version.0)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        granted(
            !internal_secret(&secret)
                && self.permissions(caller, now)?.secret(
                    AuthzSecretPermission::Reveal,
                    secret.unredacted.space_id.map(|s| s.0),
                ),
        )?;
        secret.redacted.sealed.ok_or(Error::Denied)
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
            if permissions.asset(AuthzAssetPermission::Write, space)
                && self.latest::<Space>(space)?.value.is_some()
            {
                return Ok(expiry);
            }
        }
        Err(Error::Denied)
    }
}
