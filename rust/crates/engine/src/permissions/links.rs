//! A link carries an ordinary issuer-signed key create. Resolve its ID and
//! recheck live authority against staged state on every redemption.
use super::*;
use crate::{
    Entity, Mutation,
    verifier::proof::{decode_proof, ed, require, valid_public, verify_key_create},
};
use datamodel::{
    authority::{CopyKey, redemption},
    operation_id::client,
    protocols::{AuthoredWrite, RecoveryPlan, RedemptionContext},
    wire::CoreEvent,
};

fn signed(write: &AuthoredWrite, operation: u32) -> Result<CoreEvent> {
    let mut event = write.signing_event(operation, None)?;
    event.signature = Some(write.signature.as_ref().ok_or(Error::Denied)?.0.clone());
    Ok(event)
}

impl State<'_> {
    fn stored_copy(&self, operation: u32, id: u64) -> Result<CopyKey> {
        match operation {
            client::ENROLLMENT_REQUEST => Ok(CopyKey::Node(self.require(id)?)),
            client::ACCEPT_INVITE => Ok(CopyKey::Invite(self.require(id)?)),
            client::REDEEM_RECOVERY => Ok(CopyKey::Recovery(self.require(id)?)),
            _ => Err(Error::Denied),
        }
    }

    /// An exact retry may resolve an existing key, but the public key must
    /// never acquire a different parent, issuer, purpose or recovery target.
    fn registered_copy(&self, c: &CopyKey) -> Result<Option<u64>> {
        let id = match self {
            Self::Committed(e) => e.indexes().laws.access.copy_key(c.public_key()),
            Self::Writer(w) => w.view().laws().access.copy_key(c.public_key()),
        };
        if let Some(id) = id {
            require(self.stored_copy(c.operation_id(), id)?.assigned(id) == c.assigned(id))?;
        } else {
            require(valid_public(c.public_key()))?;
        }
        Ok(id)
    }

    fn redemption_context(
        &self,
        at: i64,
        rp: &str,
        c: &CopyKey,
        create: Option<&CoreEvent>,
    ) -> Result<RedemptionContext> {
        let tenant = self.require::<ControlRecord>(1)?.statement.digest();
        let issuer = self.require::<UserSigningKey>(c.issuer_id())?;
        let parent = self.require::<UserKey>(issuer.user_key_id)?;
        require(
            issuer.revoked_at.is_none()
                && issuer.expires_at > at
                && parent.revoked_at.is_none()
                && issuer.user_id == parent.user_id
                && self.require::<User>(issuer.user_id)?.unredacted.status == UserStatus::Active
                && {
                    let rights = Permissions::load(self, Subject::User(issuer.user_id), false)?;
                    match c {
                        CopyKey::Node(_) => rights.node(AuthzNodePermission::Enrol),
                        _ => rights.is_cluster_admin(),
                    }
                },
        )?;
        if let Some(event) = create {
            verify_key_create(&tenant, event, &issuer, at)?;
        }
        let recovery = match c.operation_id() {
            client::ENROLLMENT_REQUEST => {
                let invite = self.require::<NodeInvite>(c.parent_id())?;
                let u = &invite.unredacted;
                require(
                    invite.redacted.link_key.is_empty()
                        && u.expires_at.is_none_or(|t| t > at)
                        && u.revoked_at.is_none()
                        && u.max_uses.is_none_or(|m| u.uses < m.0),
                )?;
                None
            }
            client::ACCEPT_INVITE => {
                let link = self.require::<UserInvite>(c.parent_id())?;
                let u = &link.unredacted;
                require(
                    c.target_user_id() == 0
                        && link.redacted.link_key.is_empty()
                        && u.expires_at > at
                        && u.revoked_at.is_none()
                        && u.max_uses.is_none_or(|m| u.uses < m.0),
                )?;
                None
            }
            client::REDEEM_RECOVERY => {
                let record = self.require::<UserRecovery>(c.parent_id())?;
                let r = &record.unredacted;
                let user = c.target_user_id();
                require(
                    user == r.user_id
                        && r.expires_at > at
                        && r.revoked_at.is_none()
                        && r.redeemed_at.is_none()
                        && record.redacted.link_key.is_empty(),
                )?;
                let row = self.latest::<User>(user)?;
                let u = row.value.ok_or(Error::Denied)?;
                require(
                    matches!(
                        u.unredacted.status,
                        UserStatus::Active | UserStatus::RecoveringLocked
                    ) && u.redacted.authentication.credentials.is_empty()
                        && u.redacted.password_hash.is_none(),
                )?;
                let refs: Vec<_> = match self {
                    Self::Committed(e) => {
                        e.indexes().laws.referring_to(series::USER, user).collect()
                    }
                    Self::Writer(w) => w.view().referring_to(series::USER, user).collect(),
                };
                let mut credentials = vec![];
                for (_, id) in refs.into_iter().filter(|(ty, _)| *ty == series::USER_KEY) {
                    let k = self.require::<UserKey>(id)?;
                    if k.revoked_at.is_none() {
                        credentials.push(k);
                    }
                }
                require(!credentials.is_empty())?;
                credentials.sort_by_key(|k| k.id);
                Some(RecoveryPlan {
                    record,
                    user_version: row.metadata.authorship.version.0,
                    invite: u.unredacted.invite,
                    credentials,
                })
            }
            _ => return Err(Error::Denied),
        };
        Ok(RedemptionContext {
            tenant,
            issuer_key: issuer.public_key,
            issued_at: at,
            relying_party_id: rp.into(),
            recovery,
        })
    }
}

