//! The issuer registers an immutable copy key independently of redemption.
//! Both events require current authority and a live parent.
use super::*;
use datamodel::authority::CopyKey;

fn key(v: &Value) -> Result<CopyKey> {
    match v {
        Value::Whole(Entity::NodeInviteKey(k)) => Ok(CopyKey::Node(*k.clone())),
        Value::Whole(Entity::AgentSessionInviteKey(k)) => Ok(CopyKey::Agent(*k.clone())),
        Value::Whole(Entity::UserInviteKey(k)) => Ok(CopyKey::Invite(*k.clone())),
        Value::Whole(Entity::UserRecoveryKey(k)) => Ok(CopyKey::Recovery(*k.clone())),
        _ => Err(Error::Denied),
    }
}

pub(super) fn consume(op: u32) -> Option<u32> {
    match op {
        client::ACCEPT_INVITE => Some(system::CONSUME_USER_INVITE),
        client::ENROLLMENT_REQUEST => Some(system::CONSUME_NODE_INVITE),
        _ => None,
    }
}

impl CoreVerifier {
    fn copy_rights(&self, key: &CopyKey, issuer: &UserSigningKey) -> Result<()> {
        if let CopyKey::Agent(k) = key {
            let Value::AgentSessionInvite(v) = self.get((AGENT_INVITE, k.invite_id))? else {
                unreachable!()
            };
            return require(v.user_id == issuer.user_id);
        }
        let rights = self.permissions(Subject::User(issuer.user_id), false)?;
        require(match key {
            CopyKey::Node(_) => rights.node(AuthzNodePermission::Enrol),
            _ => rights.is_cluster_admin(),
        })
    }

    pub(super) fn copy_create(
        &self,
        p: &AuthorityPolicy,
        event: &CoreEvent,
        at: i64,
    ) -> Result<()> {
        let c = key(&body(&event.mutations[0])?)?;
        require(valid_public(c.public_key()))?;
        let issuer = self.signer(c.issuer_id(), at)?;
        let proof = p.proof(event, at)?;
        let h = &event.header;
        require(
            h.author_kind == Kind::User
                && h.session.is_none()
                && h.author == issuer.user_id
                && proof.key_id == issuer.id,
        )?;
        self.copy_rights(&c, issuer)?;
        signature(p, event, &proof, &issuer.public_key, None)?;
        match c {
            CopyKey::Agent(k) => {
                let Value::AgentSessionInvite(v) = self.get((AGENT_INVITE, k.invite_id))? else {
                    unreachable!()
                };
                require(crate::submission::agent_invite_open(
                    datamodel::views::of(v.as_ref()).as_ref(),
                    at,
                ))
            }
            CopyKey::Node(k) => {
                let Value::NodeInvite(v) = self.get((NODE_INVITE, k.invite_id))? else {
                    unreachable!()
                };
                require(
                    v.status == NodeInviteStatus::Active
                        && v.expires_at.is_none_or(|t| t > at)
                        && v.max_uses.is_none_or(|max| v.uses < max.0),
                )
            }
            CopyKey::Invite(k) => {
                let Value::UserInvite(v) = self.get((USER_INVITE, k.invite_id))? else {
                    unreachable!()
                };
                require(
                    v.status == UserInviteStatus::Active
                        && v.expires_at > at
                        && v.max_uses.is_none_or(|max| v.uses < max.0),
                )
            }
            CopyKey::Recovery(k) => {
                let Value::Whole(Entity::UserRecovery(r)) =
                    self.get((USER_RECOVERY, k.recovery_id))?
                else {
                    unreachable!()
                };
                require(
                    r.user_id == k.target_user_id
                        && r.status == UserRecoveryStatus::Active
                        && r.expires_at > at
                        && self.user(r.user_id)?.status == UserStatus::Active,
                )
            }
        }
    }

    pub(super) fn link(
        &self,
        p: &AuthorityPolicy,
        write: &CoreEvent,
        e: &CoreEvent,
        at: i64,
        next: Option<&CoreEvent>,
    ) -> Result<()> {
        let h = &e.header;
        let id = h.author;
        require(h.session.is_none())?;
        if let Some(op) = consume(h.operation_id) {
            let next = next.ok_or(Error::Denied)?;
            require(
                next.header.operation_id == op
                    && next
                        .mutations
                        .first()
                        .is_some_and(|m| m.header.entity_id == id),
            )?;
        }
        let first = &e.mutations[0];
        let mut target = 0;
        match (h.operation_id, h.author_kind) {
            (client::REDEEM_RECOVERY, Kind::UserRecovery) => {
                let u = visible_views::UserView::validate(fields(first, USER)?)?;
                let Value::Whole(Entity::UserRecovery(r)) = self.get((USER_RECOVERY, id))? else {
                    unreachable!()
                };
                target = r.user_id;
                require(
                    u.id() == target
                        && e.mutations[1].header.entity_id == id
                        && r.status == UserRecoveryStatus::Active
                        && r.expires_at > at
                        && u.status() == UserStatus::RecoveringLocked
                        && self.user(target)?.status == UserStatus::Active,
                )?;
                self.replace_keys(target, &e.mutations[2..], true)?;
            }
            (client::ACCEPT_INVITE, Kind::UserInvite) => {
                let u = visible_views::UserView::validate(fields(first, USER)?)?;
                let Value::UserInvite(v) = self.get((USER_INVITE, id))? else {
                    unreachable!()
                };
                require(
                    v.expires_at > at
                        && v.status == UserInviteStatus::Active
                        && v.max_uses.is_none_or(|m| v.uses < m.0)
                        && u.invite() == Some(id)
                        && u.status() == UserStatus::UnapprovedLocked,
                )?;
                self.replace_keys(u.id(), &e.mutations[1..], false)?;
            }
            (client::ENROLLMENT_REQUEST, Kind::NodeInvite) => {
                let n = visible_views::NodeView::validate(fields(first, NODE)?)?;
                let Value::NodeInvite(v) = self.get((NODE_INVITE, id))? else {
                    unreachable!()
                };
                require(
                    v.expires_at.is_none_or(|t| t > at)
                        && v.status == NodeInviteStatus::Active
                        && v.max_uses.is_none_or(|max| v.uses < max.0)
                        && n.invite() == Some(id)
                        && n.status() == NodeLifecycleStatus::EnrollmentRequested,
                )?;
                crate::verifier::proof::check_enrollment(&p.tenant, &n)?;
            }
            _ => return Err(Error::Denied),
        }
        let kind = match h.operation_id {
            client::ENROLLMENT_REQUEST => NODE_INVITE_KEY,
            client::ACCEPT_INVITE => USER_INVITE_KEY,
            client::REDEEM_RECOVERY => USER_RECOVERY_KEY,
            _ => return Err(Error::Denied),
        };
        let proof = p.proof(write, at)?;
        let c = key(self.get((kind, proof.key_id))?)?;
        require(c.parent_id() == id && c.target_user_id() == target)?;
        // Only registration requires the temporary key itself to be live.
        let Value::Whole(Entity::UserSigningKey(issuer)) =
            self.get((USER_SIGNING_KEY, c.issuer_id()))?
        else {
            unreachable!()
        };
        self.credential(issuer.user_key_id, issuer.user_id)?;
        self.copy_rights(&c, issuer)?;
        signature(p, write, &proof, c.public_key(), None)
    }
}
