//! Authentication binds a caller to a credential. Only the engine resolves
//! that binding against tenant state and decides what it may do.
use crate::{
    Engine, EntityRecord, Error, Operation, Result, Version, WriteContext, series, submission::*,
};
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession, MutationHeader},
    control::WriteTrust,
    entities::{core::*, reported::*},
    protocols::SessionKind,
    views::{ViewRecord, core::ServiceAccountRefAccountView},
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
pub(crate) use rules::Spaces;

pub(crate) fn granted(held: bool) -> Result<()> {
    if held { Ok(()) } else { Err(Error::Denied) }
}

/// Trusted input from credential verification, independent of the request header.
/// IDs of sessions and links are scoped to this engine's tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    UserSession(u64),
    AgentSession(u64),
    InstanceSession(u64),
    Node(u64),
    ControlPrincipal(u32),
    NodeInvite(u64),
    /// The registered copy that authenticated the request intent.
    AgentSessionInvite(u64),
}

/// The session binding and the principal it authorizes for writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub caller: Caller,
    pub kind: SessionKind,
    pub principal_id: u64,
    pub expires_at: i64,
    pub cluster: [u8; 32],
    pub write_trust: WriteTrust,
    pub observed_block: u64,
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

    pub(crate) fn require<T: EntityRecord>(&self, id: u64) -> Result<T> {
        self.latest(id)?.value.ok_or(Error::Denied)
    }

    fn latest_view<T: EntityRecord + ViewRecord>(&self, id: u64) -> Result<Version<T::View>> {
        match self {
            Self::Committed(e) => e.latest_view::<T>(id)?,
            Self::Writer(w) => w.latest_view::<T>(id)?,
        }
        .ok_or(Error::Denied)
    }

    pub(crate) fn require_view<T: EntityRecord + ViewRecord>(&self, id: u64) -> Result<T::View> {
        self.latest_view::<T>(id)?.value.ok_or(Error::Denied)
    }

    pub(crate) fn verified(&self) -> &::control::Verified {
        match self {
            Self::Committed(e) => e.verified(),
            Self::Writer(w) => w.verified(),
        }
    }

    pub(crate) fn tenant(&self) -> [u8; 32] {
        self.verified().cluster_id
    }

    pub(crate) fn session(&self, caller: Caller, now: i64) -> Result<(Subject, i64)> {
        let (subject, expiry) = match caller {
            Caller::UserSession(id) => {
                let row = self.latest_view::<UserSession>(id)?;
                let session = row.value.ok_or(Error::Denied)?;
                let s = session.unredacted();
                if s.status() == UserSessionStatus::Revoked {
                    return Err(Error::Denied);
                }
                (
                    Subject::User(s.user_id()),
                    row.metadata.acceptance.time.saturating_add(s.lifetime()),
                )
            }
            Caller::AgentSession(id) => {
                let row = self.latest_view::<AgentSession>(id)?;
                let session = row.value.ok_or(Error::Denied)?;
                let s = session.unredacted();
                if s.status() != AgentSessionStatus::Active {
                    return Err(Error::Denied);
                }
                (
                    Subject::User(s.user_id()),
                    datamodel::authority::agent_expires_at(
                        row.metadata.acceptance.time,
                        s.token().ok_or(Error::Denied)?.lifetime(),
                    ),
                )
            }
            Caller::InstanceSession(id) => {
                let row = self.latest_view::<InstanceSession>(id)?;
                let session = row.value.ok_or(Error::Denied)?;
                let s = session.unredacted();
                let instance = self.require_view::<Instance>(s.instance_id())?;
                if instance.node_id() != s.node_id()
                    || matches!(
                        instance.state(),
                        InstanceTarget::Pending | InstanceTarget::Finalized
                    )
                {
                    return Err(Error::Denied);
                }
                crate::resources::member_status(
                    self.require_view::<Node>(s.node_id())?
                        .unredacted()
                        .status(),
                )?;
                let account = s.service_account();
                match account.account() {
                    ServiceAccountRefAccountView::SpaceServiceAccountId(id) => {
                        self.require_view::<SpaceServiceAccount>(id)?;
                    }
                    ServiceAccountRefAccountView::ClusterServiceAccountId(id) => {
                        self.require_view::<ClusterServiceAccount>(id)?;
                    }
                }
                let d = instance.deployment();
                let record = match self {
                    Self::Committed(e) => {
                        e.version_view::<Deployment>(d.deployment_id(), d.version().0)?
                    }
                    Self::Writer(w) => {
                        w.version_view::<Deployment>(d.deployment_id(), d.version().0)?
                    }
                };
                let deployment = record.and_then(|v| v.value).ok_or(Error::Denied)?;
                let public = deployment.unredacted();
                let datamodel::views::unredacted::DeploymentSpecView::ContainerSpec(spec) =
                    public.spec();
                if spec.service_account() != Some(account) {
                    return Err(Error::Denied);
                }
                (
                    Subject::from(account),
                    row.metadata.acceptance.time.saturating_add(12 * 3_600_000),
                )
            }
            _ => return Err(Error::Denied),
        };
        if now >= expiry {
            return Err(Error::Denied);
        }
        if let Subject::User(id) = subject
            && self.require_view::<User>(id)?.unredacted().status() != UserStatus::Active
        {
            return Err(Error::Denied);
        }
        Ok((subject, expiry))
    }
}

