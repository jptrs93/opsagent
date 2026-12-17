//! The link holder states one create. Only the primary writes the use count.
use super::*;
use crate::Rule;
use crate::{hold, law};
use datamodel::block::EventHeader;
use datamodel::entities::reported::AgentSessionStatus;

pub(crate) fn valid_new_invite(max: Option<PositiveU32>, uses: u32, revoked: Option<i64>) -> bool {
    uses == 0 && revoked.is_none() && matches!(max, Some(PositiveU32(1..=1000)))
}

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
    closed: Error,
) -> Result<()> {
    if revoked.is_some() || expires.is_some_and(|t| at >= t) || max.is_some_and(|n| uses >= n.0) {
        return Err(closed);
    }
    Ok(())
}

impl WriteContext<'_> {
    pub(super) fn validate_create(&self, header: &EventHeader, entity: &Entity) -> Result<()> {
        let keyed = self
            .view()
            .referring_to(USER, header.author)
            .any(|(ty, _)| ty == USER_KEY);
        let trusted = self
            .view()
            .latest::<ControlRecord>(self.epoch)?
            .is_some_and(|c| c.statement.policy.write_trust == WriteTrust::TrustedPrimary);
        let form = |key: &str| {
            if key.is_empty() {
                keyed
            } else {
                (!keyed || trusted) && link_key(key)
            }
        };
        let (key, label, uses, max, revoked) = match entity {
            Entity::UserInvite(i) => {
                users::human(header)?;
                if i.unredacted.expires_at <= self.now {
                    return Err(Error::Invalid("invalid user invite expiry"));
                }
                (
                    &i.redacted.link_key,
                    &i.redacted.label,
                    i.unredacted.uses,
                    i.unredacted.max_uses,
                    i.unredacted.revoked_at,
                )
            }
            Entity::NodeInvite(i) => (
                &i.redacted.link_key,
                &i.redacted.label,
                i.unredacted.uses,
                i.unredacted.max_uses,
                i.unredacted.revoked_at,
            ),
            Entity::AgentSessionInvite(i) => {
                if users::human(header)? != i.unredacted.user_id {
                    return Err(Error::Denied);
                }
                let lifetime = i.unredacted.expires_at.saturating_sub(self.now);
                if !(1..=366 * 86_400_000).contains(&lifetime) {
                    return Err(Error::Rule(Rule::AgentSessionInviteForm));
                }
                (
                    &i.redacted.link_key,
                    &i.redacted.label,
                    i.unredacted.uses,
                    i.unredacted.max_uses,
                    i.unredacted.revoked_at,
                )
            }
            Entity::UserRecovery(r) => {
                users::human(header)?;
                if !form(&r.redacted.link_key)
                    || r.unredacted.revoked_at.is_some()
                    || r.unredacted.redeemed_at.is_some()
                    || r.unredacted.expires_at <= self.now
                {
                    return Err(Error::Invalid("invalid recovery link"));
                }
                if !self.view().laws().access.approved(r.unredacted.user_id) {
                    return Err(Error::Invalid("recovery requires an approved user"));
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let valid_key = if matches!(entity, Entity::UserInvite(_) | Entity::NodeInvite(_)) {
            form(key)
        } else {
            link_key(key)
        };
        if let Some(label) = label {
            hold(!label.0.is_empty(), &law::LABEL_NOT_EMPTY)?;
            hold(label.0.trim() == label.0, &law::LABEL_TRIMMED)?;
        }
        if !valid_key || !valid_new_invite(max, uses, revoked) {
            return Err(match entity {
                Entity::NodeInvite(_) => Error::Rule(Rule::NodeInviteForm),
                Entity::AgentSessionInvite(_) => Error::Rule(Rule::AgentSessionInviteForm),
                _ => Error::Invalid("invalid new invite"),
            });
        }
        Ok(())
    }

    pub(super) fn accept_user_invite(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Mutation::Create(Entity::User(user)), keys @ ..] = op.changes.as_slice() else {
            return Err(Error::Invalid("expected one invited user"));
        };
        if !keys
            .iter()
            .all(|m| matches!(m, Mutation::Create(Entity::UserKey(k)) if k.id == 0))
        {
            return Err(Error::Invalid("expected the keys of the invited user"));
        }
        if user.unredacted.id != 0
            || user.unredacted.status != UserStatus::UnapprovedLocked
            || user
                .redacted
                .name
                .as_ref()
                .is_none_or(|n| n.0.is_empty() || n.0.trim() != n.0)
        {
            return Err(Error::Invalid("invalid invited user"));
        }
        let id = invite_author(&op.header, AuthorKind::UserInvite, user.unredacted.invite)?;
        authorize(self, &op)?;
        let link = self.view().require::<UserInvite>(id)?;
        check_open(
            link.unredacted.uses,
            link.unredacted.max_uses,
            link.unredacted.revoked_at,
            Some(link.unredacted.expires_at),
            self.now,
            Error::Invalid("invite closed"),
        )?;

        self.assign_ids(&mut op.changes)?;
        let Mutation::Create(user) = &op.changes[0] else {
            unreachable!()
        };
        let user = user.id();
        for change in &mut op.changes[1..] {
            let Mutation::Create(Entity::UserKey(key)) = change else {
                unreachable!()
            };
            key.user_id = user;
        }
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
            return Err(Error::Rule(Rule::NodeEnrollmentShape));
        };
        let id = invite_author(&op.header, AuthorKind::NodeInvite, node.unredacted.invite)?;
        validation::validate_enrollment(node)?;
        authorize(self, &op)?;
        let link = self.view().require::<NodeInvite>(id)?;
        if link.redacted.link_key.is_empty() {
            let public = node
                .unredacted
                .signing_public_key
                .0
                .as_slice()
                .try_into()
                .map_err(|_| Error::Denied)?;
            if !crate::verifier::proof::valid_public(public) {
                return Err(Error::Denied);
            }
            self.verify_node_invite(&op)?;
        } else if op.signature.is_some() {
            return Err(Error::Denied);
        }
        check_open(
            link.unredacted.uses,
            link.unredacted.max_uses,
            link.unredacted.revoked_at,
            link.unredacted.expires_at,
            self.now,
            Error::Rule(Rule::NodeEnrollmentInviteClosed),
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
            return Err(Error::Rule(Rule::AgentSessionRequestShape));
        };
        if session.unredacted.id != 0
            || session.unredacted.session_id.0.is_empty()
            || session.unredacted.status != AgentSessionStatus::Pending
            || session
                .redacted
                .approval_code
                .as_ref()
                .is_none_or(|v| v.0.is_empty())
            || session.unredacted.approved_at.is_some()
            || session.unredacted.token.is_some()
        {
            return Err(Error::Rule(Rule::AgentSessionRequestForm));
        }
        let id = invite_author(
            &op.header,
            AuthorKind::AgentSessionInvite,
            session.unredacted.invite,
        )?;
        authorize(self, &op)?;
        let link = self.view().require::<AgentSessionInvite>(id)?;
        if link.unredacted.user_id != session.unredacted.user_id {
            return Err(Error::Denied);
        }
        check_open(
            link.unredacted.uses,
            link.unredacted.max_uses,
            link.unredacted.revoked_at,
            Some(link.unredacted.expires_at),
            self.now,
            Error::Rule(Rule::AgentSessionRequestInviteClosed),
        )?;
        self.check_pending_requests(session.unredacted.user_id)?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.agent_invite_used(link)?;
        Ok(accepted)
    }
}
