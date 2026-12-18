//! Author checks on the primary use the same proof bytes as the independent
//! reader. The writer already has authenticated predecessors and staged
//! reverse references. It does not maintain a second copy of the history.
use super::proof::{ed, require, valid_public};
use super::*;
use crate::{WriteContext, delta::Delta};
use datamodel::{
    Record,
    authority::{WriteProof, admission},
    block::{
        AuthorKind, EventHeader, EventHeaderSession as Session, Mutation, MutationBody, WriteEvent,
    },
};
use sha2::{Digest, Sha256};

pub(crate) type Marker = [u8; 32];

/// Scope by the signing namespace. Two sessions can have identical numeric
/// key IDs. A link copy has its own key even when the parent is shared.
pub(crate) fn marker(h: &EventHeader, raw: Option<&[u8]>) -> Option<Marker> {
    let p = WriteProof::decode(raw?).ok()?;
    let kind = match (&h.session, h.operation_id) {
        _ if p.assertion.is_some() => 1,
        (
            _,
            client::ENABLE_WRITES
            | client::REVOKE_USER_KEY
            | client::REGISTER_USER_KEY
            | client::PASSKEY_LOGIN
            | client::PASSKEY_REGISTER
            | client::DELETE_PASSKEY,
        ) => 1,
        (Some(Session::UserSessionId(_)), _) => 2,
        (Some(Session::AgentSessionId(_)), _) => 3,
        (Some(Session::InstanceSessionId(_)), _) => 4,
        _ => 0,
    };
    let digest = Sha256::new()
        .chain_update([h.author_kind as u8, kind])
        .chain_update(p.key_id.to_be_bytes())
        .chain_update(p.nonce);
    Some(digest.finalize().into())
}

/// Permanent copy key uniqueness replaces the replay window on deferred creates.
pub(crate) fn committed_marker(e: &WriteEvent) -> Option<(Marker, i64)> {
    if e.header.operation_id == client::ENTITY_WRITES
        && matches!(e.mutations.as_slice(),
            [m] if matches!(m.header.entity_type, USER_INVITE_KEY | NODE_INVITE_KEY | USER_RECOVERY_KEY)
        )
    {
        return None;
    }
    marker(&e.header, e.signature.as_ref().map(|s| s.0.as_slice()))
        .map(|m| (m, e.header.author_time))
}

#[derive(Default, Debug)]
pub(crate) struct ReplayWindow {
    // A materialised head has no historical signatures. A fresh proposal
    // must postdate that checkpoint. Replaying a log reconstructs the rest.
    pub(crate) checkpoint: Option<i64>,
    entries: BTreeMap<Marker, i64>,
    by_time: BTreeSet<(i64, Marker)>,
}

impl ReplayWindow {
    pub(crate) fn from_checkpoint(checkpoint: Option<i64>) -> Self {
        Self {
            checkpoint,
            ..Default::default()
        }
    }
    pub(crate) fn check(&self, key: &Marker, authored: i64, at: i64) -> Result<()> {
        require(
            self.checkpoint.is_none_or(|t| authored > t)
                && self
                    .entries
                    .get(key)
                    .is_none_or(|t| at.saturating_sub(*t) > 300_000),
        )
    }

    pub(crate) fn advance(&mut self, at: i64, additions: impl IntoIterator<Item = (Marker, i64)>) {
        while let Some(&(t, k)) = self.by_time.first() {
            if at.saturating_sub(t) <= 300_000 {
                break;
            }
            self.by_time.pop_first();
            self.entries.remove(&k);
        }
        for (k, t) in additions {
            if let Some(old) = self.entries.insert(k, t) {
                self.by_time.remove(&(old, k));
            }
            self.by_time.insert((t, k));
        }
    }
}

impl CoreVerifier {
    pub(super) fn fresh_proofs(&self, f: &CoreStreamFrame) -> Result<BTreeMap<Marker, i64>> {
        let mut batch = BTreeMap::new();
        for e in &f.events {
            if operation::copy_create(e) {
                continue;
            }
            if let Some(k) = marker(&e.header, e.signature.as_deref()) {
                self.replay.check(&k, e.header.author_time, f.time)?;
                require(batch.insert(k, e.header.author_time).is_none())?;
            }
        }
        Ok(batch)
    }
}

