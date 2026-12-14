//! The link holder states one create. Only the primary writes the use count.
use super::*;
use datamodel::block::EventHeader;

fn link_key(key: &str) -> bool {
    (32..=128).contains(&key.len())
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn invite_author(header: &EventHeader, kind: AuthorKind, invite: Option<u64>) -> Result<u64> {
    if header.author_kind != kind || header.session.is_some() || invite != Some(header.author) {
        return Err(Error::Denied);
    }
    Ok(header.author)
}

fn check_open(
    uses: u32,
    max: Option<PositiveU32>,
    revoked: Option<i64>,
    expires: Option<i64>,
    at: i64,
) -> Result<()> {
    if revoked.is_some() || expires.is_some_and(|t| at >= t) || max.is_some_and(|n| uses >= n.0) {
        return Err(Error::Invalid("invite closed"));
    }
    Ok(())
}

impl WriteContext<'_> {
    pub(super) fn validate_create(&self, header: &EventHeader, entity: &Entity) -> Result<()> {
        let (key, label, uses, max, revoked) = match entity {
            Entity::UserInvite(i) => {
                users::human(header)?;
                if i.expires_at <= self.now {
                    return Err(Error::Invalid("invalid user invite expiry"));
                }
                (&i.link_key, &i.label, i.uses, i.max_uses, i.revoked_at)
            }
            Entity::NodeInvite(i) => (&i.link_key, &i.label, i.uses, i.max_uses, i.revoked_at),
            Entity::AgentSessionInvite(i) => {
                if users::human(header)? != i.user_id {
                    return Err(Error::Denied);
                }
                let lifetime = i.expires_at.saturating_sub(self.now);
                if !(1..=366 * 86_400_000).contains(&lifetime) {
                    return Err(Error::Invalid("invalid agent session invite expiry"));
                }
                (&i.link_key, &i.label, i.uses, i.max_uses, i.revoked_at)
            }
            Entity::UserRecovery(r) => {
                users::human(header)?;
                if !link_key(&r.link_key)
                    || r.revoked_at.is_some()
                    || r.redeemed_at.is_some()
                    || r.expires_at <= self.now
                {
                    return Err(Error::Invalid("invalid recovery link"));
                }
                if !self.view().laws().access.approved(r.user_id) {
                    return Err(Error::Invalid("recovery requires an approved user"));
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if !link_key(key)
            || label.trim() != label
            || uses != 0
            || revoked.is_some()
            || !matches!(max, Some(PositiveU32(1..=1000)))
        {
            return Err(Error::Invalid("invalid new invite"));
        }
        Ok(())
    }

    pub(super) fn accept_user_invite(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Mutation::Create(Entity::User(user))] = op.changes.as_slice() else {
            return Err(Error::Invalid("expected one invited user"));
        };
        if user.id != 0
            || user.status != UserStatus::UnapprovedLocked
            || user
                .name
                .as_ref()
                .is_none_or(|n| n.0.is_empty() || n.0.trim() != n.0)
        {
            return Err(Error::Invalid("invalid invited user"));
        }
        let id = invite_author(&op.header, AuthorKind::UserInvite, user.invite)?;
        authorize(self, &op)?;
        let link = self.view().require::<UserInvite>(id)?;
        check_open(
            link.uses,
            link.max_uses,
            link.revoked_at,
            Some(link.expires_at),
            self.now,
        )?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.user_invite_used(link)?;
        Ok(accepted)
    }

    pub(super) fn request_enrollment(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Mutation::Create(Entity::Node(node))] = op.changes.as_slice() else {
            return Err(Error::Invalid("expected one enrollment request"));
        };
        let id = invite_author(&op.header, AuthorKind::NodeInvite, node.invite)?;
        validation::validate_enrollment(node)?;
        authorize(self, &op)?;
        let link = self.view().require::<NodeInvite>(id)?;
        check_open(
            link.uses,
            link.max_uses,
            link.revoked_at,
            link.expires_at,
            self.now,
        )?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.node_invite_used(link)?;
        Ok(accepted)
    }

    pub(super) fn request_agent_session(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Mutation::Create(Entity::AgentSession(session))] = op.changes.as_slice() else {
            return Err(Error::Invalid("expected one agent session request"));
        };
        if session.id != 0
            || session.session_id.0.is_empty()
            || session.status != AgentSessionStatus::Pending
            || session
                .approval_code
                .as_ref()
                .is_none_or(|v| v.0.is_empty())
            || session.approved_at.is_some()
            || session.token.is_some()
        {
            return Err(Error::Invalid("invalid pending session"));
        }
        let id = invite_author(&op.header, AuthorKind::AgentSessionInvite, session.invite)?;
        authorize(self, &op)?;
        let link = self.view().require::<AgentSessionInvite>(id)?;
        if link.user_id != session.user_id {
            return Err(Error::Denied);
        }
        check_open(
            link.uses,
            link.max_uses,
            link.revoked_at,
            Some(link.expires_at),
            self.now,
        )?;
        self.check_pending_requests(session.user_id)?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.agent_invite_used(link)?;
        Ok(accepted)
    }
}
