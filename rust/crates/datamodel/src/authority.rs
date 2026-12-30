//! Canonical public evidence for an independent reader of the log.
//! See datamodel/wire/authority.dm. Only the client ever sees a link seed.
use crate::{Record, block_codec, entities::core::UserKey, wire::CoreEvent};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteProof {
    pub key_id: u64,
    pub scheme: ProofScheme,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAuthnAssertion {
    pub authenticator_data: [u8; 37],
    pub client_data_json: Vec<u8>,
}

mod passkey;
#[cfg(test)]
mod tests;
pub use passkey::{ProofScheme, passkey_challenge};

pub const MAX_USER_SESSION_LIFETIME: i64 = 48 * 60 * 60_000;
pub const MAX_USER_KEY_LIFETIME: i64 = 12 * 60 * 60_000;
pub const MAX_AGENT_LIFETIME: i64 = 6 * 60 * 60_000;

pub fn agent_expires_at(activated_at: i64, lifetime: i64) -> i64 {
    activated_at.saturating_add(lifetime)
}

/// The approval version of the agent session and the creation of its
/// signing key share the same block time. Either can start this window.
pub fn agent_collection_open(approval: i64, now: i64) -> bool {
    (0..15 * 60_000).contains(&now.saturating_sub(approval))
}

pub use crate::protocols::CopyKey;

impl CopyKey {
    pub fn id(&self) -> u64 {
        match self {
            Self::Invite(k) => k.id,
            Self::Recovery(k) => k.id,
            Self::Node(k) => k.id,
            Self::Agent(k) => k.id,
        }
    }

    pub fn agent_proposal(
        issuer: &UserSigningKey,
        at: i64,
        invite_id: u64,
        public_key: [u8; 32],
    ) -> crate::protocols::ProposedWrite {
        Self::create(
            issuer,
            at,
            AgentSessionInviteKey {
                id: 0,
                invite_id,
                issuer_signing_key_id: issuer.id,
                public_key,
            }
            .into(),
        )
    }

    pub fn proposal(
        issuer: &UserSigningKey,
        at: i64,
        parent: u64,
        target: u64,
        public_key: [u8; 32],
    ) -> crate::protocols::ProposedWrite {
        let issuer_signing_key_id = issuer.id;
        let entity = if target == 0 {
            UserInviteKey {
                id: 0,
                invite_id: parent,
                issuer_signing_key_id,
                public_key,
            }
            .into()
        } else {
            UserRecoveryKey {
                id: 0,
                recovery_id: parent,
                issuer_signing_key_id,
                target_user_id: target,
                public_key,
            }
            .into()
        };
        Self::create(issuer, at, entity)
    }

    pub fn node_proposal(
        issuer: &UserSigningKey,
        at: i64,
        invite_id: u64,
        public_key: [u8; 32],
    ) -> crate::protocols::ProposedWrite {
        Self::create(
            issuer,
            at,
            NodeInviteKey {
                id: 0,
                invite_id,
                issuer_signing_key_id: issuer.id,
                public_key,
            }
            .into(),
        )
    }

    fn create(issuer: &UserSigningKey, at: i64, entity: Entity) -> crate::protocols::ProposedWrite {
        crate::protocols::ProposedWrite {
            signing_context_hint: None,
            header: crate::protocols::ProposalHeader {
                operation_id: client::REGISTER_LINK_KEY,
                author_kind: crate::block::AuthorKind::User,
                author: issuer.user_id,
                session: None,
                author_time: at,
                nonce: crate::protocols::ProposedWrite::fresh_nonce(),
            },
            mutations: vec![crate::operations::Mutation::Create(entity).into()],
            signature: None,
        }
    }

    pub fn from_create(w: &crate::protocols::ProposedWrite) -> Result<Self, Malformed> {
        let [m] = w.mutations.as_slice() else {
            return Err(Malformed);
        };
        Self::created(&w.header.clone().into(), &m.clone().try_into()?)
    }

    /// The copy that the one change of a registration creates.
    pub fn created(
        header: &crate::block::EventHeader,
        change: &crate::operations::Change,
    ) -> Result<Self, Malformed> {
        use crate::operations::{Change, EntityView};
        if header.operation_id != client::REGISTER_LINK_KEY
            || header.author_kind != crate::block::AuthorKind::User
            || header.session.is_some()
        {
            return Err(Malformed);
        }
        let Change::Create(entity) = change else {
            return Err(Malformed);
        };
        if entity.id() != 0 {
            return Err(Malformed);
        }
        match entity {
            EntityView::NodeInviteKey(k) => Ok(Self::Node(k.owned())),
            EntityView::AgentSessionInviteKey(k) => Ok(Self::Agent(k.owned())),
            EntityView::UserInviteKey(k) => Ok(Self::Invite(k.owned())),
            EntityView::UserRecoveryKey(k) if k.target_user_id() != 0 => {
                Ok(Self::Recovery(k.owned()))
            }
            _ => Err(Malformed),
        }
    }

    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Invite(_) => client::ACCEPT_INVITE,
            Self::Node(_) => client::ENROLLMENT_REQUEST,
            Self::Agent(_) => client::REQUEST_AGENT_SESSION,
            Self::Recovery(_) => client::REDEEM_RECOVERY,
        }
    }
    pub fn parent_id(&self) -> u64 {
        match self {
            Self::Invite(k) => k.invite_id,
            Self::Node(k) => k.invite_id,
            Self::Agent(k) => k.invite_id,
            Self::Recovery(k) => k.recovery_id,
        }
    }
    pub fn issuer_id(&self) -> u64 {
        match self {
            Self::Invite(k) => k.issuer_signing_key_id,
            Self::Node(k) => k.issuer_signing_key_id,
            Self::Agent(k) => k.issuer_signing_key_id,
            Self::Recovery(k) => k.issuer_signing_key_id,
        }
    }
    pub fn public_key(&self) -> &[u8; 32] {
        match self {
            Self::Invite(k) => &k.public_key,
            Self::Node(k) => &k.public_key,
            Self::Agent(k) => &k.public_key,
            Self::Recovery(k) => &k.public_key,
        }
    }
    pub fn target_user_id(&self) -> u64 {
        match self {
            Self::Invite(_) => 0,
            Self::Node(_) => 0,
            Self::Agent(_) => 0,
            Self::Recovery(k) => k.target_user_id,
        }
    }
    pub fn assigned(&self, id: u64) -> Entity {
        match self {
            Self::Invite(k) => UserInviteKey { id, ..*k }.into(),
            Self::Node(k) => NodeInviteKey { id, ..*k }.into(),
            Self::Agent(k) => AgentSessionInviteKey { id, ..*k }.into(),
            Self::Recovery(k) => UserRecoveryKey { id, ..*k }.into(),
        }
    }
}