impl WriteContext<'_> {
    pub(crate) fn verify_node_invite(&self, op: &Operation) -> Result<()> {
        let event = CoreEvent::from_full(&op.proposal());
        let proof = decode_proof(&event, self.time())?;
        let state = State::Writer(self);
        let key = state.stored_copy(client::ENROLLMENT_REQUEST, proof.key_id)?;
        require(key.parent_id() == op.header.author && proof.assertion.is_none())?;
        let ctx = state.redemption_context(self.time(), "", &key, None)?;
        ed(
            key.public_key(),
            &proof.challenge(&ctx.tenant, &event, None)?,
            &proof.signature,
        )
    }
}

impl Engine {
    pub fn check_signed_link(
        &self,
        at: i64,
        rp: &str,
        create: &AuthoredWrite,
    ) -> Result<RedemptionContext> {
        let key = CopyKey::from_create(create)?;
        let event = signed(create, client::ENTITY_WRITES)?;
        let state = State::Committed(self);
        state.registered_copy(&key)?;
        state.redemption_context(at, rp, &key, Some(&event))
    }

    /// A retry returns the original ID without adding another event.
    /// Registration by itself consumes no use and grants no account access.
    pub fn register_link_key(&mut self, now: i64, create: AuthoredWrite) -> Result<u64> {
        let key = CopyKey::from_create(&create)?;
        let event = signed(&create, client::ENTITY_WRITES)?;
        self.write(now, |w| {
            let state = State::Writer(w);
            state.redemption_context(w.time(), "", &key, Some(&event))?;
            if let Some(id) = state.registered_copy(&key)? {
                return Ok(id);
            }
            w.record_copy_key(event.header, create.signature.ok_or(Error::Denied)?, &key)
        })
    }

    pub fn redeem_signed_link(&mut self, now: i64, write: AuthoredWrite) -> Result<u64> {
        let op = match write.author_kind {
            AuthorKind::UserInvite => client::ACCEPT_INVITE,
            AuthorKind::UserRecovery => client::REDEEM_RECOVERY,
            _ => return Err(Error::Denied),
        };
        let event = signed(&write, op)?;
        self.write(now, |w| {
            let h = &event.header;
            let proof = decode_proof(&event, w.time())?;
            let state = State::Writer(w);
            let c = state.stored_copy(op, proof.key_id)?;
            require(h.session.is_none() && h.author == c.parent_id() && proof.assertion.is_none())?;
            let ctx = state.redemption_context(w.time(), "", &c, None)?;
            let mut changes = write
                .mutations
                .iter()
                .cloned()
                .map(Mutation::try_from)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let Some(Mutation::Create(Entity::UserKey(key))) = changes.last() else {
                return Err(Error::Denied);
            };
            let UserKeyMaterial::WebAuthnKey(material) = &key.material else {
                return Err(Error::Denied);
            };
            let (name, handle) = match changes.first() {
                Some(Mutation::Create(Entity::User(u))) => (
                    u.redacted.name.clone(),
                    u.redacted.authentication.web_authn_id.clone(),
                ),
                Some(Mutation::Update {
                    entity: Entity::User(_),
                    ..
                }) => (None, vec![]),
                _ => return Err(Error::Denied),
            };
            let expected = redemption(&c, &ctx, h.author_time, name, handle, material.clone())
                .map_err(|_| Error::Denied)?;
            require(
                expected.author_kind == h.author_kind && expected.mutations == write.mutations,
            )?;
            ed(
                c.public_key(),
                &proof
                    .challenge(&ctx.tenant, &event, None)
                    .map_err(|_| Error::Denied)?,
                &proof.signature,
            )?;
            let id = if ctx.recovery.is_some() {
                let id = c.target_user_id();
                let Mutation::Update {
                    entity: Entity::User(u),
                    ..
                } = &mut changes[0]
                else {
                    unreachable!()
                };
                u.redacted = w.view().require::<User>(id)?.redacted;
                id
            } else {
                let id = w.next_id(series::USER);
                let Mutation::Create(u) = &mut changes[0] else {
                    unreachable!()
                };
                u.assign(id)?;
                id
            };
            let Mutation::Create(Entity::UserKey(k)) = changes.last_mut().unwrap() else {
                unreachable!()
            };
            k.id = w.next_id(series::USER_KEY);
            k.user_id = id;
            let delta = w.prepare_changes(changes)?;
            w.apply(event.header, write.signature, delta)?;
            if ctx.recovery.is_some() {
                w.end_sessions(id)?;
            } else {
                w.user_invite_used(w.view().require::<UserInvite>(c.parent_id())?)?;
            }
            Ok(id)
        })
    }
}
