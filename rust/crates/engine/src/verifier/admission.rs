//! Author checks on the leader use the same proof bytes as the independent
//! reader. The writer already has authenticated predecessors and staged
//! reverse references. It does not maintain a second copy of the history.
use super::proof::{ed, require, valid_public};
use super::*;
use crate::{
    WriteContext,
    delta::Delta,
    permissions::{State, Subject},
};
use datamodel::{
    authority::{ProofScheme, WriteProof, admission},
    block::{
        AuthorKind, EventHeader, EventHeaderSession as Session, Mutation, MutationBody, WriteEvent,
    },
};

/// Request identity is cluster-wide. Ordering by author time first lets
/// us expire requests and check membership using a single index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Marker {
    authored: i64,
    kind: u8,
    author: u64,
    nonce: [u8; 8],
}

pub(crate) fn marker(h: &EventHeader) -> Option<Marker> {
    Some(Marker {
        authored: h.author_time,
        kind: h.author_kind as u8,
        author: h.author,
        nonce: h.nonce?,
    })
}

pub(crate) fn committed_marker(e: &WriteEvent) -> Option<Marker> {
    marker(&e.header)
}

pub(crate) const REQUEST_WINDOW: i64 = 300_000;

/// The signers of the root sign at different times.
pub(crate) const ROOT_WINDOW: i64 = 7 * 24 * 3_600_000;

#[derive(Default, Debug)]
pub(crate) struct ReplayWindow {
    // A bare MatDB snapshot lacks recent request identities. Until log
    // recovery fills them in, only accept proposals newer than the snapshot.
    checkpoint: Option<i64>,
    entries: BTreeSet<Marker>,
    root: BTreeSet<Marker>,
}

impl ReplayWindow {
    pub(crate) fn from_checkpoint(checkpoint: Option<i64>) -> Self {
        Self {
            checkpoint,
            ..Default::default()
        }
    }

    pub(crate) fn check(&self, key: &Marker, at: i64) -> Result<()> {
        let root = key.kind == AuthorKind::Root as u8;
        let (window, entries) = if root {
            (ROOT_WINDOW, &self.root)
        } else {
            (REQUEST_WINDOW, &self.entries)
        };
        require(
            (0..=window).contains(&at.saturating_sub(key.authored))
                && self.checkpoint.is_none_or(|t| key.authored > t)
                && !entries.contains(key),
        )
    }

    pub(crate) fn check_block(&self, block: &datamodel::block::Block) -> Result<()> {
        self.check_headers(block.time, block.writes.iter().map(|e| &e.header))?;
        Ok(())
    }

    fn check_headers<'a>(
        &self,
        at: i64,
        headers: impl Iterator<Item = &'a EventHeader>,
    ) -> Result<BTreeSet<Marker>> {
        let mut batch = BTreeSet::new();
        for header in headers {
            require(!header.requires_nonce() || header.nonce.is_some())?;
            if let Some(key) = marker(header) {
                self.check(&key, at)?;
                require(batch.insert(key))?;
            }
        }
        Ok(batch)
    }

    pub(crate) fn advance(&mut self, at: i64, additions: impl IntoIterator<Item = Marker>) {
        for key in additions {
            if key.kind == AuthorKind::Root as u8 {
                self.root.insert(key);
            } else {
                self.entries.insert(key);
            }
        }
        for (entries, window) in [
            (&mut self.entries, REQUEST_WINDOW),
            (&mut self.root, ROOT_WINDOW),
        ] {
            while entries
                .first()
                .is_some_and(|k| at.saturating_sub(k.authored) > window)
            {
                entries.pop_first();
            }
        }
    }
}

impl CoreVerifier {
    pub(super) fn fresh_proofs(&self, f: &CoreStreamFrame) -> Result<BTreeSet<Marker>> {
        self.replay
            .check_headers(f.time, f.events.iter().map(|e| &e.header))
    }
}

