//! The issuer registers a copy before sharing its private key. Later uses
//! check the permanent credential, current permissions and parent policy.
use super::*;
use crate::{
    Change, EntityView, Mutation,
    verifier::proof::{decode_proof, ed, require},
};
use datamodel::{
    authority::{CopyKey, redemption},
    block::WriteEvent,
    operation_id::client,
    protocols::{RecoveryPlan, RedemptionContext},
    wire::CoreEvent,
};

fn signed(proposal: &WriteEvent, operation: u32) -> Result<CoreEvent> {
    require(proposal.header.operation_id == operation && proposal.signature.is_some())?;
    Ok(CoreEvent::from_full(proposal))
}

impl State<'_> {
    fn stored_copy(&self, operation: u32, id: u64) -> Result<CopyKey> {
        match operation {
            client::ENROLLMENT_REQUEST => Ok(CopyKey::Node(self.require(id)?)),
            client::REQUEST_AGENT_SESSION => Ok(CopyKey::Agent(self.require(id)?)),
            client::ACCEPT_INVITE => Ok(CopyKey::Invite(self.require(id)?)),
            client::REDEEM_RECOVERY => Ok(CopyKey::Recovery(self.require(id)?)),
            _ => Err(Error::Denied),
        }
    }

    /// A registered copy outlives its issuer's temporary signing key.
    /// The binding to a permanent key and user is immutable.
    pub(super) fn check_copy_issuer(&self, copy: &CopyKey) -> Result<()> {
        let issuer = self.require_view::<UserSigningKey>(copy.issuer_id())?;
        let parent = self.require_view::<UserKey>(issuer.user_key_id())?;
        require(
            parent.status() == UserKeyStatus::Active
                && issuer.user_id() == parent.user_id()
                && self
                    .require_view::<User>(issuer.user_id())?
                    .unredacted()
                    .status()
                    == UserStatus::Active,
        )?;
        if let CopyKey::Agent(k) = copy {
            let link = self.require_view::<AgentSessionInvite>(k.invite_id)?;
            return require(link.unredacted().user_id() == issuer.user_id());
        }
        let rights = Permissions::load(self, Subject::User(issuer.user_id()), false)?;
        require(match copy {
            CopyKey::Node(_) => rights.node(AuthzNodePermission::Enrol),
            _ => rights.is_cluster_admin(),
        })
    }

    fn check_copy(&self, at: i64, copy: &CopyKey) -> Result<Option<UserRecovery>> {
        self.check_copy_issuer(copy)?;
        match copy {
            CopyKey::Node(k) => {
                let link = self.require_view::<NodeInvite>(k.invite_id)?;
                let u = link.unredacted();
                require(
                    u.expires_at().is_none_or(|t| t > at)
                        && u.status() == NodeInviteStatus::Active
                        && u.max_uses().is_none_or(|m| u.uses() < m.0),
                )?;
            }
            CopyKey::Agent(k) => {
                let link = self.require_view::<AgentSessionInvite>(k.invite_id)?;
                require(crate::submission::agent_invite_open(link.unredacted(), at))?;
            }
            CopyKey::Invite(k) => {
                let link = self.require_view::<UserInvite>(k.invite_id)?;
                let u = link.unredacted();
                require(
                    u.expires_at() > at
                        && u.status() == UserInviteStatus::Active
                        && u.max_uses().is_none_or(|m| u.uses() < m.0),
                )?;
            }
            CopyKey::Recovery(k) => {
                let r = self.require::<UserRecovery>(k.recovery_id)?;
                require(
                    k.target_user_id == r.user_id
                        && r.expires_at > at
                        && r.status == UserRecoveryStatus::Active
                        && self.require_view::<User>(r.user_id)?.unredacted().status()
                            == UserStatus::Active,
                )?;
                return Ok(Some(r));
            }
        }
        Ok(None)
    }

    fn redemption_context(&self, at: i64, rp: &str, copy: CopyKey) -> Result<RedemptionContext> {
        let recovery = if let Some(record) = self.check_copy(at, &copy)? {
            let row = self.latest::<User>(record.user_id)?;
            Some(RecoveryPlan {
                name: self
                    .require_view::<UserProfile>(record.user_id)?
                    .redacted()
                    .name()
                    .map(|n| NonEmptyString(n.into())),
                credentials: self.live_keys(record.user_id)?,
                record,
                user_version: row.metadata.authorship.version.0,
                user: row.value.ok_or(Error::Denied)?,
            })
        } else {
            None
        };
        Ok(RedemptionContext {
            tenant: self.tenant(),
            copy_key: copy,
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
        require(
            key.parent_id() == op.header.author
                && proof.scheme == datamodel::authority::ProofScheme::Ed25519,
        )?;
        // request_enrollment reports a closed parent with its own refusal code.
        state.check_copy_issuer(&key)?;
        let tenant = state.tenant();
        ed(
            key.public_key(),
            &proof.challenge(&tenant, &event, None)?,
            &proof.signature,
        )?;
        let [Change::Create(EntityView::Node(node))] = op.changes.as_slice() else {
            return Err(Error::Rule(crate::Rule::NodeEnrollmentShape));
        };
        crate::verifier::proof::check_enrollment(&tenant, &node.unredacted())
    }
}

impl Engine {
    /// Only a holder may read the target's complete recovery plan.
    pub fn check_link_holder(
        &self,
        at: i64,
        rp: &str,
        request: &datamodel::protocols::SignedLinkCheck,
    ) -> Result<RedemptionContext> {
        let state = State::Committed(self);
        let key = state.stored_copy(request.operation_id, request.key_id)?;
        ed(
            key.public_key(),
            &datamodel::protocols::SignedLinkCheck::digest(request.operation_id, request.key_id),
            &request.proof,
        )?;
        state.redemption_context(at, rp, key)
    }

    /// A copy is an ordinary issuer-signed create. It consumes no use.
    pub fn register_link_key(&mut self, now: i64, create: Operation) -> Result<u64> {
        let [change] = create.changes.as_slice() else {
            return Err(Error::Form(datamodel::wire::MalformedReason::Body));
        };
        let key = crate::body(CopyKey::created(&create.header, change))?;
        let event = signed(&create.proposal(), client::REGISTER_LINK_KEY)?;
        self.write(now, |w| {
            require(decode_proof(&event, w.time())?.key_id == key.issuer_id())?;
            State::Writer(w).check_copy(w.time(), &key)?;
            let id = w.next_id(match key {
                CopyKey::Invite(_) => series::USER_INVITE_KEY,
                CopyKey::Node(_) => series::NODE_INVITE_KEY,
                CopyKey::Recovery(_) => series::USER_RECOVERY_KEY,
                CopyKey::Agent(_) => series::AGENT_INVITE_KEY,
            });
            let delta = w.prepare_changes([Mutation::Create(key.assigned(id))])?;
            w.apply_submitted(
                event.header,
                create.signature,
                create.signing_context_hint,
                delta,
            )?;
            Ok(id)
        })
    }

    pub fn redeem_signed_link(&mut self, now: i64, write: Operation) -> Result<u64> {
        let op = match write.header.author_kind {
            AuthorKind::UserInvite => client::ACCEPT_INVITE,
            AuthorKind::UserRecovery => client::REDEEM_RECOVERY,
            _ => return Err(Error::Denied),
        };
        let proposal = write.proposal();
        let event = signed(&proposal, op)?;
        let mut changes = write.changes;
        self.write(now, |w| {
            let h = &event.header;
            let proof = decode_proof(&event, w.time())?;
            let state = State::Writer(w);
            let c = state.stored_copy(op, proof.key_id)?;
            require(
                h.session.is_none()
                    && h.author == c.parent_id()
                    && proof.scheme == datamodel::authority::ProofScheme::Ed25519,
            )?;
            let ctx = state.redemption_context(w.time(), "", c)?;
            let c = &ctx.copy_key;
            let Some(Change::Create(EntityView::UserKey(key))) = changes.last() else {
                return Err(Error::Denied);
            };
            crate::verifier::proof::validate_credential(key.material())?;
            let (name, handle) = match changes.as_slice() {
                [
                    Change::Create(EntityView::User(u)),
                    Change::Create(EntityView::UserProfile(p)),
                    ..,
                ] => (
                    p.redacted().name().map(|n| NonEmptyString(n.into())),
                    u.redacted().web_authn_id().to_vec(),
                ),
                [
                    Change::Update {
                        entity: EntityView::User(_),
                        ..
                    },
                    ..,
                ] => (None, vec![]),
                _ => return Err(Error::Denied),
            };
            let material = key.material().to_owned_record()?;
            let expected = redemption(c, &ctx, h.author_time, name, handle, material)
                .map_err(|_| Error::Denied)?;
            require(
                expected.header.author_kind == h.author_kind
                    && expected.mutations == proposal.mutations,
            )?;
            ed(
                c.public_key(),
                &proof
                    .challenge(&ctx.tenant, &event, None)
                    .map_err(|_| Error::Denied)?,
                &proof.signature,
            )?;
            w.assign_ids(&mut changes)?;
            let id = if ctx.recovery.is_some() {
                c.target_user_id()
            } else {
                let Change::Create(user) = &changes[0] else {
                    unreachable!()
                };
                user.id()
            };
            let Change::Create(EntityView::UserKey(k)) = changes.last_mut().unwrap() else {
                unreachable!()
            };
            *k = k.with(|e| e.user_id(id))?;
            let delta = w.prepare_changes(changes)?;
            w.apply_submitted(
                event.header,
                write.signature,
                write.signing_context_hint,
                delta,
            )?;
            if ctx.recovery.is_some() {
                w.end_sessions(id)?;
            } else {
                w.user_invite_used(w.view().require::<UserInvite>(c.parent_id())?)?;
            }
            Ok(id)
        })
    }
}