impl Engine {
    /// Check the exact origin before initiating discovery. A deployment
    /// editor cannot redirect the credential to an arbitrary repository.
    pub fn authorize_repository(
        &self,
        caller: Caller,
        now: i64,
        check: &datamodel::protocols::SourceCheck,
    ) -> Result<Option<(u64, CustodialSealed)>> {
        use datamodel::protocols::SourceCheckSource;
        let space = check.space_id;
        let permissions = self.permissions(caller, now)?;
        let pin = &check.definition;
        granted(
            permissions.deployment(AuthzDeploymentPermission::Write, space.0, None)
                && permissions.source(AuthzSourcePermission::Use, space.0, pin.source_id),
        )?;
        let record = self.latest::<Source>(pin.source_id)?.ok_or(Error::Denied)?;
        let source = record.value.ok_or(Error::Denied)?;
        granted(
            record.metadata.authorship.version == pin.version
                && crate::sources::available(&source, space)
                && match (&source.origin, &check.source) {
                    (SourceOrigin::SourceRepository(r), SourceCheckSource::Repository(input)) => {
                        r.repo.0 == input.url
                    }
                    (SourceOrigin::SourceImage(i), SourceCheckSource::Image(input)) => {
                        i.image.0 == input.image
                    }
                    _ => false,
                },
        )?;
        self.discovery_credential(&source)
    }

    /// Only a cluster repository may use the leader's dedicated credential.
    /// Local credentials remain under the custody of their space.
    fn discovery_credential(&self, source: &Source) -> Result<Option<(u64, CustodialSealed)>> {
        if source.space_id.is_some() || matches!(source.origin, SourceOrigin::SourceImage(_)) {
            return Ok(None);
        }
        self.source_secret(source)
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
                        | SPACE_SERVICE_ACCOUNT
                        | CLUSTER_SERVICE_ACCOUNT
                )
        })
    }

    /// Resolve the principal in the same committed read as the session checks.
    pub fn session_identity(&self, caller: Caller, now: i64) -> Result<Identity> {
        let (subject, expires_at) = State::Committed(self).session(caller, now)?;
        Ok(bind_session(
            self.verified(),
            caller,
            subject,
            expires_at,
            self.head().map_or(0, |h| h.block_seq.0),
        ))
    }

    /// Authenticated session ceiling for connections reading the committed head.
    pub fn session_expiry(&self, caller: Caller, now: i64) -> Result<i64> {
        State::Committed(self)
            .session(caller, now)
            .map(|(_, expiry)| expiry)
    }
}

fn session_principal(caller: Caller, subject: Subject) -> (SessionKind, u64) {
    match (caller, subject) {
        (Caller::UserSession(_), Subject::User(id)) => (SessionKind::User, id),
        (Caller::AgentSession(_), Subject::User(id)) => (SessionKind::Agent, id),
        (Caller::InstanceSession(_), Subject::SpaceServiceAccount(id)) => {
            (SessionKind::Instance, id)
        }
        (Caller::InstanceSession(_), Subject::ClusterServiceAccount(id)) => {
            (SessionKind::ClusterInstance, id)
        }
        _ => unreachable!("a session binds one subject of its kind"),
    }
}