impl WriteContext<'_> {
    fn live_credential(
        &self,
        owner: u64,
        parent: u64,
    ) -> Result<datamodel::views::core::UserKeyView> {
        let key = self.view().require_view::<UserKey>(parent)?;
        require(
            key.user_id() == owner
                && key.status() == UserKeyStatus::Active
                && self
                    .view()
                    .require_view::<User>(owner)?
                    .unredacted()
                    .status()
                    == UserStatus::Active,
        )?;
        Ok(key)
    }

    pub(crate) fn signing_context(
        &self,
        h: &EventHeader,
        delta: &Delta,
        previous: Option<[u8; 32]>,
    ) -> Result<Option<[u8; 32]>> {
        // Enrolment proofs and leader consequences have their own rules.
        if !matches!(
            h.author_kind,
            AuthorKind::User | AuthorKind::Agent | AuthorKind::Root
        ) && !h.author_kind.is_service_account()
        {
            return Ok(None);
        }
        let keys = if h.operation_id == client::USER_APPROVAL {
            let view = self.view();
            let first_core = delta.items.iter().find(|i| !reported(i.header.entity_type));
            let id = first_core.ok_or(Error::Denied)?.header.entity_id;
            let mut keys = vec![];
            for (_, id) in view.referring_to(USER, id).filter(|(s, _)| *s == USER_KEY) {
                let k = view.require_view::<UserKey>(id)?;
                if k.status() == UserKeyStatus::Active {
                    keys.push(k);
                }
            }
            require(!keys.is_empty())?;
            keys.sort_by_key(|k| k.id());
            Some(admission(keys.iter().map(|k| k.as_ref())))
        } else {
            None
        };
        Ok(datamodel::authorisation::signing_context(previous, keys))
    }

    pub(crate) fn check_write_signature(
        &self,
        h: &EventHeader,
        sig: Option<&NonEmptyBytes>,
        delta: &Delta,
        context: Option<[u8; 32]>,
    ) -> Result<()> {
        // Minting has its own node-write proof over the original offer
        // and recovery hash. custody.rs checks it before allocating IDs.
        if h.author_kind == AuthorKind::ControlPrincipal
            && h.operation_id == cluster::ACQUIRE_CUSTODY
        {
            return Ok(());
        }
        // Members sign even reported-only proposals. Leader statements
        // outside the cluster API use the block seal.
        let member_write = matches!(
            h.author_kind,
            AuthorKind::Node | AuthorKind::ControlPrincipal
        ) && h.operation_id >> 16 == cluster::NODE_REPORT >> 16;
        #[cfg(any(test, feature = "runtime-fixtures"))]
        let fixture = self.engine.fixture_unsigned;
        #[cfg(not(any(test, feature = "runtime-fixtures")))]
        let fixture = false;
        if sig.is_none() && (member_write || h.author_kind.is_service_account()) {
            return require(fixture && member_write);
        }
        // Whether a write needs a proof depends on what it touches. The
        // proof itself binds the entire proposal, including reported fields.
        let first_core = delta.items.iter().find(|i| !reported(i.header.entity_type));
        if matches!(h.author_kind, AuthorKind::User | AuthorKind::Agent) {
            require(h.session.is_none())?;
        }
        if sig.is_none()
            && !fixture
            && h.operation_id >> 16 != datamodel::operation_id::SYSTEM >> 16
            && first_core.is_some()
        {
            let trust = self.verified().state.verification.value.write_trust;
            require(trust == WriteTrust::TrustedLeader)?;
            // The trusted leader constructs resets. Human clients sign all
            // ordinary core proposals even when history is not verified.
            return require(match h.author_kind {
                AuthorKind::User => h.operation_id == client::RESET_NIX_STORE,
                AuthorKind::Agent
                | AuthorKind::Root
                | AuthorKind::UserInvite
                | AuthorKind::UserRecovery => false,
                _ => true,
            });
        }
        let machine =
            member_write || h.author_kind == AuthorKind::Node || h.author_kind.is_service_account();
        let root = matches!(
            h.operation_id,
            client::ADMIT_ADMIN
                | client::RECOVER_ROOT_ADMIN
                | client::REWRAP_RECOVERY
                | client::RETIRE_RECOVERY_COPIES
        );
        if !matches!(h.author_kind, AuthorKind::User | AuthorKind::Agent) && !machine && !root {
            return Ok(());
        }
        if machine && sig.is_none() {
            return Ok(());
        }
        let view = self.view();
        let op = h.operation_id;
        // Read-session revocation can omit a proof. If supplied, the proof
        // must still authenticate the proposal.
        if first_core.is_none() && sig.is_none() {
            return Ok(());
        }
        if sig.is_some() {
            require(
                self.engine
                    .head()
                    .is_none_or(|head| self.time() >= head.time),
            )?;
        }
        let credential = matches!(
            op,
            client::ENABLE_WRITES | client::REVOKE_USER_KEY | client::REGISTER_USER_KEY
        ) && delta.affects(&[USER_KEY, USER_SIGNING_KEY]);
        if credential && fixture && sig.is_none() {
            return Ok(());
        }
        if sig.is_none() {
            // A fixture that leaves its writes unsigned still enforces
            // credential bindings.
            if op == client::USER_APPROVAL {
                let candidate = first_core.ok_or(Error::Denied)?.header.entity_id;
                require(
                    !view
                        .referring_to(USER, candidate)
                        .any(|(ty, _)| ty == USER_KEY),
                )?;
            }
            return require(
                !view
                    .referring_to(USER, h.author)
                    .any(|(ty, _)| ty == USER_KEY),
            );
        }
        let tenant = self.verified().cluster_id;
        let mut mutations = Vec::with_capacity(delta.items.len());
        for i in &delta.items {
            let payload = i.value.as_ref().map(|v| v.as_bytes().to_vec());
            mutations.push(Mutation {
                header: i.header.clone(),
                body: MutationBody { payload },
            });
        }
        let event = CoreEvent::from_full(&WriteEvent {
            header: h.clone(),
            signature: sig.cloned(),
            mutations,
        });
        if root {
            return proof::verify_root_write(self.verified(), &event, self.time(), context);
        }
        let proof = proof::decode_proof(&event, self.time())?;
        let permanent = credential
            || event.requires_user_key::<Error>(
                |id| Ok(view.require_view::<Node>(id)?.unredacted().status()),
                || {
                    Ok(view
                        .require_view::<SystemConfig>(1)?
                        .unredacted()
                        .settings()
                        .auth()
                        .public_origin()
                        .map(str::to_owned))
                },
            )?;
        if permanent {
            require(h.author_kind == AuthorKind::User)?;
        } else {
            require(proof.scheme == ProofScheme::Ed25519)?;
        }
        if machine {
            let digest = proof
                .challenge(&tenant, &event, context)
                .map_err(|_| Error::Denied)?;
            return match (h.author_kind, &h.session) {
                (AuthorKind::ControlPrincipal, None) if proof.key_id == h.author => {
                    let id = u32::try_from(h.author).map_err(|_| Error::Denied)?;
                    let p =
                        ::control::principal(&self.verified().state, id).ok_or(Error::Denied)?;
                    ed(&p.keys.signing_key.public_key, &digest, &proof.signature)
                }
                (AuthorKind::Node, None) if proof.key_id == h.author => ed(
                    view.require_view::<Node>(h.author)?
                        .unredacted()
                        .signing_key()
                        .public_key(),
                    &digest,
                    &proof.signature,
                ),
                (kind, Some(Session::InstanceSessionId(id)))
                    if kind.is_service_account() && proof.key_id == *id =>
                {
                    let session = view.require_view::<InstanceSession>(*id)?;
                    let k = session.unredacted();
                    let account = k.service_account();
                    require(account.id() == h.author && account.author_kind() == kind)?;
                    ed(
                        &k.signing_public_key().ok_or(Error::Denied)?,
                        &digest,
                        &proof.signature,
                    )
                }
                _ => Err(Error::Denied),
            };
        }
        if permanent {
            let key = self.live_credential(h.author, proof.key_id)?;
            if op == client::ENABLE_WRITES {
                let Some(EntityView::UserSigningKey(k)) = &delta.items[0].value else {
                    return Err(Error::Denied);
                };
                require(k.user_key_id() == key.id())?;
            }
            let policy = self.user_key_policy.as_ref().ok_or(Error::Denied)?;
            require(policy.tenant == tenant)?;
            return policy.user_key(
                key.as_ref(),
                &proof,
                &event,
                context,
                self.passkey_prefix.as_ref(),
            );
        }
        let digest = proof
            .challenge(&tenant, &event, context)
            .map_err(|_| Error::Denied)?;
        let at = self.now.max(self.time());
        let pk = match h.author_kind {
            AuthorKind::User => {
                let row = self
                    .latest_view::<UserSigningKey>(proof.key_id)?
                    .ok_or(Error::Denied)?;
                let k = row.value.ok_or(Error::Denied)?;
                require(
                    k.user_id() == h.author
                        && user_signer_active(
                            k.status(),
                            k.lifetime(),
                            row.metadata.acceptance.time,
                            at,
                        ),
                )?;
                self.live_credential(h.author, k.user_key_id())?;
                if op == client::APPROVE_AGENT_KEY {
                    let Some(EntityView::AgentSigningKey(delegated)) = &delta.items[0].value else {
                        return Err(Error::Denied);
                    };
                    require(delegated.user_key_id() == Some(k.user_key_id()))?;
                }
                k.public_key()
            }
            AuthorKind::Agent => {
                let row = self
                    .latest_view::<AgentSigningKey>(proof.key_id)?
                    .ok_or(Error::Denied)?;
                let k = row.value.ok_or(Error::Denied)?;
                require(k.user_id() == h.author)?;
                if matches!(
                    op,
                    client::COLLECT_AGENT_SESSION | client::REVOKE_AGENT_SIGNING_KEY
                ) {
                    require(k.id() == delta.items[0].header.entity_id)?;
                }
                if op == client::COLLECT_AGENT_SESSION {
                    require(
                        k.status() == AgentSigningKeyStatus::AwaitingCollection
                            && datamodel::authority::agent_collection_open(
                                row.metadata.acceptance.time,
                                at,
                            ),
                    )?;
                } else {
                    require(agent::active(
                        k.status(),
                        k.lifetime(),
                        row.metadata.acceptance.time,
                        at,
                    ))?;
                }
                self.live_credential(h.author, k.user_key_id().ok_or(Error::Denied)?)?;
                k.public_key()
            }
            _ => return Err(Error::Denied),
        };
        ed(&pk, &digest, &proof.signature)
    }
}

