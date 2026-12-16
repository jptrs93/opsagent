//! The issuer registers an immutable copy key independently of redemption.
//! Both events require current authority and a live parent.
use super::*;
use datamodel::authority::CopyKey;

fn key(v: &Value) -> Result<CopyKey> {
    match v {
        Value::Whole(Entity::NodeInviteKey(k)) => Ok(CopyKey::Node(*k.clone())),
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
    fn copy_issuer(&self, key: &CopyKey, at: i64) -> Result<&UserSigningKey> {
        let issuer = self.signer(key.issuer_id(), at)?;
        let rights = self.permissions(Subject::User(issuer.user_id), false)?;
        require(match key {
            CopyKey::Node(_) => rights.node(AuthzNodePermission::Enrol),
            _ => rights.is_cluster_admin(),
        })?;
        Ok(issuer)
    }

    pub(super) fn copy_create(
        &self,
        p: &AuthorityPolicy,
        event: &CoreEvent,
        at: i64,
    ) -> Result<()> {
        let c = key(&body(&event.mutations[0])?)?;
        require(valid_public(c.public_key()))?;
        let issuer = self.copy_issuer(&c, at)?;
        crate::verifier::proof::verify_key_create(&p.tenant, event, issuer, at)?;
        match c {
            CopyKey::Node(k) => {
                let Value::NodeInvite(v) = self.get((NODE_INVITE, k.invite_id))? else {
                    unreachable!()
                };
                require(
                    v.revoked_at.is_none()
                        && v.expires_at.is_none_or(|t| t > at)
                        && v.max_uses.is_none_or(|max| v.uses < max.0),
                )
            }
            CopyKey::Invite(k) => {
                let Value::UserInvite(v) = self.get((USER_INVITE, k.invite_id))? else {
                    unreachable!()
                };
                require(
                    v.revoked_at.is_none()
                        && v.expires_at > at
                        && v.max_uses.is_none_or(|max| v.uses < max.0),
                )
            }
            CopyKey::Recovery(k) => {
                let Value::UserRecovery(r) = self.get((USER_RECOVERY, k.recovery_id))? else {
                    unreachable!()
                };
                require(
                    r.user_id == k.target_user_id
                        && r.revoked_at.is_none()
                        && r.redeemed_at.is_none()
                        && r.expires_at > at
                        && matches!(
                            self.user(r.user_id)?.status,
                            UserStatus::Active | UserStatus::RecoveringLocked
                        ),
                )
            }
        }
    }

    pub(super) fn link(&self, p: &AuthorityPolicy, f: &CoreStreamFrame, i: usize) -> Result<()> {
        let e = &f.events[i];
        let h = &e.header;
        let id = h.author;
        let at = f.time;
        require(h.session.is_none())?;
        if let Some(op) = consume(h.operation_id) {
            let next = f.events.get(i + 1).ok_or(Error::Denied)?;
            require(
                next.header.operation_id == op
                    && next
                        .mutations
                        .first()
                        .is_some_and(|m| m.header.entity_id == id),
            )?;
        }
        let first = body(&e.mutations[0])?;
        let mut target = 0;
        match (h.operation_id, h.author_kind, first) {
            (client::REDEEM_RECOVERY, Kind::UserRecovery, Value::User(u)) => {
                let Value::UserRecovery(r) = self.get((USER_RECOVERY, id))? else {
                    unreachable!()
                };
                target = r.user_id;
                require(
                    u.id == target
                        && e.mutations[1].header.entity_id == id
                        && r.revoked_at.is_none()
                        && r.redeemed_at.is_none()
                        && r.expires_at > at
                        && u.status == UserStatus::RecoveringLocked
                        && matches!(
                            self.user(target)?.status,
                            UserStatus::Active | UserStatus::RecoveringLocked
                        ),
                )?;
                self.replace_keys(p, target, &e.mutations[2..], true)?;
            }
            (client::ACCEPT_INVITE, Kind::UserInvite, Value::User(u)) => {
                let Value::UserInvite(v) = self.get((USER_INVITE, id))? else {
                    unreachable!()
                };
                require(
                    v.expires_at > at
                        && u.invite == Some(id)
                        && u.status == UserStatus::UnapprovedLocked,
                )?;
                self.replace_keys(p, u.id, &e.mutations[1..], false)?;
            }
            (client::ENROLLMENT_REQUEST, Kind::NodeInvite, Value::Node(n)) => {
                let Value::NodeInvite(v) = self.get((NODE_INVITE, id))? else {
                    unreachable!()
                };
                require(
                    v.expires_at.is_none_or(|t| t > at)
                        && v.revoked_at.is_none()
                        && v.max_uses.is_none_or(|max| v.uses < max.0)
                        && valid_public(
                            n.signing_public_key
                                .0
                                .as_slice()
                                .try_into()
                                .map_err(|_| Error::Denied)?,
                        )
                        && n.invite == Some(id)
                        && n.status == NodeLifecycleStatus::EnrollmentRequested,
                )?;
            }
            _ => return Err(Error::Denied),
        }
        // Only locked user candidates may omit proof under the optional policy.
        // Recovery can revoke active credentials and always requires both proofs.
        if !p.verify_invites && e.signature.is_none() && h.operation_id == client::ACCEPT_INVITE {
            return Ok(());
        }
        let kind = match h.operation_id {
            client::ENROLLMENT_REQUEST => NODE_INVITE_KEY,
            client::ACCEPT_INVITE => USER_INVITE_KEY,
            client::REDEEM_RECOVERY => USER_RECOVERY_KEY,
            _ => return Err(Error::Denied),
        };
        let proof = p.proof(e, at)?;
        let c = key(self.get((kind, proof.key_id))?)?;
        require(c.parent_id() == id && c.target_user_id() == target)?;
        self.copy_issuer(&c, at)?;
        signature(p, e, &proof, c.public_key(), None)
    }
}