impl WriteContext<'_> {
    fn live_credential(&self, owner: u64, parent: u64) -> Result<UserKey> {
        let key = self.view().require::<UserKey>(parent)?;
        require(
            key.user_id == owner
                && key.revoked_at.is_none()
                && self.view().require::<User>(owner)?.unredacted.status == UserStatus::Active,
        )?;
        Ok(key)
    }

    pub(crate) fn check_session_signature(
        &self,
        h: &EventHeader,
        sig: Option<&NonEmptyBytes>,
        delta: &Delta,
    ) -> Result<()> {
        // Minting has its own node-write proof over the original offer
        // and recovery hash. custody.rs checks it before allocating IDs.
        if h.author_kind == AuthorKind::Node && h.operation_id == cluster::ACQUIRE_CUSTODY {
            return Ok(());
        }
        if sig.is_none()
            && h.operation_id >> 16 != datamodel::operation_id::SYSTEM >> 16
            && delta.items.iter().any(|i| !reported(i.header.entity_type))
            && let Some(c) = self.view().latest::<ControlRecord>(self.epoch)?
        {
            return require(c.statement.policy.write_trust == WriteTrust::TrustedPrimary);
        }
        let machine = matches!(h.author_kind, AuthorKind::Node | AuthorKind::ServiceAccount);
        if h.author_kind != AuthorKind::User && !machine {
            return Ok(());
        }
        if machine && sig.is_none() {
            if let Some(Session::InstanceSessionId(id)) = h.session {
                require(
                    self.view()
                        .require::<InstanceSession>(id)?
                        .unredacted
                        .signing_public_key
                        .is_none(),
                )?;
            }
            return Ok(());
        }
        let view = self.view();
        let op = h.operation_id;
        let mut core = delta
            .items
            .iter()
            .filter(|i| !reported(i.header.entity_type))
            .peekable();
        if core.peek().is_none() {
            return Ok(());
        }
        if sig.is_some() {
            require(
                self.engine
                    .head()
                    .is_none_or(|head| self.time() >= head.time),
            )?;
        }
        // Credential proofs are checked by the ceremony handler, which
        // also owns the relying-party pins for WebAuthn.
        if matches!(
            op,
            client::ENABLE_WRITES
                | client::REVOKE_USER_KEY
                | client::REGISTER_USER_KEY
                | client::PASSKEY_LOGIN
                | client::DELETE_PASSKEY
                | client::PASSKEY_REGISTER
        ) && delta.affects(&[USER_KEY, USER_SIGNING_KEY])
        {
            return Ok(());
        }
        if sig.is_none() {
            // Fixtures without a control chain still enforce credential bindings.
            if op == client::USER_APPROVAL {
                let candidate = core.peek().unwrap().header.entity_id;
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
        let tenant = view.require::<ControlRecord>(1)?.statement.digest();
        let event = CoreEvent::from_full(&WriteEvent {
            header: h.clone(),
            signature: sig.cloned(),
            mutations: core
                .map(|i| Mutation {
                    header: i.header.clone(),
                    body: MutationBody {
                        payload: i.value.as_ref().map(Entity::encoded),
                    },
                })
                .collect(),
        });
        let proof = proof::decode_proof(&event, self.time())?;
        let permanent = event
            .requires_user_key::<Error>(|id| Ok(view.require::<Node>(id)?.unredacted.status))?
            && view
                .require::<ControlRecord>(self.epoch)?
                .statement
                .policy
                .write_trust
                == WriteTrust::VerifiedWrites;
        if permanent {
            require(h.author_kind == AuthorKind::User)?;
        } else {
            require(proof.assertion.is_none())?;
        }
        if machine {
            let digest = proof
                .challenge(&tenant, &event, None)
                .map_err(|_| Error::Denied)?;
            return match (h.author_kind, &h.session) {
                (AuthorKind::Node, None) if proof.key_id == h.author => ed(
                    &view
                        .require::<Node>(h.author)?
                        .unredacted
                        .signing_public_key
                        .0,
                    &digest,
                    &proof.signature,
                ),
                (AuthorKind::ServiceAccount, Some(Session::InstanceSessionId(id)))
                    if proof.key_id == *id =>
                {
                    let k = view.require::<InstanceSession>(*id)?.unredacted;
                    require(k.service_account_id == h.author)?;
                    ed(
                        &k.signing_public_key.ok_or(Error::Denied)?,
                        &digest,
                        &proof.signature,
                    )
                }
                _ => Err(Error::Denied),
            };
        }
        let admitted = if op == client::USER_APPROVAL {
            let id = event.mutations[0].header.entity_id;
            let mut keys = vec![];
            for (_, id) in view.referring_to(USER, id).filter(|(s, _)| *s == USER_KEY) {
                let k = view.require::<UserKey>(id)?;
                if k.revoked_at.is_none() {
                    keys.push(k);
                }
            }
            require(!keys.is_empty())?;
            keys.sort_by_key(|k| k.id);
            Some(admission(&keys))
        } else {
            None
        };
        let digest = proof
            .challenge(&tenant, &event, admitted)
            .map_err(|_| Error::Denied)?;
        if permanent {
            let Some(Session::UserSessionId(id)) = h.session else {
                return Err(Error::Denied);
            };
            let s = view.require::<UserSession>(id)?.unredacted;
            require(s.user_id == h.author && s.revoked_at.is_none() && self.time() < s.expires_at)?;
            let key = self.live_credential(h.author, proof.key_id)?;
            let policy = self.user_key_policy.as_ref().ok_or(Error::Denied)?;
            require(policy.tenant == tenant)?;
            return policy.user_key(&key, &proof, &digest);
        }
        let (pk, parent) = match h.session {
            Some(Session::UserSessionId(id)) => {
                let s = view
                    .require::<datamodel::entities::reported::UserSession>(id)?
                    .unredacted;
                let k = view.require::<UserSigningKey>(proof.key_id)?;
                require(
                    k.session_id == id
                        && k.user_id == h.author
                        && k.revoked_at.is_none()
                        && s.user_id == h.author
                        && s.revoked_at.is_none()
                        && k.expires_at <= s.expires_at
                        && self.time() < k.expires_at,
                )?;
                (k.public_key, k.user_key_id)
            }
            Some(Session::AgentSessionId(id)) => {
                let k = view.require::<AgentSigningKey>(proof.key_id)?;
                let s = view
                    .require::<datamodel::entities::reported::AgentSession>(id)?
                    .unredacted;
                require(
                    k.user_id == h.author
                        && k.agent_session_id == id
                        && k.revoked_at.is_none()
                        && s.user_id == h.author
                        && s.status == datamodel::entities::reported::AgentSessionStatus::Approved
                        && self.time() < k.expires_at,
                )?;
                if op == client::COLLECT_AGENT_SESSION {
                    require(
                        k.activated_at.is_none()
                            && s.token.is_none()
                            && s.approved_at.is_some_and(|t| {
                                (0..900_000).contains(&self.time().saturating_sub(t))
                            }),
                    )?;
                } else {
                    require(
                        k.activated_at.is_some()
                            && s.token.is_some_and(|t| k.expires_at <= t.expires_at),
                    )?;
                }
                (k.public_key, k.user_key_id)
            }
            _ => return Err(Error::Denied),
        };
        self.live_credential(h.author, parent)?;
        ed(&pk, &digest, &proof.signature)
    }
}

use crate::{Caller, Engine, Mutation as Change, Operation};
use datamodel::{
    block::MutationHeader, entities::reported::UserSession, protocols::SigningContext,
};

impl Operation {
    fn supports_user_key(&self) -> bool {
        matches!(
            self.header.operation_id,
            client::USER_APPROVAL | client::ENTITY_WRITES | client::DEPLOYMENT_MOVE
        )
    }

    /// Route passkey assertions to the connection's challenge. The writer
    /// determines which key is required from the accepted mutations.
    pub fn needs_challenge(&self) -> bool {
        matches!(
            self.header.operation_id,
            client::ENABLE_WRITES | client::REGISTER_USER_KEY | client::REVOKE_USER_KEY
        ) || (self.supports_user_key()
            && self
                .signature
                .as_ref()
                .is_some_and(|s| WriteProof::decode(&s.0).is_ok_and(|p| p.assertion.is_some())))
    }
}

impl Engine {
    /// Only called after authenticating the owner of the account view.
    pub fn signing_context(
        &self,
        owner: u64,
        at: i64,
        rp_id: &str,
        nonce: [u8; 32],
    ) -> Result<Option<SigningContext>> {
        let mut credentials = Vec::new();
        let mut signing_keys = Vec::new();
        let mut agent_keys = Vec::new();
        for (s, id) in self.indexes().laws.referring_to(USER, owner) {
            match s {
                USER_KEY => credentials.push(
                    self.latest::<UserKey>(id)?
                        .and_then(|r| r.value)
                        .ok_or(Error::Denied)?,
                ),
                AGENT_SIGNING_KEY => {
                    let k = self
                        .latest::<AgentSigningKey>(id)?
                        .and_then(|r| r.value)
                        .ok_or(Error::Denied)?;
                    if k.revoked_at.is_none() && k.expires_at > at {
                        agent_keys.push(k);
                    }
                }
                USER_SIGNING_KEY => {
                    let k = self
                        .latest::<UserSigningKey>(id)?
                        .and_then(|r| r.value)
                        .ok_or(Error::Denied)?;
                    if k.revoked_at.is_none() && k.expires_at > at {
                        signing_keys.push(k);
                    }
                }
                _ => {}
            }
        }
        if credentials.is_empty() {
            return Ok(None);
        }
        credentials.sort_by_key(|k| k.id);
        signing_keys.retain(|k| {
            credentials
                .iter()
                .any(|c| c.id == k.user_key_id && c.revoked_at.is_none())
        });
        agent_keys.retain(|k| {
            credentials
                .iter()
                .any(|c| c.id == k.user_key_id && c.revoked_at.is_none())
        });
        agent_keys.sort_by_key(|k| k.id);
        signing_keys.sort_by_key(|k| k.id);
        let tenant = self
            .latest::<ControlRecord>(1)?
            .and_then(|r| r.value)
            .ok_or(Error::Denied)?
            .statement
            .digest();
        let row = self.latest::<User>(owner)?.ok_or(Error::Denied)?;
        let user_version = row.metadata.authorship.version.0;
        let user = row.value.ok_or(Error::Denied)?;
        Ok(Some(SigningContext {
            write_trust: self
                .control()?
                .ok_or(Error::Denied)?
                .statement
                .policy
                .write_trust,
            tenant,
            nonce,
            user_version,
            invite: user.unredacted.invite,
            user_handle: user.redacted.web_authn_id,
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
        for &user in &self.indexes().laws.access.pending_users {
            for (_, id) in self
                .indexes()
                .laws
                .referring_to(USER, user)
                .filter(|(s, _)| *s == USER_KEY)
            {
                let k = self
                    .latest::<UserKey>(id)?
                    .and_then(|r| r.value)
                    .ok_or(Error::Denied)?;
                if k.revoked_at.is_none() {
                    keys.push(k);
                }
            }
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
        nonce: [u8; 32],
        op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            let Caller::UserSession(id) = caller else {
                return Err(Error::Denied);
            };
            let h = &op.header;
            let view = w.view();
            let s = view.require::<UserSession>(id)?.unredacted;
            require(
                h.author_kind == AuthorKind::User
                    && h.author == s.user_id
                    && h.session == Some(Session::UserSessionId(id))
                    && s.revoked_at.is_none()
                    && s.expires_at > now.max(w.time())
                    && view.require::<ControlRecord>(1)?.statement.digest() == policy.tenant,
            )?;
            // These writes still go through ordinary authorisation, ID assignment
            // and law checks. Verify the proof against the resulting core event.
            if op.supports_user_key() {
                let raw = op.signature.as_ref().ok_or(Error::Denied)?;
                require(WriteProof::decode(&raw.0)?.nonce == nonce)?;
                w.user_key_policy = Some(policy.clone());
                return w.submit(op, |w, op| w.authorize(caller, op));
            }
            let event = CoreEvent::from_full(&WriteEvent {
                header: h.clone(),
                signature: op.signature.clone(),
                mutations: op.changes.iter().cloned().map(Into::into).collect(),
            });
            let p = proof::decode_proof(&event, w.time())?;
            require(p.nonce == nonce && w.engine.head().is_none_or(|head| w.time() >= head.time))?;
            let parent = w.live_credential(h.author, p.key_id)?;
            let digest = p
                .challenge(&policy.tenant, &event, None)
                .map_err(|_| Error::Denied)?;
            policy.user_key(&parent, &p, &digest)?;

            let mut changes = op.changes;
            match (h.operation_id, changes.as_mut_slice()) {
                (client::ENABLE_WRITES, [Change::Create(Entity::UserSigningKey(k))]) => {
                    require(
                        k.id == 0
                            && k.user_key_id == parent.id
                            && k.session_id == id
                            && k.user_id == s.user_id
                            && k.expires_at <= s.expires_at
                            && k.expires_at > now.max(w.time())
                            && valid_public(&k.public_key),
                    )?;
                    k.id = w.next_id(USER_SIGNING_KEY);
                }
                (client::REGISTER_USER_KEY, [Change::Create(Entity::UserKey(k))]) => {
                    require(k.id == 0 && k.user_id == s.user_id)?;
                    if let UserKeyMaterial::ExternalSigningKey(v) = &k.material {
                        require(policy.allow_external_keys && valid_public(&v.public_key))?;
                    }
                    k.id = w.next_id(USER_KEY);
                }
                (
                    client::REVOKE_USER_KEY,
                    [
                        Change::Update {
                            entity: Entity::UserKey(k),
                            ..
                        },
                    ],
                ) => {
                    require(k.user_id == s.user_id && k.revoked_at.is_some())?;
                }
                _ => return Err(Error::Denied),
            }
            let delta = w.prepare_changes(changes)?;
            w.apply(op.header, op.signature, delta)
        })
    }
}

impl WriteContext<'_> {
    pub(crate) fn active_signers(&self, user: u64, session: u64) -> Result<BTreeSet<u64>> {
        let view = self.view();
        let mut ids = BTreeSet::new();
        for (_, id) in view
            .referring_to(USER, user)
            .filter(|(s, _)| *s == USER_SIGNING_KEY)
        {
            let k = view.require::<UserSigningKey>(id)?;
            if k.session_id == session
                && k.expires_at > self.time()
                && k.revoked_at.is_none()
                && view.require::<UserKey>(k.user_key_id)?.revoked_at.is_none()
            {
                ids.insert(id);
            }
        }
        Ok(ids)
    }

    pub(crate) fn revoke_signing_session(
        &mut self,
        caller: Caller,
        mut op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        let Some(Change::Update {
            entity: Entity::UserSigningKey(k),
            ..
        }) = op.changes.first()
        else {
            return Err(Error::Denied);
        };
        let id = k.session_id;
        let owner = op.header.author;
        let Caller::UserSession(current) = caller else {
            return Err(Error::Denied);
        };
        require(
            op.header.author_kind == AuthorKind::User
                && op.header.session == Some(Session::UserSessionId(current))
                && op.signature.is_some(),
        )?;
        let mut target = self.view().require::<UserSession>(id)?;
        require(target.unredacted.user_id == owner && target.unredacted.revoked_at.is_none())?;
        let mut remaining = self.active_signers(owner, id)?;
        for change in &op.changes {
            let Change::Update {
                entity: Entity::UserSigningKey(k),
                ..
            } = change
            else {
                return Err(Error::Denied);
            };
            require(
                k.user_id == owner
                    && k.session_id == id
                    && k.revoked_at.is_some()
                    && remaining.remove(&k.id),
            )?;
        }
        require(remaining.is_empty())?;
        target.unredacted.revoked_at = Some(self.time());
        op.changes.push(self.put(target)?);
        let delta = self.prepare_changes(op.changes)?;
        self.apply(op.header, op.signature, delta)
    }
}

use datamodel::entities::reported::{AgentSession, AgentSessionStatus};

impl WriteContext<'_> {
    pub(crate) fn live_agent_key(&self, user: u64, session: u64) -> Result<bool> {
        let view = self.view();
        for (_, id) in view
            .referring_to(USER, user)
            .filter(|(s, _)| *s == AGENT_SIGNING_KEY)
        {
            let k = view.require::<AgentSigningKey>(id)?;
            if k.agent_session_id == session
                && k.expires_at > self.time()
                && k.revoked_at.is_none()
                && view.require::<UserKey>(k.user_key_id)?.revoked_at.is_none()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The approver signs the exact public key requested. A pickup secret
    /// alone cannot activate a delegation or choose a different key.
    pub(crate) fn agent_key_decision(
        &mut self,
        caller: Caller,
        mut op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        let h = &op.header;
        let owner = h.author;
        let Caller::UserSession(id) = caller else {
            return Err(Error::Denied);
        };
        require(
            h.author_kind == AuthorKind::User && h.session == Some(Session::UserSessionId(id)),
        )?;
        let signer = WriteProof::decode(&op.signature.as_ref().ok_or(Error::Denied)?.0)
            .map_err(|_| Error::Denied)?;
        let key = self.view().require::<UserSigningKey>(signer.key_id)?;
        let (agent, approve) = match op.changes.as_mut_slice() {
            [Change::Create(Entity::AgentSigningKey(k))] => {
                require(
                    k.id == 0
                        && k.user_id == owner
                        && k.user_key_id == key.user_key_id
                        && valid_public(&k.public_key)
                        && k.expires_at > self.time()
                        && k.expires_at <= self.time().saturating_add(21_600_000),
                )?;
                k.id = self.next_id(AGENT_SIGNING_KEY);
                (k.agent_session_id, Some(k.public_key))
            }
            [
                Change::Update {
                    entity: Entity::AgentSigningKey(k),
                    ..
                },
            ] => {
                require(k.user_id == owner && k.revoked_at.is_some())?;
                (k.agent_session_id, None)
            }
            _ => return Err(Error::Denied),
        };
        let mut row = self.view().require::<AgentSession>(agent)?;
        let s = &mut row.unredacted;
        require(s.user_id == owner)?;
        if let Some(pk) = approve {
            require(
                s.status == AgentSessionStatus::Pending
                    && s.requested_signing_key == Some(pk)
                    && !self.request_expired(agent)?,
            )?;
            s.status = AgentSessionStatus::Approved;
            s.approved_at = Some(self.time());
        } else {
            require(s.status == AgentSessionStatus::Approved)?;
            s.status = AgentSessionStatus::Revoked;
        }
        op.changes.push(self.put(row)?);
        let delta = self.prepare_changes(op.changes)?;
        self.apply(op.header, op.signature, delta)
    }
}

impl Engine {
    /// This unauthenticated exchange grants no bearer. A successful client
    /// signs in separately with its new discoverable credential.
    pub fn admit_admin(&mut self, now: i64, tenant: [u8; 32], mut op: Operation) -> Result<()> {
        self.write(now, |w| {
            let h = &op.header;
            let view = w.view();
            let root = view.require::<RootKey>(1)?;
            let template = view.require::<AuthzGrantTemplate>(1)?;
            require(w.engine.head().is_none_or(|head| w.time() >= head.time))?;
            require(
                root.revoked_at.is_none()
                    && template.builtin
                    && template.name.0 == "cluster_admin"
                    && h.operation_id == client::ADMIT_ADMIN
                    && h.author_kind == AuthorKind::RootKey
                    && h.author == 1
                    && h.session.is_none()
                    && view.require::<ControlRecord>(1)?.statement.digest() == tenant,
            )?;
            let [
                Change::Create(Entity::User(u)),
                _,
                Change::Create(Entity::UserKey(k)),
            ] = op.changes.as_slice()
            else {
                return Err(Error::Denied);
            };
            let name = &u.redacted.name.as_ref().ok_or(Error::Denied)?.0;
            let UserKeyMaterial::WebAuthnKey(material) = &k.material else {
                return Err(Error::Denied);
            };
            let handle = &u.redacted.web_authn_id;
            require(!name.is_empty() && name.trim() == name && (1..=64).contains(&handle.len()))?;
            let proposal = datamodel::authority::admin_proposal(
                h.author_time,
                name.clone(),
                handle.clone(),
                material.clone(),
            );
            require(
                op.changes
                    .iter()
                    .cloned()
                    .map(Mutation::from)
                    .eq(proposal.mutations.iter().cloned()),
            )?;
            let mut event = proposal.signing_event(client::ADMIT_ADMIN, None)?;
            event.signature = op.signature.as_ref().map(|b| b.0.clone());
            let p = proof::decode_proof(&event, w.time())?;
            require(p.key_id == 1 && p.assertion.is_none())?;
            ed(
                &root.signing_public_key,
                &p.challenge(&tenant, &event, None)
                    .map_err(|_| Error::Denied)?,
                &p.signature,
            )?;
            let user = w.next_id(USER);
            for m in &mut op.changes {
                let Change::Create(e) = m else { unreachable!() };
                e.assign(w.next_id(e.series()))?;
                match e {
                    Entity::AuthzGrant(g) => {
                        g.users =
                            AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![user] })
                    }
                    Entity::UserKey(k) => k.user_id = user,
                    _ => {}
                }
            }
            let delta = w.prepare_changes(op.changes)?;
            w.apply(op.header, op.signature, delta)?;
            Ok(())
        })
    }
}