use crate::{Caller, Change, Engine, EntityView, Operation};
use datamodel::{block::MutationHeader, protocols::SigningContext};

pub(super) fn user_signer_active(
    status: UserSigningKeyStatus,
    lifetime: i64,
    accepted: i64,
    at: i64,
) -> bool {
    status == UserSigningKeyStatus::Active
        && (accepted..accepted.saturating_add(lifetime)).contains(&at)
}

impl Operation {
    fn ordinary_user_write(&self) -> bool {
        matches!(
            self.header.operation_id,
            client::USER_APPROVAL | client::ENTITY_WRITES | client::DEPLOYMENT_MOVE
        )
    }

    /// The permanent-key requirement for ordinary writes depends on the
    /// target state. The writer checks that after assigning entity IDs.
    pub fn supports_user_key(&self) -> bool {
        self.header.author_kind == AuthorKind::User
            && (self.ordinary_user_write()
                || matches!(
                    self.header.operation_id,
                    client::ENABLE_WRITES | client::REGISTER_USER_KEY | client::REVOKE_USER_KEY
                ))
    }

    pub fn needs_challenge(&self) -> bool {
        self.supports_user_key()
            && self
                .signature
                .as_ref()
                .is_some_and(|s| WriteProof::uses_passkey(&s.0))
    }
}

