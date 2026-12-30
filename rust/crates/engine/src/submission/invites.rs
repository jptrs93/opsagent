//! The link holder states one create. Only the primary writes the use count.
use super::*;
use crate::Rule;
use crate::{hold, law};
use datamodel::block::EventHeader;
use datamodel::entities::reported::AgentSessionStatus;

pub(crate) fn valid_new_invite(max: Option<PositiveU32>, uses: u32, active: bool) -> bool {
    uses == 0 && active && matches!(max, Some(PositiveU32(1..=1000)))
}

pub(crate) fn agent_invite_open(
    link: datamodel::views::unredacted::AgentSessionInviteView<&[u8]>,
    at: i64,
) -> bool {
    link.status() == AgentSessionInviteStatus::Active
        && link.expires_at() > at
        && link.max_uses().is_none_or(|max| link.uses() < max.0)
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
    active: bool,
    expires: Option<i64>,
    at: i64,
    closed: Error,
) -> Result<()> {
    if !active || expires.is_some_and(|t| at >= t) || max.is_some_and(|n| uses >= n.0) {
        return Err(closed);
    }
    Ok(())
}

impl WriteContext<'_> {
    pub(super) fn validate_create(&self, header: &EventHeader, entity: &EntityView) -> Result<()> {
        let (label, uses, max, active) = match entity {
            EntityView::UserInvite(i) => {
                users::human(header)?;
                if i.unredacted().expires_at() <= self.now {
                    return Err(Error::Invalid("invalid user invite expiry"));
                }
                (
                    i.redacted().label(),
                    i.unredacted().uses(),
                    i.unredacted().max_uses(),
                    i.unredacted().status() == UserInviteStatus::Active,
                )
            }
            EntityView::NodeInvite(i) => (
                i.redacted().label(),
                i.unredacted().uses(),
                i.unredacted().max_uses(),
                i.unredacted().status() == NodeInviteStatus::Active,
            ),
            EntityView::AgentSessionInvite(i) => {
                if users::human(header)? != i.unredacted().user_id() {
                    return Err(Error::Denied);
                }
                let lifetime = i.unredacted().expires_at().saturating_sub(self.now);
                if !(1..=366 * 86_400_000).contains(&lifetime) {
                    return Err(Error::Rule(Rule::AgentSessionInviteForm));
                }
                (
                    i.redacted().label(),
                    i.unredacted().uses(),
                    i.unredacted().max_uses(),
                    i.unredacted().status() == AgentSessionInviteStatus::Active,
                )
            }
            EntityView::UserRecovery(r) => {
                users::human(header)?;
                if r.status() != UserRecoveryStatus::Active || r.expires_at() <= self.now {
                    return Err(Error::Invalid("invalid recovery link"));
                }
                if !self.view().laws().access.approved(r.user_id()) {
                    return Err(Error::Invalid("recovery requires an approved user"));
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if let Some(label) = label {
            hold(!label.is_empty(), &law::LABEL_NOT_EMPTY)?;
            hold(label.trim() == label, &law::LABEL_TRIMMED)?;
        }
        if !valid_new_invite(max, uses, active) {
            return Err(match entity {
                EntityView::NodeInvite(_) => Error::Rule(Rule::NodeInviteForm),
                EntityView::AgentSessionInvite(_) => Error::Rule(Rule::AgentSessionInviteForm),
                _ => Error::Invalid("invalid new invite"),
            });
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn accept_user_invite(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            Change::Create(EntityView::User(user)),
            Change::Create(EntityView::UserProfile(profile)),
            keys @ ..,
        ] = op.changes.as_slice()
        else {
            return Err(Error::Invalid("expected one invited user"));
        };
        if !keys
            .iter()
            .all(|m| matches!(m, Change::Create(EntityView::UserKey(k)) if k.id() == 0))
        {
            return Err(Error::Invalid("expected the keys of the invited user"));
        }
        if user.unredacted().id() != 0
            || user.unredacted().status() != UserStatus::UnapprovedLocked
            || profile.unredacted().user_id() != 0
            || profile
                .redacted()
                .name()
                .is_none_or(|n| n.is_empty() || n.trim() != n)
        {
            return Err(Error::Invalid("invalid invited user"));
        }
        let id = invite_author(
            &op.header,
            AuthorKind::UserInvite,
            user.unredacted().invite(),
        )?;
        authorize(self, &op)?;
        let link = self.view().require::<UserInvite>(id)?;
        check_open(
            link.unredacted.uses,
            link.unredacted.max_uses,
            link.unredacted.status == UserInviteStatus::Active,
            Some(link.unredacted.expires_at),
            self.now,
            Error::Invalid("invite closed"),
        )?;

        self.assign_ids(&mut op.changes)?;
        let Change::Create(user) = &op.changes[0] else {
            unreachable!()
        };
        let user = user.id();
        for change in &mut op.changes[2..] {
            let Change::Create(EntityView::UserKey(key)) = change else {
                unreachable!()
            };
            *key = key.with(|e| e.user_id(user))?;
        }
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        self.user_invite_used(link)?;
        Ok(accepted)
    }

    pub(super) fn request_enrollment(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Change::Create(EntityView::Node(node))] = op.changes.as_slice() else {
            return Err(Error::Rule(Rule::NodeEnrollmentShape));
        };
        let id = invite_author(
            &op.header,
            AuthorKind::NodeInvite,
            node.unredacted().invite(),
        )?;
        validation::validate_enrollment(node)?;
        authorize(self, &op)?;
        let link = self.view().require::<NodeInvite>(id)?;
        check_open(
            link.unredacted.uses,
            link.unredacted.max_uses,
            link.unredacted.status == NodeInviteStatus::Active,
            link.unredacted.expires_at,
            self.now,
            Error::Rule(Rule::NodeEnrollmentInviteClosed),
        )?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        self.node_invite_used(link)?;
        Ok(accepted)
    }

    pub(super) fn request_agent_session(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Change::Create(EntityView::AgentSession(session))] = op.changes.as_slice() else {
            return Err(Error::Rule(Rule::AgentSessionRequestShape));
        };
        if session.unredacted().id() != 0
            || session.unredacted().session_id().is_empty()
            || session.unredacted().status() != AgentSessionStatus::Pending
            || session.unredacted().signing_key_id().is_some()
            || session
                .redacted()
                .approval_code()
                .as_ref()
                .is_none_or(|v| v.is_empty())
            || session.unredacted().token().is_none()
        {
            return Err(Error::Rule(Rule::AgentSessionRequestForm));
        }
        let id = invite_author(
            &op.header,
            AuthorKind::AgentSessionInvite,
            session.unredacted().invite(),
        )?;
        authorize(self, &op)?;
        let link = self.view().require_view::<AgentSessionInvite>(id)?;
        if link.unredacted().user_id() != session.unredacted().user_id() {
            return Err(Error::Denied);
        }
        if !agent_invite_open(link.unredacted(), self.now) {
            return Err(Error::Rule(Rule::AgentSessionRequestInviteClosed));
        }
        self.check_pending_requests(session.unredacted().user_id())?;
        let public = session
            .unredacted()
            .requested_signing_key()
            .ok_or(Error::Rule(Rule::AgentSessionRequestForm))?;
        self.check_agent_request(public)?;

        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        self.agent_invite_used(link.to_owned_record()?)?;
        Ok(accepted)
    }
}