/// All live keys, in ascending ID order. Each public key is immutable
/// until revoked. A live credential therefore always has version one.
pub fn admission<'a>(keys: impl IntoIterator<Item = UserKeyView<&'a [u8]>>) -> [u8; 32] {
    let mut h = Sha256::new().chain_update(b"OpenDeploy/admit-user/v1");
    for k in keys {
        h.update(Sha256::digest(k.bytes()));
    }
    h.finalize().into()
}

use crate::{
    block::MutationKind::{Clone, Create, Update},
    codec::Malformed,
    entities::core::*,
    operation_id::{client, cluster},
    operations::{Entity, EntityType as T},
    views::{Listed, core::*, unredacted},
    wire::CoreMutation,
};
use std::collections::BTreeMap;

impl CoreEvent {
    /// Select the proof for an ordinary client write in VerifiedWrites.
    /// Root and control operations have their own authority rules.
    pub fn requires_user_key<E: From<Malformed>>(
        &self,
        mut node_status: impl FnMut(u64) -> Result<NodeLifecycleStatus, E>,
        mut public_origin: impl FnMut() -> Result<Option<String>, E>,
    ) -> Result<bool, E> {
        for m in &self.mutations {
            let h = &m.header;
            if h.entity_type == T::ClusterGrant as u32
                || h.entity_type == T::SpaceGrant as u32
                || h.entity_type == T::ClusterGrantTemplate as u32
                || h.entity_type == T::SpaceGrantTemplate as u32
                || (h.entity_type == T::SpaceServiceAccount as u32 && h.kind == Create)
                || (h.entity_type == T::ClusterServiceAccount as u32 && h.kind == Create)
            {
                return Ok(true);
            }
            if h.kind != Update {
                continue;
            }
            if self.header.operation_id == client::ENTITY_WRITES
                && h.entity_type == T::SystemConfig as u32
            {
                let config = unredacted::SystemConfigView::validate(
                    m.unredacted.as_deref().ok_or(Malformed)?,
                )?;
                if config.settings().auth().public_origin() != public_origin()?.as_deref() {
                    return Ok(true);
                }
            }
            if self.header.operation_id == client::USER_APPROVAL && h.entity_type == T::User as u32
            {
                let user =
                    unredacted::UserView::validate(m.unredacted.as_deref().ok_or(Malformed)?)?;
                if user.status() == UserStatus::Active {
                    return Ok(true);
                }
            }
            if self.header.operation_id == client::ENTITY_WRITES && h.entity_type == T::Node as u32
            {
                let node =
                    unredacted::NodeView::validate(m.unredacted.as_deref().ok_or(Malformed)?)?;
                if node.status() == NodeLifecycleStatus::MemberActive
                    && node_status(h.entity_id)? == NodeLifecycleStatus::EnrollmentRequested
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Proposals and accepted writes share the same signature input.
/// Only typed reference slots may name a newly allocated ID.
fn restore(
    m: &mut CoreMutation,
    op: u32,
    index: usize,
    created: &Created,
) -> Result<(), Malformed> {
    let ty = m.header.entity_type;
    let Some(payload) = m.unredacted.as_mut() else {
        return Ok(());
    };
    // Status records are keyed by an existing instance or node. Their
    // keys come from the author, even on the first report. A singleton
    // has the ID 1 in its proposal.
    if matches!(m.header.kind, Create | Clone)
        && !matches!(
            T::from_tag(ty),
            Some(T::InstanceStatus | T::NodeReportedStatus | T::NodeObservedStatus)
        )
        && !T::is_singleton(ty)
    {
        *payload = crate::operations::unassigned(ty, m.header.entity_id, payload)?;
        m.header.entity_id = 0;
    }
    if index == 0
        && ty == T::Secret as u32
        && matches!(
            op,
            client::SECRET_VALUE | client::SECRET_MOVE | cluster::ACME_ATTEMPT_CERTIFICATE
        )
    {
        // Drop the redacted partition digest, which includes the guard
        // seal. The author commits to the key ID, ciphertext and inner wrap.
        if m.commitments.len() != 4 {
            return Err(Malformed);
        }
        m.commitments.remove(0);
    }
    if let Some(restored) = created.placeholders(op, ty, payload)? {
        *payload = restored;
    }
    Ok(())
}

/// The placeholder of each entity that an earlier mutation of the write
/// created. The first mutation to create an ID names it.
#[derive(Default)]
struct Created(BTreeMap<(u32, u64), u64>);

impl Created {
    fn add(&mut self, pos: usize, m: &CoreMutation) {
        let h = &m.header;
        if matches!(h.kind, Create | Clone) && h.entity_id != 0 {
            self.0
                .entry((h.entity_type, h.entity_id))
                .or_insert((1 << 52) + pos as u64);
        }
    }

    fn any(&self, ty: T) -> bool {
        let ty = ty as u32;
        self.0.range((ty, 0)..=(ty, u64::MAX)).next().is_some()
    }

    fn proposed(&self, ty: T, id: u64) -> u64 {
        self.0.get(&(ty as u32, id)).copied().unwrap_or(id)
    }

    fn placeholders(&self, op: u32, ty: u32, payload: &[u8]) -> Result<Option<Vec<u8>>, Malformed> {
        let ty = T::from_tag(ty);
        let restored = if matches!(
            op,
            client::ADMIT_ADMIN | client::CREATE_ROOT_ADMIN | client::ACCEPT_INVITE
        ) {
            if !self.any(T::User) {
                return Ok(None);
            }
            match ty {
                Some(T::UserProfile) => return Ok(None),
                Some(T::UserKey) => {
                    let k = UserKeyView::validate(payload)?;
                    k.with(|e| e.user_id(self.proposed(T::User, k.user_id())))?
                        .into_bytes()
                }
                Some(T::ClusterGrant) => {
                    let g = ClusterGrantView::validate(payload)?;
                    let ClusterGrantSubjectsView::AuthzExactUsers(u) = g.subjects() else {
                        return Ok(None);
                    };
                    let users = u.users().map(|id| self.proposed(T::User, id));
                    let u = u.with(|e| e.users(Listed(users)))?;
                    g.with(|e| e.subjects(ClusterGrantSubjectsView::AuthzExactUsers(u.as_ref())))?
                        .into_bytes()
                }
                _ => return Err(Malformed),
            }
        } else if matches!(
            op,
            client::SECRET_MOVE
                | client::PLAIN_VALUE_MOVE
                | client::ASSET_MOVE
                | client::DEPLOYMENT_MOVE
                | cluster::ACME_ATTEMPT_CERTIFICATE
        ) {
            if self.0.is_empty() {
                return Ok(None);
            }
            match ty {
                Some(T::Deployment) => {
                    let v = unredacted::DeploymentView::validate(payload)?;
                    let d = v.dependencies();
                    let d = d.with(|e| {
                        e.secrets(Listed(d.secrets().map(|pin| {
                            let mut pin = pin.owned();
                            pin.secret_id = self.proposed(T::Secret, pin.secret_id);
                            pin
                        })));
                        e.assets(Listed(d.assets().map(|pin| {
                            let mut pin = pin.owned();
                            pin.asset_id = self.proposed(T::Asset, pin.asset_id);
                            pin
                        })));
                        e.plain_values(Listed(d.plain_values().map(|pin| {
                            let mut pin = pin.owned();
                            pin.plain_value_id = self.proposed(T::PlainValue, pin.plain_value_id);
                            pin
                        })));
                        e.addresses(Listed(d.addresses().map(|a| {
                            let mut a = a.owned();
                            a.deployment_id = self.proposed(T::Deployment, a.deployment_id);
                            a
                        })));
                        e.volumes(Listed(d.volumes().map(|a| {
                            let mut a = a.owned();
                            a.deployment_id = self.proposed(T::Deployment, a.deployment_id);
                            a
                        })));
                    })?;
                    v.with(|e| e.dependencies(d.as_ref()))?.into_bytes()
                }
                Some(T::Ingress) => {
                    let v = IngressView::validate(payload)?;
                    let IngressConfigView::HttpsConfig(c) = v.config() else {
                        return Ok(None);
                    };
                    let Some(HttpsConfigCertSourceView::SecretCertSource(s)) = c.cert_source()
                    else {
                        return Ok(None);
                    };
                    let mut s = s.owned();
                    s.secret.secret_id = self.proposed(T::Secret, s.secret.secret_id);
                    let c = c.with(|e| {
                        e.cert_source(Some(HttpsConfigCertSource::SecretCertSource(s)))
                    })?;
                    v.with(|e| e.config(IngressConfigView::HttpsConfig(c.as_ref())))?
                        .into_bytes()
                }
                Some(T::NetworkPolicy) => {
                    let v = NetworkPolicyView::validate(payload)?;
                    let peer = |peer: NetworkPolicyPeerView<&[u8]>| {
                        let mut peer = peer.owned();
                        if let NetworkPolicyPeerTarget::DeploymentPeer(d) = &mut peer.target {
                            d.deployment_id = self.proposed(T::Deployment, d.deployment_id);
                        }
                        peer
                    };
                    v.with(|e| {
                        e.source(peer(v.source()));
                        e.destination(peer(v.destination()));
                    })?
                    .into_bytes()
                }
                // A placement takes its paired resource ID directly. Both
                // keys were already restored to zero by restore().
                Some(T::SecretPlacement | T::PlainValuePlacement | T::AssetPlacement) => {
                    return Ok(None);
                }
                Some(T::AcmeIssuanceAttempt) => {
                    let v = AcmeIssuanceAttemptView::validate(payload)?;
                    let Some(c) = v.certificate() else {
                        return Ok(None);
                    };
                    let mut c = c.owned();
                    c.secret.secret_id = self.proposed(T::Secret, c.secret.secret_id);
                    v.with(|e| e.certificate(Some(c)))?.into_bytes()
                }
                _ => return Err(Malformed),
            }
        } else {
            return Ok(None);
        };
        Ok(Some(restored))
    }
}

impl WriteProof {
    /// The author signs all proposed mutations in their original order.
    /// A mixed write has the same proof on both sides of the log.
    pub fn challenge(
        &self,
        tenant: &[u8; 32],
        event: &CoreEvent,
        context: Option<[u8; 32]>,
    ) -> Result<[u8; 32], Malformed> {
        Ok(Sha256::digest(self.challenge_input(tenant, event, context)?).into())
    }

    pub fn challenge_input(
        &self,
        tenant: &[u8; 32],
        event: &CoreEvent,
        context: Option<[u8; 32]>,
    ) -> Result<Vec<u8>, Malformed> {
        let mut h = Vec::new();
        h.extend_from_slice(b"OpenDeploy/authored-write/v3");
        h.extend_from_slice(tenant);
        h.extend_from_slice(&self.key_id.to_be_bytes());
        h.extend_from_slice(&Sha256::digest(block_codec::encoded_header(&event.header)));
        append_context(&mut h, context);
        proposed_mutations(event, &mut h)?;
        Ok(h)
    }
}

fn append_context(input: &mut Vec<u8>, context: Option<[u8; 32]>) {
    input.extend([0, context.is_some() as u8]);
    if let Some(digest) = context {
        input.extend(digest);
    }
}

/// The count of the mutations and the hash of each as it was proposed.
fn proposed_mutations(event: &CoreEvent, h: &mut Vec<u8>) -> Result<(), Malformed> {
    let mutations = &event.mutations[..];
    h.extend(
        u32::try_from(mutations.len())
            .map_err(|_| Malformed)?
            .to_be_bytes(),
    );
    let op = event.header.operation_id;
    let mut created = Created::default();
    for (i, m) in mutations.iter().enumerate() {
        let mut proposed = m.clone();
        restore(&mut proposed, op, i, &created)?;
        h.extend(proposed.mutation_hash());
        created.add(i, m);
    }
    Ok(())
}

impl RootWriteProof {
    /// What every signer of a write of the root signs: the cluster, the
    /// control head whose root signers approve it and the proposal. The
    /// header names the control_seq of that head as the author.
    pub fn challenge(
        cluster: &[u8; 32],
        control_head: &[u8; 32],
        event: &CoreEvent,
        context: Option<[u8; 32]>,
    ) -> Result<[u8; 32], Malformed> {
        let mut h = Vec::new();
        let admin = matches!(
            event.header.operation_id,
            client::ADMIT_ADMIN | client::RECOVER_ROOT_ADMIN
        );
        if admin != context.is_some() {
            return Err(Malformed);
        }
        h.extend_from_slice(b"OpenDeploy/root-write/v2");
        h.extend_from_slice(cluster);
        h.extend_from_slice(control_head);
        h.extend_from_slice(&Sha256::digest(block_codec::encoded_header(&event.header)));
        append_context(&mut h, context);
        proposed_mutations(event, &mut h)?;
        Ok(Sha256::digest(h).into())
    }
}

impl crate::protocols::ProposedWrite {
    /// Build the proposal that replay reconstructs from the accepted mutations.
    pub fn signing_event(
        &self,
        parts: Option<&crate::protocols::CustodialWriteParts>,
    ) -> Result<CoreEvent, Malformed> {
        let mut e = CoreEvent {
            write_seq: 0,
            header: self.header.clone().into(),
            signature: None,
            mutations: self.mutations.iter().map(CoreMutation::from_full).collect(),
        };
        if let Some(parts) = parts {
            let first = e.mutations.first_mut().ok_or(Malformed)?;
            if first.commitments.len() != 1
                || first.header.entity_type != T::Secret as u32
                || self.custody_origin() != Some(parts.wrap.origin)
            {
                return Err(Malformed);
            }
            first.commitments.extend(crate::signing::part_hashes(
                parts.custody.key.id,
                &parts.encrypted_value.0,
                Sha256::digest(parts.wrap.encoded()).into(),
            ));
        }
        Ok(e)
    }
}

impl From<WebAuthnKey> for UserKeyMaterial {
    fn from(value: WebAuthnKey) -> Self {
        Self::WebAuthnKey(value)
    }
}

/// A login proof is scoped to this challenge, account and exact credential.
/// The username byte count separates the two variable fields.
pub fn login_input(ctx: &crate::protocols::KeyChallenge, name: &str, public: &[u8]) -> Vec<u8> {
    [
        b"OpenDeploy/key-login/v1".as_slice(),
        &ctx.tenant,
        &ctx.challenge,
        &(name.len() as u64).to_be_bytes(),
        name.as_bytes(),
        public,
    ]
    .concat()
}

pub fn login_digest(ctx: &crate::protocols::KeyChallenge, name: &str, public: &[u8]) -> [u8; 32] {
    Sha256::digest(login_input(ctx, name, public)).into()
}

pub fn root_admins_digest(ctx: &crate::protocols::KeyChallenge) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"OpenDeploy/root-admins/v1")
        .chain_update(ctx.tenant)
        .chain_update(ctx.challenge)
        .finalize()
        .into()
}

/// A short-lived inventory lookup cannot authorise a control decision.
pub fn root_recovery_digest(ctx: &crate::protocols::KeyChallenge) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"OpenDeploy/root-recovery-read/v1")
        .chain_update(ctx.tenant)
        .chain_update(ctx.challenge)
        .finalize()
        .into()
}