impl Engine {
    /// Only called after authenticating the owner of the account view.
    pub fn signing_context(
        &self,
        owner: u64,
        at: i64,
        rp_id: &str,
        nonce: [u8; 16],
    ) -> Result<Option<SigningContext>> {
        let Some(control) = self.control() else {
            return Ok(None);
        };
        let write_trust = control.state.verification.value.write_trust;
        let mut credentials = Vec::new();
        let mut signing_keys = Vec::new();
        let mut agent_keys = Vec::new();
        for (s, id) in self
            .indexes()
            .laws
            .references
            .committed_referring_to(USER, owner)
        {
            match s {
                USER_KEY => credentials.push(
                    self.latest::<UserKey>(id)?
                        .and_then(|r| r.value)
                        .ok_or(Error::Denied)?,
                ),
                AGENT_SIGNING_KEY => {
                    let record = self
                        .latest_view::<AgentSigningKey>(id)?
                        .ok_or(Error::Denied)?;
                    let k = record.value.ok_or(Error::Denied)?;
                    if agent::revocable(
                        k.status(),
                        k.lifetime(),
                        record.metadata.acceptance.time,
                        at,
                    ) {
                        agent_keys.push((k.to_owned_record()?, record.metadata.acceptance.time));
                    }
                }
                USER_SIGNING_KEY => {
                    let row = self
                        .latest_view::<UserSigningKey>(id)?
                        .ok_or(Error::Denied)?;
                    let k = row.value.ok_or(Error::Denied)?;
                    if user_signer_active(
                        k.status(),
                        k.lifetime(),
                        row.metadata.acceptance.time,
                        at,
                    ) {
                        signing_keys.push((k.to_owned_record()?, row.metadata.acceptance.time));
                    }
                }
                _ => {}
            }
        }
        if credentials.is_empty() {
            return Ok(None);
        }
        credentials.sort_by_key(|k| k.id);
        let active = |id| {
            credentials
                .iter()
                .any(|c| c.id == id && c.status == UserKeyStatus::Active)
        };
        signing_keys.retain(|(k, _)| active(k.user_key_id));
        agent_keys.retain(|(k, _)| k.user_key_id.is_some_and(active));
        agent_keys.sort_by_key(|(k, _)| k.id);
        signing_keys.sort_by_key(|(k, _)| k.id);
        let (signing_keys, signing_key_times) = signing_keys.into_iter().unzip();
        let (agent_keys, agent_key_times) = agent_keys.into_iter().unzip();
        let row = self.latest_view::<User>(owner)?.ok_or(Error::Denied)?;
        let user = row.value.ok_or(Error::Denied)?;
        Ok(Some(SigningContext {
            authorisation: self.signing_heads(owner)?,
            anchor: self.authorisation_anchor(),
            write_trust,
            signing_key_times,
            agent_key_times,
            tenant: control.cluster_id,
            nonce,
            user_handle: user.redacted().web_authn_id().to_vec(),
            credentials,
            signing_keys,
            agent_keys,
            pending_keys: vec![],
            relying_party_id: rp_id.into(),
            issued_at: at,
        }))
    }

