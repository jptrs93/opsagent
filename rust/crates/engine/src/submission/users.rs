//! User profile edits, access decisions and revocations use complete records.
use super::*;
use crate::Entity;
use crate::Form;
use crate::Rule;
use datamodel::block::EventHeader;

pub(super) fn human(header: &EventHeader) -> Result<u64> {
    if header.author_kind == AuthorKind::User && header.session.is_none() {
        Ok(header.author)
    } else {
        Err(Error::Denied)
    }
}

pub(crate) fn approval_grant(g: &EntityView, user: u64) -> bool {
    match g {
        EntityView::ClusterGrant(g) => {
            g.builtin() == ClusterGrantBuiltin::None
                && matches!(g.subjects(),ClusterGrantSubjectsView::AuthzExactUsers(v) if v.users().eq([user]))
        }
        EntityView::SpaceGrant(g) => {
            matches!(g.subjects(),SpaceGrantSubjectsView::AuthzExactUsers(v) if v.users().eq([user]))
        }
        _ => false,
    }
}

pub(crate) fn approval_transition(old: UserStatus, new: UserStatus, has_grants: bool) -> bool {
    use UserStatus::*;
    match (old, new) {
        (UnapprovedLocked, Active) => true,
        (UnapprovedLocked, Rejected) | (RecoveringLocked, Active) => !has_grants,
        _ => false,
    }
}

impl WriteContext<'_> {
    pub(super) fn user_approval(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            Change::Update {
                entity: EntityView::User(user),
                ..
            },
            grants @ ..,
        ] = op.changes.as_slice()
        else {
            return Err(Error::Rule(Rule::UserApprovalShape));
        };
        for change in grants {
            let Change::Create(g) = change else {
                return Err(Error::Rule(Rule::UserApprovalShape));
            };
            if g.id() != 0 {
                return Err(Error::Form(Form::Header));
            }
            check_builtin(g)?;
            if !approval_grant(g, user.unredacted().id()) {
                return Err(Error::Rule(Rule::UserApprovalChangesMore));
            }
        }
        human(&op.header)?;
        authorize(self, &op)?;
        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        let has_grants = delta.items.len() > 1;
        let item = &delta.items[0];
        let (Some(EntityView::User(old)), Some(EntityView::User(new))) =
            (&item.before, &item.value)
        else {
            unreachable!()
        };
        let (was, is) = (old.unredacted(), new.unredacted());
        if !approval_transition(was.status(), is.status(), has_grants) {
            return Err(Error::Rule(Rule::UserApprovalChangesMore));
        }
        if old.redacted() != new.redacted() || was.invite() != is.invite() {
            return Err(Error::Rule(Rule::UserApprovalChangesMore));
        }
        // The approver owns this entire event, including the chosen grants.
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
    }

    pub(crate) fn check_rename(
        &self,
        header: &EventHeader,
        old: &UserProfileView,
        new: &UserProfileView,
    ) -> Result<()> {
        if human(header)? != old.unredacted().user_id()
            || self
                .view()
                .require_view::<User>(old.unredacted().user_id())?
                .unredacted()
                .status()
                != UserStatus::Active
            || new.unredacted() != old.unredacted()
            || new.redacted().email() != old.redacted().email()
        {
            return Err(Error::Denied);
        }
        if !new
            .redacted()
            .name()
            .is_some_and(|name| !name.is_empty() && name.trim() == name)
        {
            return Err(Error::Invalid("expected a non-empty, trimmed name"));
        }
        if new.redacted().name() == old.redacted().name() {
            return Err(Error::Rule(Rule::Unchanged));
        }
        Ok(())
    }

    pub(crate) fn revoke(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Change::Update { .. }] = op.changes.as_slice() else {
            return Err(Error::Denied);
        };
        authorize(self, &op)?;
        let delta = self.prepare_changes(op.changes)?;
        self.check_revocation(&op.header, &delta)?;
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
    }

    /// Check the whole record, including private fields. The expected
    /// successor is used for comparison only. The proposal is stored as sent.
    pub(crate) fn check_revocation(
        &self,
        h: &EventHeader,
        delta: &crate::delta::Delta,
    ) -> Result<()> {
        use datamodel::{
            block::MutationKind,
            entities::reported::{AgentSessionStatus, UserSessionStatus},
        };
        let [item] = delta.items.as_slice() else {
            return Err(Error::Denied);
        };
        if item.header.kind != MutationKind::Update {
            return Err(Error::Denied);
        }
        let mut expected = match &item.before {
            Some(old) => old.to_entity(),
            None => self
                .current_entity(item.header.entity_type, item.header.entity_id)?
                .ok_or(Error::Denied)?,
        };
        match (h.operation_id, &mut expected) {
            (REVOKE_USER_KEY, Entity::UserKey(k))
                if k.user_id == human(h)? && k.status == UserKeyStatus::Active =>
            {
                self.check_signer_after_revocation(k)?;
                k.status = UserKeyStatus::Revoked;
            }
            (REVOKE_LINK, Entity::UserInvite(s))
                if s.unredacted.status == UserInviteStatus::Active =>
            {
                human(h)?;
                s.unredacted.status = UserInviteStatus::Revoked;
            }
            (REVOKE_LINK, Entity::UserRecovery(s)) if s.status == UserRecoveryStatus::Active => {
                human(h)?;
                s.status = UserRecoveryStatus::Revoked;
            }
            (REVOKE_LINK, Entity::NodeInvite(s))
                if s.unredacted.status == NodeInviteStatus::Active =>
            {
                human(h)?;
                s.unredacted.status = NodeInviteStatus::Revoked;
            }
            (REVOKE_LINK, Entity::AgentSessionInvite(s))
                if s.unredacted.status == AgentSessionInviteStatus::Active
                    && s.unredacted.user_id == human(h)? =>
            {
                s.unredacted.status = AgentSessionInviteStatus::Revoked;
            }
            (REVOKE_SESSION, Entity::UserSession(s))
                if h.author_kind == AuthorKind::User
                    && h.author == s.unredacted.user_id
                    && s.unredacted.status == UserSessionStatus::Active =>
            {
                s.unredacted.status = UserSessionStatus::Revoked;
            }
            (REVOKE_AGENT_SESSION, Entity::AgentSession(s))
                if matches!(h.author_kind, AuthorKind::User | AuthorKind::Agent)
                    && h.author == s.unredacted.user_id =>
            {
                use AgentSessionStatus::*;
                let agent = h.author_kind == AuthorKind::Agent
                    || matches!(
                        h.session,
                        Some(datamodel::block::EventHeaderSession::AgentSessionId(_))
                    );
                if agent && s.unredacted.status != Active {
                    return Err(Error::Denied);
                }
                s.unredacted.status = match s.unredacted.status {
                    Pending => Rejected,
                    Approved | Active => Revoked,
                    _ => return Err(Error::Denied),
                };
            }
            _ => return Err(Error::Denied),
        }
        if !item
            .value
            .as_ref()
            .is_some_and(|v| v.as_bytes() == expected.encoded())
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
}
