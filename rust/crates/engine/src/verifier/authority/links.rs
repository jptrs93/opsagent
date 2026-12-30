//! The issuer registers an immutable copy key independently of redemption.
//! Both events require current authority and a live parent.
use super::*;
use datamodel::authority::CopyKey;

fn key(v: &CoreView) -> Result<CopyKey> {
    Ok(match v {
        CoreView::Whole(EntityView::NodeInviteKey(k)) => CopyKey::Node(k.to_owned_record()?),
        CoreView::Whole(EntityView::AgentSessionInviteKey(k)) => {
            CopyKey::Agent(k.to_owned_record()?)
        }
        CoreView::Whole(EntityView::UserInviteKey(k)) => CopyKey::Invite(k.to_owned_record()?),
        CoreView::Whole(EntityView::UserRecoveryKey(k)) => CopyKey::Recovery(k.to_owned_record()?),
        _ => return Err(Error::Denied),
    })
}

pub(super) fn consume(op: u32) -> Option<u32> {
    match op {
        client::ACCEPT_INVITE => Some(system::CONSUME_USER_INVITE),
        client::ENROLLMENT_REQUEST => Some(system::CONSUME_NODE_INVITE),
        _ => None,
    }
}

fn node_invite_open(v: &visible::NodeInviteView<&[u8]>, at: i64) -> bool {
    v.status() == NodeInviteStatus::Active
        && v.expires_at().is_none_or(|t| t > at)
        && v.max_uses().is_none_or(|max| v.uses() < max.0)
}

fn user_invite_open(v: &visible::UserInviteView<&[u8]>, at: i64) -> bool {
    v.status() == UserInviteStatus::Active
        && v.expires_at() > at
        && v.max_uses().is_none_or(|max| v.uses() < max.0)
}

impl CoreVerifier {
    fn copy_rights(&self, key: &CopyKey, issuer: u64) -> Result<()> {
        if let CopyKey::Agent(k) = key {
            let v = self.get::<AgentSessionInvite>(k.invite_id)?;
            return require(v.user_id() == issuer);
        }
        let rights = self.permissions(Subject::User(issuer), false)?;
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
        let c = key(&value(&event.mutations[0])?.ok_or(Error::Malformed)?)?;
        require(valid_public(c.public_key()))?;
        let issuer = self.signer(c.issuer_id(), at)?;
        let proof = p.proof(event, at)?;
        let h = &event.header;
        require(
            h.author_kind == Kind::User
                && h.session.is_none()
                && h.author == issuer.user_id()
                && proof.key_id == issuer.id(),
        )?;
        self.copy_rights(&c, issuer.user_id())?;
        signature(p, event, &proof, &issuer.public_key(), None)?;
        match c {
            CopyKey::Agent(k) => require(crate::submission::agent_invite_open(
                self.get::<AgentSessionInvite>(k.invite_id)?,
                at,
            )),
            CopyKey::Node(k) => {
                require(node_invite_open(&self.get::<NodeInvite>(k.invite_id)?, at))
            }
            CopyKey::Invite(k) => {
                require(user_invite_open(&self.get::<UserInvite>(k.invite_id)?, at))
            }
            CopyKey::Recovery(k) => {
                let r = self.get::<UserRecovery>(k.recovery_id)?;
                require(
                    r.user_id() == k.target_user_id
                        && r.status() == UserRecoveryStatus::Active
                        && r.expires_at() > at
                        && self.get::<User>(r.user_id())?.status() == UserStatus::Active,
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
                let u = stated::<User>(first)?;
                let r = self.get::<UserRecovery>(id)?;
                target = r.user_id();
                require(
                    u.id() == target
                        && e.mutations[1].header.entity_id == id
                        && r.status() == UserRecoveryStatus::Active
                        && r.expires_at() > at
                        && u.status() == UserStatus::RecoveringLocked
                        && self.get::<User>(target)?.status() == UserStatus::Active,
                )?;
                self.replace_keys(target, &e.mutations[2..], true)?;
            }
            (client::ACCEPT_INVITE, Kind::UserInvite) => {
                let u = stated::<User>(first)?;
                require(
                    user_invite_open(&self.get::<UserInvite>(id)?, at)
                        && u.invite() == Some(id)
                        && u.status() == UserStatus::UnapprovedLocked,
                )?;
                self.replace_keys(u.id(), &e.mutations[2..], false)?;
            }
            (client::ENROLLMENT_REQUEST, Kind::NodeInvite) => {
                let n = stated::<Node>(first)?;
                require(
                    node_invite_open(&self.get::<NodeInvite>(id)?, at)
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
        let c = key(self.live((kind, proof.key_id))?)?;
        require(c.parent_id() == id && c.target_user_id() == target)?;
        // Only registration requires the temporary key itself to be live.
        let issuer = self.get::<UserSigningKey>(c.issuer_id())?;
        self.credential(issuer.user_key_id(), issuer.user_id())?;
        self.copy_rights(&c, issuer.user_id())?;
        signature(p, write, &proof, c.public_key(), None)
    }
}