    pub fn pending_credentials(&self, caller: Caller, now: i64) -> Result<Vec<UserKey>> {
        require(
            matches!(caller, Caller::UserSession(_))
                && self.permissions(caller, now)?.is_cluster_admin(),
        )?;
        let mut keys = vec![];
        let state = State::Committed(self);
        for &user in &self.indexes().laws.access.pending_users {
            keys.extend(state.live_keys(user)?);
        }
        keys.sort_by_key(|k| k.id);
        Ok(keys)
    }

    /// The connection owns the fresh challenge. Consume it even if the
    /// attempted proof fails. Only admitted credentials may issue another.
    pub fn credential_write(
        &mut self,
        now: i64,
        caller: Caller,
        policy: &AuthorityPolicy,
        nonce: impl Into<Option<[u8; 16]>>,
        op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        let nonce = nonce.into();
        require(
            op.supports_user_key()
                && op.signature.is_some()
                && (!op.needs_challenge() || nonce.is_some()),
        )?;
        self.write(now, |w| {
            let h = &op.header;
            let view = w.view();
            w.check_user_caller(caller, h)?;
            require(h.author_kind == AuthorKind::User && w.verified().cluster_id == policy.tenant)?;
            let mut policy = policy.clone();
            if let Some(config) = view.latest_view::<SystemConfig>(1)? {
                policy.set_public_origin(config.unredacted().settings().auth().public_origin())?;
            } else {
                policy.set_public_origin(None)?;
            }
            // These writes still go through ordinary authorisation, ID assignment
            // and law checks. Verify the proof against the accepted write.
            w.passkey_prefix = nonce;
            w.user_key_policy = Some(policy);
            if op.ordinary_user_write() {
                return w.submit_as(caller, op);
            }
            if h.operation_id == client::REVOKE_USER_KEY {
                return w.revoke(op, |w, op| w.authorize(caller, op));
            }
            let mut changes = op.changes;
            match (h.operation_id, changes.as_mut_slice()) {
                (client::ENABLE_WRITES, [Change::Create(EntityView::UserSigningKey(k))]) => {
                    require(
                        k.id() == 0 && k.user_id() == h.author && valid_public(&k.public_key()),
                    )?;
                    *k = k.with(|e| e.id(w.next_id(USER_SIGNING_KEY)))?;
                }
                (client::REGISTER_USER_KEY, [Change::Create(EntityView::UserKey(k))]) => {
                    require(k.id() == 0 && k.user_id() == h.author)?;
                    proof::validate_credential(k.material())?;
                    *k = k.with(|e| e.id(w.next_id(USER_KEY)))?;
                }
                _ => return Err(Error::Denied),
            }
            let delta = w.prepare_changes(changes)?;
            w.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
        })
    }
}