/// Give a newly bound client enough context to make a release request
/// without first asking the leader to construct the message to sign.
pub(crate) fn bind_session(
    control: &::control::Verified,
    caller: Caller,
    subject: Subject,
    expires_at: i64,
    observed_block: u64,
) -> Identity {
    let (kind, principal_id) = session_principal(caller, subject);
    Identity {
        kind,
        caller,
        principal_id,
        expires_at,
        cluster: control.cluster_id,
        write_trust: control.state.verification.value.write_trust,
        observed_block,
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
            Caller::UserSession(_) | Caller::AgentSession(_) => None,
            Caller::InstanceSession(id) => Some(InstanceSessionId(id)),
            Caller::NodeInvite(id) => {
                invite(AuthorKind::NodeInvite, id, ENROLLMENT_REQUEST)?;
                return self.verify_node_invite(op);
            }
            Caller::AgentSessionInvite(copy_id) => {
                let copy = state.require::<AgentSessionInviteKey>(copy_id)?;
                invite(
                    AuthorKind::AgentSessionInvite,
                    copy.invite_id,
                    REQUEST_AGENT_SESSION,
                )?;
                return state.check_copy_issuer(&datamodel::authority::CopyKey::Agent(copy));
            }
            Caller::ControlPrincipal(id) => {
                if !matches!(
                    h.operation_id,
                    ACME_ATTEMPT_FAILURE
                        | datamodel::operation_id::cluster::REPORT_INVENTORY
                        | datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY
                ) {
                    return Err(Error::Denied);
                }
                let control = &self.verified().state;
                return crate::verifier::proof::require(
                    h.session.is_none()
                        && h.author_kind == AuthorKind::ControlPrincipal
                        && h.author == u64::from(id)
                        && (h.operation_id
                            == datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY
                            && ::control::is_distributor(control, id)
                            || ::control::is_member(control, id)
                            || ::control::entitlement(control, id).is_some()),
                );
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
                            | ACME_ATTEMPT_REPORT
                            | ACME_ATTEMPT_CERTIFICATE
                    )
                {
                    return Err(Error::Denied);
                }
                return crate::resources::member_status(
                    state.require_view::<Node>(id)?.unredacted().status(),
                );
            }
        };
        let (subject, _) = state.session(caller, self.now.max(self.time()))?;
        let (kind, id) = session_principal(caller, subject);
        if (h.author_kind, h.author, &h.session) != (kind.author_kind(), id, &session) {
            return Err(Error::Denied);
        }
        if let Caller::AgentSession(session) = caller
            && h.operation_id == REVOKE_AGENT_SESSION
            && !matches!(op.changes.as_slice(), [crate::Change::Update { entity: crate::EntityView::AgentSession(s), .. }] if s.unredacted().id() == session)
        {
            return Err(Error::Denied);
        }
        Permissions::load(&state, subject, matches!(caller, Caller::AgentSession(_)))?
            .authorize(self, op)
    }
}

impl Engine {
    pub(crate) fn signing_heads(
        &self,
        owner: u64,
    ) -> Result<Vec<datamodel::protocols::AuthorisationHead>> {
        let permissions = Permissions::load(&State::Committed(self), Subject::User(owner), false)?;
        let mut heads = vec![self.authorisation_head(0)];
        for space in self.live(series::SPACE) {
            if permissions.space_visible(space) {
                heads.push(self.authorisation_head(space));
            }
        }
        Ok(heads)
    }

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
    ) -> Result<(ContainerSource, Option<(u64, CustodialSealed)>)> {
        let deployment = State::Committed(self).require_view::<Deployment>(id)?;
        let space = deployment.unredacted().space_id();
        let source_id = deployment
            .unredacted()
            .spec()
            .as_container()
            .source_ref()
            .source_id();
        let permissions = self.permissions(caller, now)?;
        granted(
            permissions.deployment(AuthzDeploymentPermission::View, space.0, Some(id))
                && permissions.source(AuthzSourcePermission::Use, space.0, source_id),
        )?;
        let input = deployment
            .redacted()
            .spec()
            .as_container()
            .container()
            .source()
            .to_owned_record()?;
        let source = self
            .latest::<Source>(source_id)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        granted(
            crate::sources::available(&source, space)
                && crate::sources::matches_origin(&source.origin, &input),
        )?;
        Ok((input, self.discovery_credential(&source)?))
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
            let user = state.human(caller, now)?;
            granted(
                Permissions::load(&state, Subject::User(user), false)?
                    .cluster(AuthzClusterPermission::Configure),
            )?;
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
                    author_kind: AuthorKind::User,
                    author: user,
                    session: None,
                    author_time: now,
                    nonce: None,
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
                .asset(AuthzAssetPermission::View, asset.space_id.0),
        )?;
        Ok(asset)
    }

    pub fn reveal_secret(&self, caller: Caller, now: i64, r: SecretRef) -> Result<CustodialSealed> {
        let secret = self
            .version_view::<Secret>(r.secret_id, r.version.0)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        let visible = secret.unredacted();
        granted(
            !visible
                .purpose()
                .is_some_and(SystemSecretPurpose::is_internal)
                && self.permissions(caller, now)?.secret(
                    AuthzSecretPermission::Reveal,
                    visible.space_id().map(|s| s.0),
                ),
        )?;
        Ok(secret
            .redacted()
            .sealed()
            .ok_or(Error::Denied)?
            .to_owned_record()?)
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
                && self.latest_view::<Space>(space)?.value.is_some()
            {
                return Ok(expiry);
            }
        }
        Err(Error::Denied)
    }
}