pub fn recovery_copies_digest(ctx: &crate::protocols::KeyChallenge) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"OpenDeploy/recovery-copies/v1")
        .chain_update(ctx.tenant)
        .chain_update(ctx.challenge)
        .finalize()
        .into()
}

/// Both the browser and the writer use this exact shape. New grants and
/// credentials refer to the user created in position zero.
pub fn admin_proposal(
    control_seq: u64,
    at: i64,
    nonce: [u8; 8],
    name: String,
    handle: Vec<u8>,
    material: impl Into<UserKeyMaterial>,
) -> crate::protocols::ProposedWrite {
    use crate::operations::Mutation;
    let user = User::from(LogicalUser {
        id: 0,
        status: UserStatus::Active,
        invite: None,
        web_authn_id: handle,
    });
    let profile = UserProfile::from(LogicalUserProfile {
        user_id: 0,
        name: Some(NonEmptyString(name)),
        email: None,
    });
    let grant = ClusterGrant {
        id: 0,
        name: None,
        disabled: false,
        builtin: ClusterGrantBuiltin::None,
        subjects: ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers {
            users: vec![1 << 52],
        }),
        terms: ClusterGrantTerms {
            grant: ClusterGrantTermsGrant::ClusterGrantTemplateId(1),
        },
    };
    let key = UserKey {
        id: 0,
        user_id: 1 << 52,
        material: material.into(),
        status: UserKeyStatus::Active,
        label: String::new(),
    };
    crate::protocols::ProposedWrite {
        signing_context_hint: None,
        header: crate::protocols::ProposalHeader {
            operation_id: client::ADMIT_ADMIN,
            author_kind: crate::block::AuthorKind::Root,
            author: control_seq,
            session: None,
            author_time: at,
            nonce,
        },
        signature: None,
        mutations: [Entity::from(user), profile.into(), grant.into(), key.into()]
            .into_iter()
            .map(|e| Mutation::Create(e).into())
            .collect(),
    }
}

