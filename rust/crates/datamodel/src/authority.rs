//! Canonical public evidence for an independent reader of core.
//! See datamodel/wire/authority.dm. Only the client ever sees a link seed.
use crate::{Record, block_codec, entities::core::UserKey, wire::CoreEvent};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteProof {
    pub key_id: u64,
    pub nonce: [u8; 32],
    pub signature: Vec<u8>,
    pub assertion: Option<WebAuthnAssertion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAuthnAssertion {
    pub authenticator_data: Vec<u8>,
    pub client_data_json: Vec<u8>,
}

/// Typed view of the single mutation in a copied link. Only the ordinary
/// AuthoredWrite is encoded, signed and subsequently recorded in core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyKey {
    Invite(UserInviteKey),
    Node(NodeInviteKey),
    Recovery(UserRecoveryKey),
}

impl CopyKey {
    pub fn proposal(
        issuer: &UserSigningKey,
        at: i64,
        parent: u64,
        target: u64,
        public_key: [u8; 32],
    ) -> crate::protocols::AuthoredWrite {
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
        ca_fingerprint: [u8; 32],
        public_key: [u8; 32],
    ) -> crate::protocols::AuthoredWrite {
        Self::create(
            issuer,
            at,
            NodeInviteKey {
                id: 0,
                invite_id,
                issuer_signing_key_id: issuer.id,
                public_key,
                ca_fingerprint,
            }
            .into(),
        )
    }

    fn create(issuer: &UserSigningKey, at: i64, entity: Entity) -> crate::protocols::AuthoredWrite {
        crate::protocols::AuthoredWrite {
            author_kind: crate::block::AuthorKind::User,
            author: issuer.user_id,
            session: Some(crate::block::EventHeaderSession::UserSessionId(
                issuer.session_id,
            )),
            author_time: at,
            mutations: vec![crate::operations::Mutation::Create(entity).into()],
            signature: None,
        }
    }

    pub fn from_create(w: &crate::protocols::AuthoredWrite) -> Result<Self, Malformed> {
        use crate::operations::Mutation;
        let [m] = w.mutations.as_slice() else {
            return Err(Malformed);
        };
        if m.header.entity_id != 0
            || w.author_kind != crate::block::AuthorKind::User
            || !matches!(
                w.session,
                Some(crate::block::EventHeaderSession::UserSessionId(_))
            )
        {
            return Err(Malformed);
        }
        let change = Mutation::try_from(m.clone())?;
        if crate::block::Mutation::from(change.clone()) != *m {
            return Err(Malformed);
        }
        match change {
            Mutation::Create(Entity::NodeInviteKey(k)) => Ok(Self::Node(*k)),
            Mutation::Create(Entity::UserInviteKey(k)) => Ok(Self::Invite(*k)),
            Mutation::Create(Entity::UserRecoveryKey(k)) if k.target_user_id != 0 => {
                Ok(Self::Recovery(*k))
            }
            _ => Err(Malformed),
        }
    }

    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Invite(_) => client::ACCEPT_INVITE,
            Self::Node(_) => client::ENROLLMENT_REQUEST,
            Self::Recovery(_) => client::REDEEM_RECOVERY,
        }
    }
    pub fn parent_id(&self) -> u64 {
        match self {
            Self::Invite(k) => k.invite_id,
            Self::Node(k) => k.invite_id,
            Self::Recovery(k) => k.recovery_id,
        }
    }
    pub fn issuer_id(&self) -> u64 {
        match self {
            Self::Invite(k) => k.issuer_signing_key_id,
            Self::Node(k) => k.issuer_signing_key_id,
            Self::Recovery(k) => k.issuer_signing_key_id,
        }
    }
    pub fn public_key(&self) -> &[u8; 32] {
        match self {
            Self::Invite(k) => &k.public_key,
            Self::Node(k) => &k.public_key,
            Self::Recovery(k) => &k.public_key,
        }
    }
    pub fn target_user_id(&self) -> u64 {
        match self {
            Self::Invite(_) => 0,
            Self::Node(_) => 0,
            Self::Recovery(k) => k.target_user_id,
        }
    }
    pub fn assigned(&self, id: u64) -> Entity {
        match self {
            Self::Invite(k) => UserInviteKey { id, ..*k }.into(),
            Self::Node(k) => NodeInviteKey { id, ..*k }.into(),
            Self::Recovery(k) => UserRecoveryKey { id, ..*k }.into(),
        }
    }
}

/// All live keys, in ascending ID order. Each public key is immutable
/// until revoked. A live credential therefore always has version one.
pub fn admission<'a>(keys: impl IntoIterator<Item = &'a UserKey>) -> [u8; 32] {
    let mut h = Sha256::new().chain_update(b"OpenDeploy/admit-user/v1");
    for k in keys {
        h.update(Sha256::digest(k.encoded()));
    }
    h.finalize().into()
}