impl WriteContext<'_> {
    /// The transport identifies the user and the class of caller. Its
    /// bearer neither grants signing authority nor enters the signed bytes.
    pub(super) fn check_user_caller(&self, caller: Caller, h: &EventHeader) -> Result<()> {
        let kind = match caller {
            Caller::UserSession(_) => AuthorKind::User,
            Caller::AgentSession(_) => AuthorKind::Agent,
            _ => return Err(Error::Denied),
        };
        let (subject, _) = State::Writer(self).session(caller, self.now.max(self.time()))?;
        require(h.session.is_none() && h.author_kind == kind && subject == Subject::User(h.author))
    }

    pub(crate) fn revoke_user_signing_key(
        &mut self,
        caller: Caller,
        op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.check_user_caller(caller, &op.header)?;
        let [
            Change::Update {
                entity: EntityView::UserSigningKey(k),
                ..
            },
        ] = op.changes.as_slice()
        else {
            return Err(Error::Denied);
        };
        require(
            op.header.author_kind == AuthorKind::User
                && k.user_id() == op.header.author
                && k.status() == UserSigningKeyStatus::Revoked,
        )?;
        let delta = self.prepare_changes(op.changes)?;
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
    }
}

impl WriteContext<'_> {
    pub(crate) fn verify_root_proposal(
        &self,
        op: &Operation,
        proposal: datamodel::protocols::ProposedWrite,
    ) -> Result<()> {
        require(
            self.engine
                .head()
                .is_none_or(|head| self.time() >= head.time),
        )?;
        require(
            op.header.author_kind == AuthorKind::Root
                && op.signature.as_ref().is_some_and(|s| !s.0.is_empty()),
        )?;
        if op.header.author != u64::from(self.verified().control_seq) {
            return Err(Error::Stale);
        }
        // Check the proposed shape before allocation. The staged result
        // determines the context for threshold verification in apply_submitted.
        require(
            op.header == proposal.header.into()
                && op.changes.iter().map(Mutation::from).eq(proposal.mutations),
        )
    }

    pub(crate) fn replay_root_write(
        &self,
        event: &WriteEvent,
        context: Option<[u8; 32]>,
    ) -> Result<()> {
        if !matches!(
            event.header.operation_id,
            client::ADMIT_ADMIN
                | client::RECOVER_ROOT_ADMIN
                | client::REWRAP_RECOVERY
                | client::RETIRE_RECOVERY_COPIES
        ) {
            return Ok(());
        }
        proof::verify_root_write(
            self.verified(),
            &CoreEvent::from_full(event),
            self.time(),
            context,
        )
    }
}