/// The administrative root can directly replace an administrator's keys.
/// A locked administrator is reactivated without a second approval.
pub fn root_recovery(
    control_seq: u64,
    at: i64,
    nonce: [u8; 8],
    admin: &crate::protocols::RootAdmin,
    material: UserKeyMaterial,
) -> Result<crate::protocols::ProposedWrite, Malformed> {
    use crate::operations::Mutation;
    let mut user = admin.user.clone();
    let id = user.unredacted.id;
    if id == 0
        || admin.user_id != id
        || admin.status != user.unredacted.status
        || !matches!(
            admin.status,
            UserStatus::Active | UserStatus::RecoveringLocked
        )
    {
        return Err(Malformed);
    }
    let mut changes = Vec::new();
    if admin.status == UserStatus::RecoveringLocked {
        user.unredacted.status = UserStatus::Active;
        changes.push(Mutation::Update {
            entity: user.into(),
            version: admin.user_version.checked_add(1).ok_or(Malformed)?,
        });
    }
    replace_credentials(&mut changes, id, &admin.credentials, material)?;
    Ok(crate::protocols::ProposedWrite {
        signing_context_hint: None,
        header: crate::protocols::ProposalHeader {
            operation_id: client::RECOVER_ROOT_ADMIN,
            author_kind: crate::block::AuthorKind::Root,
            author: control_seq,
            session: None,
            author_time: at,
            nonce,
        },
        signature: None,
        mutations: changes.into_iter().map(Into::into).collect(),
    })
}