use crate::{
    block::MutationKind::{Clone, Create, Update},
    codec::Malformed,
    entities::core::*,
    operation_id::{client, cluster},
    operations::{CoreValue, Entity, EntityType as T},
    wire::CoreMutation,
};

impl CoreEvent {
    /// Select the proof for an ordinary client write in VerifiedWrites.
    /// Root and control operations have their own authority rules.
    pub fn requires_user_key<E: From<Malformed>>(
        &self,
        mut node_status: impl FnMut(u64) -> Result<NodeLifecycleStatus, E>,
    ) -> Result<bool, E> {
        use crate::partitions::unredacted;
        for m in &self.mutations {
            let h = &m.header;
            if h.entity_type == T::AuthzGrant as u32
                || h.entity_type == T::AuthzGrantTemplate as u32
                || (h.entity_type == T::ServiceAccount as u32 && h.kind == Create)
            {
                return Ok(true);
            }
            if h.kind != Update {
                continue;
            }
            if self.header.operation_id == client::USER_APPROVAL && h.entity_type == T::User as u32
            {
                let user = unredacted::User::decode(m.unredacted.as_deref().ok_or(Malformed)?)?;
                if user.status == UserStatus::Active {
                    return Ok(true);
                }
            }
            if self.header.operation_id == client::ENTITY_WRITES && h.entity_type == T::Node as u32
            {
                let node = unredacted::Node::decode(m.unredacted.as_deref().ok_or(Malformed)?)?;
                if node.status == NodeLifecycleStatus::MemberActive
                    && node_status(h.entity_id)? == NodeLifecycleStatus::EnrollmentRequested
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Core receipts and their public replay frames share this inverse.
/// Only typed reference slots may name a newly allocated ID.
fn restore(
    m: &mut CoreMutation,
    op: u32,
    index: usize,
    created: &[CoreMutation],
) -> Result<(), Malformed> {
    let ty = m.header.entity_type;
    let Some(payload) = m.unredacted.as_mut() else {
        return Ok(());
    };
    let create = matches!(m.header.kind, Create | Clone);
    if create {
        let mut v = CoreValue::decode(ty, payload)?;
        if v.id() != m.header.entity_id {
            return Err(Malformed);
        }
        *payload = v.unassigned()?;
        m.header.entity_id = 0;
    }
    if index == 0
        && ty == T::Secret as u32
        && matches!(
            op,
            client::SECRET_VALUE | client::SECRET_MOVE | cluster::ACME_ATTEMPT_CERTIFICATE
        )
    {
        // Drop the redacted partition digest, which includes the keeper's
        // seal. The author commits to the key ID, ciphertext and inner wrap.
        if m.commitments.len() != 4 {
            return Err(Malformed);
        }
        m.commitments.remove(0);
    } else if m.header.kind == Update
        && match op {
            client::SECRET_PLACEMENT => ty == T::Secret as u32,
            client::ENTITY_WRITES => ty == T::Node as u32,
            client::USER_APPROVAL | client::REDEEM_RECOVERY => ty == T::User as u32,
            client::VIEWED_UPDATES => [
                T::UserInvite,
                T::UserRecovery,
                T::AgentSessionInvite,
                T::NodeInvite,
            ]
            .iter()
            .any(|t| *t as u32 == ty),
            _ => false,
        }
    {
        m.commitments = vec![Sha256::digest([]).into()];
    }
    if !matches!(
        op,
        client::ADMIT_ADMIN
            | client::CREATE_ROOT_ADMIN
            | client::ACCEPT_INVITE
            | client::SECRET_MOVE
            | client::PLAIN_VALUE_MOVE
            | client::ASSET_MOVE
            | client::DEPLOYMENT_MOVE
            | cluster::ACME_ATTEMPT_CERTIFICATE
    ) {
        return Ok(());
    }
    for (pos, prior) in created.iter().enumerate() {
        let h = &prior.header;
        if !matches!(h.kind, Create | Clone) || h.entity_id == 0 {
            continue;
        }
        let new_id = (1u64 << 52) + pos as u64;
        let replace = |id: &mut u64, expected: T| {
            if expected as u32 == h.entity_type && *id == h.entity_id {
                *id = new_id;
            }
        };
        if matches!(
            op,
            client::ADMIT_ADMIN | client::CREATE_ROOT_ADMIN | client::ACCEPT_INVITE
        ) && h.entity_type == T::User as u32
        {
            let mut entity = Entity::decode(ty, payload)?;
            match &mut entity {
                Entity::UserKey(k) => replace(&mut k.user_id, T::User),
                Entity::AuthzGrant(g) => {
                    if let AuthzGrantUsers::AuthzExactUsers(u) = &mut g.users {
                        for id in &mut u.users {
                            replace(id, T::User);
                        }
                    }
                }
                _ => return Err(Malformed),
            }
            *payload = entity.encoded();
        } else if matches!(
            op,
            client::SECRET_MOVE
                | client::PLAIN_VALUE_MOVE
                | client::ASSET_MOVE
                | client::DEPLOYMENT_MOVE
                | cluster::ACME_ATTEMPT_CERTIFICATE
        ) {
            match CoreValue::decode(ty, payload)? {
                CoreValue::Deployment(mut v) => {
                    for pin in &mut v.dependencies.secrets {
                        replace(&mut pin.secret_id, T::Secret);
                    }
                    for pin in &mut v.dependencies.assets {
                        replace(&mut pin.asset_id, T::Asset);
                    }
                    for pin in &mut v.dependencies.plain_values {
                        replace(&mut pin.plain_value_id, T::PlainValue);
                    }
                    for a in &mut v.dependencies.addresses {
                        replace(&mut a.deployment_id, T::Deployment);
                    }
                    for a in &mut v.dependencies.volumes {
                        replace(&mut a.deployment_id, T::Deployment);
                    }
                    *payload = v.encoded();
                }
                CoreValue::Whole(Entity::Ingress(mut v)) => {
                    if let IngressConfig::HttpsConfig(c) = &mut v.config
                        && let Some(HttpsConfigCertSource::SecretCertSource(s)) = &mut c.cert_source
                    {
                        replace(&mut s.secret.secret_id, T::Secret);
                    }
                    *payload = v.encoded();
                }
                CoreValue::Whole(Entity::NetworkPolicy(mut v)) => {
                    for peer in [&mut v.source, &mut v.destination] {
                        if let NetworkPolicyPeerTarget::DeploymentPeer(d) = &mut peer.target {
                            replace(&mut d.deployment_id, T::Deployment);
                        }
                    }
                    *payload = v.encoded();
                }
                CoreValue::Whole(Entity::AcmeIssuanceAttempt(mut v)) => {
                    if let Some(c) = &mut v.certificate {
                        replace(&mut c.secret.secret_id, T::Secret);
                    }
                    *payload = v.encoded();
                }
                _ => return Err(Malformed),
            }
        }
    }
    Ok(())
}

impl WriteProof {
    /// The reported half of a combined login contains a bearer hash. Only
    /// the core delegation is signed. It includes the public session handle.
    pub fn challenge(
        &self,
        tenant: &[u8; 32],
        event: &CoreEvent,
        approved: Option<[u8; 32]>,
    ) -> Result<[u8; 32], Malformed> {
        let mut h = Sha256::new()
            .chain_update(b"OpenDeploy/authored-write/v1")
            .chain_update(tenant)
            .chain_update(block_codec::CORE_FIELD.to_be_bytes())
            .chain_update(self.key_id.to_be_bytes())
            .chain_update(self.nonce)
            .chain_update(Sha256::digest(block_codec::encoded_header(&event.header)));
        h.update([0, approved.is_some() as u8]);
        if let Some(keys) = approved {
            h.update(keys);
        }
        // Installing a replacement machine slot retires only the matching
        // previous slots. Replay checks that exact set against prior state.
        let proposed = if event.header.operation_id == cluster::ACQUIRE_PRIMARY_MATERIAL {
            std::slice::from_ref(event.mutations.last().ok_or(Malformed)?)
        } else {
            event.mutations.as_slice()
        };
        let mutations: Vec<_> = proposed
            .iter()
            .filter(|m| !T::is_reported(m.header.entity_type))
            .cloned()
            .collect();
        if mutations.is_empty() {
            return Err(Malformed);
        }
        h.update(
            u32::try_from(mutations.len())
                .map_err(|_| Malformed)?
                .to_be_bytes(),
        );
        let op = event.header.operation_id;
        for (i, m) in mutations.iter().enumerate() {
            let mut proposed = m.clone();
            restore(&mut proposed, op, i, &mutations[..i])?;
            h.update(proposed.mutation_hash());
        }
        Ok(h.finalize().into())
    }
}

impl crate::protocols::AuthoredWrite {
    /// Build the proposal that replay reconstructs from the accepted mutations.
    pub fn signing_event(
        &self,
        operation_id: u32,
        parts: Option<&crate::protocols::CustodialWriteParts>,
    ) -> Result<CoreEvent, Malformed> {
        let mut e = CoreEvent {
            header: crate::block::EventHeader {
                author_kind: self.author_kind,
                author: self.author,
                session: self.session.clone(),
                author_time: self.author_time,
                operation_id,
            },
            signature: None,
            mutations: self.mutations.iter().map(CoreMutation::from_full).collect(),
        };
        if let Some(parts) = parts {
            let first = e.mutations.first_mut().ok_or(Malformed)?;
            if first.commitments.len() != 1
                || first.header.entity_type != T::Secret as u32
                || self.custody_origin(operation_id) != Some(parts.wrap.origin)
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

/// Both the browser and the writer use this exact shape. New grants and
/// credentials refer to the user created in position zero.
pub fn admin_proposal(
    at: i64,
    name: String,
    handle: Vec<u8>,
    material: WebAuthnKey,
) -> crate::protocols::AuthoredWrite {
    use crate::operations::Mutation;
    let user = User::from(LogicalUser {
        id: 0,
        name: Some(NonEmptyString(name)),
        email: None,
        password_hash: None,
        status: UserStatus::Active,
        invite: None,
        web_authn_id: handle,
    });
    let grant = AuthzGrant {
        id: 0,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers {
            users: vec![1 << 52],
        }),
        grant: AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
            template_id: 1,
            args: vec![],
        }),
    };
    let key = UserKey {
        id: 0,
        user_id: 1 << 52,
        material: UserKeyMaterial::WebAuthnKey(material),
        revoked_at: None,
        label: String::new(),
    };
    crate::protocols::AuthoredWrite {
        author_kind: crate::block::AuthorKind::RootKey,
        author: 1,
        session: None,
        author_time: at,
        signature: None,
        mutations: [Entity::from(user), grant.into(), key.into()]
            .into_iter()
            .map(|e| Mutation::Create(e).into())
            .collect(),
    }
}

/// Canonical public redemption. On recovery the primary copies the user's
/// redacted profile partition from the predecessor.
pub fn redemption(
    link: &CopyKey,
    ctx: &crate::protocols::RedemptionContext,
    at: i64,
    name: Option<NonEmptyString>,
    handle: Vec<u8>,
    key: WebAuthnKey,
) -> Result<crate::protocols::AuthoredWrite, Malformed> {
    use crate::{block::AuthorKind, operations::Mutation, protocols::AuthoredWrite};
    let mut changes: Vec<Mutation> = vec![];
    let mut user = LogicalUser {
        id: 0,
        name,
        email: None,
        password_hash: None,
        web_authn_id: handle,
        status: UserStatus::UnapprovedLocked,
        invite: Some(link.parent_id()),
    };
    let (author_kind, user_id) = if let Some(plan) = &ctx.recovery {
        let mut r = plan.record.clone();
        let id = r.unredacted.user_id;
        if link.operation_id() != client::REDEEM_RECOVERY
            || link.target_user_id() != id
            || link.parent_id() != r.unredacted.id
            || !r.redacted.link_key.is_empty()
            || r.unredacted.redeemed_at.is_some()
            || r.unredacted.revoked_at.is_some()
            || user.name.is_some()
            || !user.web_authn_id.is_empty()
            || plan.credentials.is_empty()
        {
            return Err(Malformed);
        }
        user.id = id;
        user.invite = plan.invite;
        user.status = UserStatus::RecoveringLocked;
        r.unredacted.redeemed_at = Some(at);
        changes.push(Mutation::Update {
            entity: User::from(user).into(),
            version: plan.user_version.checked_add(1).ok_or(Malformed)?,
        });
        changes.push(Mutation::Update {
            entity: r.into(),
            version: 2,
        });
        for mut old in plan.credentials.clone() {
            if old.user_id != id || old.revoked_at.is_some() {
                return Err(Malformed);
            }
            old.revoked_at = Some(at);
            changes.push(Mutation::Update {
                entity: old.into(),
                version: 2,
            });
        }
        (AuthorKind::UserRecovery, id)
    } else {
        if link.operation_id() != client::ACCEPT_INVITE
            || link.target_user_id() != 0
            || user.web_authn_id.len() != 32
            || user
                .name
                .as_ref()
                .is_none_or(|n| n.0.is_empty() || n.0.trim() != n.0)
        {
            return Err(Malformed);
        }
        changes.push(Mutation::Create(User::from(user).into()));
        (AuthorKind::UserInvite, 1 << 52)
    };
    changes.push(Mutation::Create(
        UserKey {
            id: 0,
            user_id,
            material: UserKeyMaterial::WebAuthnKey(key),
            revoked_at: None,
            label: String::new(),
        }
        .into(),
    ));
    Ok(AuthoredWrite {
        author_kind,
        author: link.parent_id(),
        session: None,
        author_time: at,
        signature: None,
        mutations: changes.into_iter().map(Into::into).collect(),
    })
}