impl Engine {
    /// Both root operations install a permanent key. The new owner signs
    /// in separately to obtain a read bearer.
    pub fn admit_admin(&mut self, now: i64, mut op: Operation) -> Result<()> {
        self.write(now, |w| {
            let h = &op.header;
            let template = w.view().require_view::<ClusterGrantTemplate>(1)?;
            require(
                template.builtin() == ClusterTemplateBuiltin::ClusterAdmin
                    && template.name() == "cluster_admin",
            )?;
            let [
                Change::Create(EntityView::User(u)),
                Change::Create(EntityView::UserProfile(profile)),
                _,
                Change::Create(EntityView::UserKey(k)),
            ] = op.changes.as_slice()
            else {
                return Err(Error::Denied);
            };
            let name = profile.redacted().name().ok_or(Error::Denied)?;
            let handle = u.redacted().web_authn_id();
            require(!name.is_empty() && name.trim() == name && (1..=64).contains(&handle.len()))?;
            proof::validate_credential(k.material())?;
            let proposal = datamodel::authority::admin_proposal(
                h.author,
                h.author_time,
                h.nonce.ok_or(Error::Denied)?,
                name.to_owned(),
                handle.to_vec(),
                k.owned().material,
            );
            w.verify_root_proposal(&op, proposal)?;
            w.assign_ids(&mut op.changes)?;
            let Change::Create(user) = &op.changes[0] else {
                unreachable!()
            };
            let user = user.id();
            for m in &mut op.changes[2..] {
                let Change::Create(e) = m else { unreachable!() };
                match e {
                    EntityView::ClusterGrant(g) => {
                        let users = ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers {
                            users: vec![user],
                        });
                        *g = g.with(|e| e.subjects(users))?;
                    }
                    EntityView::UserKey(k) => *k = k.with(|e| e.user_id(user))?,
                    _ => {}
                }
            }
            let delta = w.prepare_changes(op.changes)?;
            w.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
            Ok(())
        })
    }

    pub fn recover_admin(&mut self, now: i64, mut op: Operation) -> Result<()> {
        self.write(now, |w| {
            let Some(Change::Create(EntityView::UserKey(new))) = op.changes.last() else {
                return Err(Error::Denied);
            };
            let admin = State::Writer(w)
                .root_admin(new.user_id())?
                .ok_or(Error::Denied)?;
            proof::validate_credential(new.material())?;
            let expected = datamodel::authority::root_recovery(
                op.header.author,
                op.header.author_time,
                op.header.nonce.ok_or(Error::Denied)?,
                &admin,
                new.owned().material,
            )?;
            w.verify_root_proposal(&op, expected)?;
            let Some(Change::Create(EntityView::UserKey(new))) = op.changes.last_mut() else {
                unreachable!()
            };
            *new = new.with(|e| e.id(w.next_id(USER_KEY)))?;
            let delta = w.prepare_changes(op.changes)?;
            w.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
            w.end_sessions(admin.user_id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(kind: AuthorKind, authored: i64) -> Marker {
        Marker {
            authored,
            kind: kind as u8,
            author: 1,
            nonce: [1; 8],
        }
    }

    #[test]
    fn a_write_of_the_root_is_accepted_once_within_seven_days() {
        const DAY: i64 = 24 * 3_600_000;
        let root = marker(AuthorKind::Root, 0);
        let user = marker(AuthorKind::User, 0);
        let mut window = ReplayWindow::default();
        assert!(window.check(&root, 6 * DAY).is_ok());
        assert!(window.check(&root, 7 * DAY + 1).is_err());
        assert!(window.check(&user, REQUEST_WINDOW).is_ok());
        assert!(window.check(&user, REQUEST_WINDOW + 1).is_err());

        // A later write does not expire the marker of the root with the
        // markers of other authors.
        window.advance(1, [root, user]);
        window.advance(DAY, [marker(AuthorKind::User, DAY)]);
        assert!(window.check(&root, 2 * DAY).is_err());
        assert_eq!((window.root.len(), window.entries.len()), (1, 1));
        window.advance(7 * DAY + 1, []);
        assert!(window.root.is_empty());

        // A standalone checkpoint must fail closed at equality until the
        // event log supplies all unexpired request identities.
        let recovered = ReplayWindow::from_checkpoint(Some(3 * DAY));
        assert!(
            recovered
                .check(&marker(AuthorKind::Root, 3 * DAY), 4 * DAY)
                .is_err()
        );
        assert!(
            recovered
                .check(&marker(AuthorKind::Root, 3 * DAY + 1), 4 * DAY)
                .is_ok()
        );
        assert!(
            recovered
                .check(&marker(AuthorKind::User, 4 * DAY), 4 * DAY)
                .is_ok()
        );
    }
}