fn replace_credentials(
    changes: &mut Vec<crate::operations::Mutation>,
    user_id: u64,
    keys: &[UserKey],
    material: UserKeyMaterial,
) -> Result<(), Malformed> {
    use crate::operations::Mutation;
    let mut previous = 0;
    for mut old in keys.iter().cloned() {
        if old.id <= previous || old.status != UserKeyStatus::Active || old.user_id != user_id {
            return Err(Malformed);
        }
        previous = old.id;
        old.status = UserKeyStatus::Revoked;
        changes.push(Mutation::Update {
            entity: old.into(),
            version: 2,
        });
    }
    changes.push(Mutation::Create(
        UserKey {
            id: 0,
            user_id,
            material,
            status: UserKeyStatus::Active,
            label: String::new(),
        }
        .into(),
    ));
    Ok(())
}

impl crate::protocols::SignedLinkCheck {
    /// Registration is public. Only a holder can sign this
    /// separate request for the recovery target's account and live keys.
    pub fn digest(operation_id: u32, key_id: u64) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/check-signed-link/v2")
            .chain_update(operation_id.to_be_bytes())
            .chain_update(key_id.to_be_bytes())
            .finalize()
            .into()
    }
}

impl crate::protocols::RecoveryPlan {
    pub fn validate(&self, link: &CopyKey) -> Result<(), Malformed> {
        let r = &self.record;
        if link.operation_id() != client::REDEEM_RECOVERY
            || link.target_user_id() != r.user_id
            || link.parent_id() != r.id
            || r.status != UserRecoveryStatus::Active
            || self.user.unredacted.id != r.user_id
            || self.user.unredacted.status != UserStatus::Active
            || !(1..=64).contains(&self.user.redacted.web_authn_id.len())
            || self
                .credentials
                .iter()
                .any(|k| k.user_id != r.user_id || k.status != UserKeyStatus::Active)
        {
            return Err(Malformed);
        }
        Ok(())
    }
}

/// Invitation creates the identity and profile together. Recovery changes only status and credentials.
pub fn redemption(
    link: &CopyKey,
    ctx: &crate::protocols::RedemptionContext,
    at: i64,
    name: Option<NonEmptyString>,
    handle: Vec<u8>,
    key: impl Into<UserKeyMaterial>,
) -> Result<crate::protocols::ProposedWrite, Malformed> {
    use crate::{block::AuthorKind, operations::Mutation, protocols::ProposedWrite};
    let mut changes: Vec<Mutation> = vec![];
    let (author_kind, user_id) = if let Some(plan) = &ctx.recovery {
        plan.validate(link)?;
        let mut r = plan.record.clone();
        let id = r.user_id;
        let mut user = plan.user.clone();
        if name.is_some() || (!handle.is_empty() && handle != user.redacted.web_authn_id) {
            return Err(Malformed);
        }
        user.unredacted.status = UserStatus::RecoveringLocked;
        r.status = UserRecoveryStatus::Redeemed;
        changes.push(Mutation::Update {
            entity: user.into(),
            version: plan.user_version.checked_add(1).ok_or(Malformed)?,
        });
        changes.push(Mutation::Update {
            entity: r.into(),
            version: 2,
        });
        (AuthorKind::UserRecovery, id)
    } else {
        if link.operation_id() != client::ACCEPT_INVITE
            || link.target_user_id() != 0
            || handle.len() != 32
            || name
                .as_ref()
                .is_none_or(|n| n.0.is_empty() || n.0.trim() != n.0)
        {
            return Err(Malformed);
        }
        let user = LogicalUser {
            id: 0,
            web_authn_id: handle,
            status: UserStatus::UnapprovedLocked,
            invite: Some(link.parent_id()),
        };
        changes.push(Mutation::Create(User::from(user).into()));
        changes.push(Mutation::Create(
            UserProfile::from(LogicalUserProfile {
                user_id: 0,
                name,
                email: None,
            })
            .into(),
        ));
        (AuthorKind::UserInvite, 1 << 52)
    };
    let keys = ctx
        .recovery
        .as_ref()
        .map_or(&[][..], |plan| plan.credentials.as_slice());
    replace_credentials(&mut changes, user_id, keys, key.into())?;
    Ok(ProposedWrite {
        signing_context_hint: None,
        header: crate::protocols::ProposalHeader {
            operation_id: link.operation_id(),
            author_kind,
            author: link.parent_id(),
            session: None,
            author_time: at,
            nonce: crate::protocols::ProposedWrite::fresh_nonce(),
        },
        signature: None,
        mutations: changes.into_iter().map(Into::into).collect(),
    })
}

impl crate::protocols::CustodyRestoreRequest {
    pub fn digest(&self, cluster: &[u8; 32]) -> [u8; 32] {
        let mut unsigned = self.clone();
        unsigned.signature = [0; 64];
        Sha256::new()
            .chain_update(b"OpenDeploy/custody-restore/v2")
            .chain_update(cluster)
            .chain_update(unsigned.encoded())
            .finalize()
            .into()
    }
}
