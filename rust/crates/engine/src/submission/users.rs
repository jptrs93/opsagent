//! Authored decisions. A viewer never supplies the credentials held by the engine.
use super::*;
use crate::Form;
use crate::Rule;
use crate::{hold, law};
use datamodel::block::{EventHeader, EventHeaderSession};
use datamodel::entities::reported::*;

pub(super) fn human(header: &EventHeader) -> Result<u64> {
    if header.author_kind == AuthorKind::User
        && matches!(header.session, Some(EventHeaderSession::UserSessionId(_)))
    {
        Ok(header.author)
    } else {
        Err(Error::Denied)
    }
}

fn viewed_user(user: &User) -> bool {
    user.redacted.web_authn_id.is_empty() && user.redacted.password_hash.is_none()
}

fn carry_credentials(old: &User, new: &mut User) {
    new.redacted
        .web_authn_id
        .clone_from(&old.redacted.web_authn_id);
    new.redacted
        .password_hash
        .clone_from(&old.redacted.password_hash);
}

pub(crate) fn approval_grant(g: &AuthzGrant, user: u64) -> bool {
    g.builtin == AuthzGrantBuiltin::None
        && matches!(&g.users, AuthzGrantUsers::AuthzExactUsers(users) if users.users == [user])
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
            Mutation::Update {
                entity: Entity::User(user),
                ..
            },
            grants @ ..,
        ] = op.changes.as_slice()
        else {
            return Err(Error::Rule(Rule::UserApprovalShape));
        };
        if !viewed_user(user) {
            return Err(Error::Rule(Rule::UserApprovalShape));
        }
        for change in grants {
            let Mutation::Create(Entity::AuthzGrant(g)) = change else {
                return Err(Error::Rule(Rule::UserApprovalShape));
            };
            if g.id != 0 {
                return Err(Error::Form(Form::Header));
            }
            hold(
                g.builtin == AuthzGrantBuiltin::None,
                &law::AUTHZ_GRANT_BUILTIN_RESERVED,
            )?;
            if !approval_grant(g, user.unredacted.id) {
                return Err(Error::Rule(Rule::UserApprovalChangesMore));
            }
        }
        human(&op.header)?;
        authorize(self, &op)?;
        self.assign_ids(&mut op.changes)?;
        let mut delta = self.prepare_changes(op.changes)?;
        let has_grants = delta.items.len() > 1;
        let item = &mut delta.items[0];
        let (Some(Entity::User(old)), Some(Entity::User(new))) = (&item.before, &mut item.value)
        else {
            unreachable!()
        };
        if !approval_transition(old.unredacted.status, new.unredacted.status, has_grants) {
            return Err(Error::Rule(Rule::UserApprovalChangesMore));
        }
        if old.redacted.name != new.redacted.name
            || old.redacted.email != new.redacted.email
            || old.unredacted.invite != new.unredacted.invite
        {
            return Err(Error::Rule(Rule::UserApprovalChangesMore));
        }
        carry_credentials(old, new);
        // The approver owns this entire event, including the chosen grants.
        self.apply(op.header, op.signature, delta)
    }

    pub(super) fn viewed_updates(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        for change in &op.changes {
            let Mutation::Update { entity, .. } = change else {
                return Err(Error::Rule(Rule::ViewedUpdatesShape));
            };
            let valid = match entity {
                Entity::User(u) => {
                    if !u
                        .redacted
                        .name
                        .as_ref()
                        .is_some_and(|n| !n.0.is_empty() && n.0.trim() == n.0)
                    {
                        return Err(Error::Rule(Rule::ViewedUpdateForm));
                    }
                    viewed_user(u)
                }
                Entity::UserInvite(_)
                | Entity::NodeInvite(_)
                | Entity::AgentSessionInvite(_)
                | Entity::UserRecovery(_) => true,
                Entity::UserSession(s) => s.redacted.token_hash.is_none(),
                Entity::AgentSession(s) => {
                    !s.redacted.token.as_ref().is_some_and(|t| t.hash.is_some())
                }
                _ => false,
            };
            if !valid {
                return Err(Error::Rule(Rule::ViewedUpdatesShape));
            }
        }
        distinct(&op.changes)?;
        authorize(self, &op)?;
        let mut delta = self.prepare_changes(op.changes)?;
        for item in &mut delta.items {
            // Build the only permitted result from the predecessor and compare
            // it with what the author supplied, including all visible fields.
            let old = item.before.as_ref().unwrap();
            let new = item.value.as_mut().unwrap();
            let mut expected = old.clone();
            match (&mut expected, &mut *new) {
                (Entity::User(u), Entity::User(v)) => {
                    if human(&op.header)? != u.unredacted.id
                        || u.unredacted.status == UserStatus::Rejected
                    {
                        return Err(Error::Denied);
                    }
                    u.redacted.name.clone_from(&v.redacted.name);
                    carry_credentials(u, v);
                }
                (Entity::UserInvite(u), Entity::UserInvite(v)) => {
                    human(&op.header)?;
                    carry_link_key(&u.redacted.link_key, &mut v.redacted.link_key);
                    revoke(&mut u.unredacted.revoked_at, v.unredacted.revoked_at)?;
                }
                (Entity::UserRecovery(u), Entity::UserRecovery(v)) => {
                    human(&op.header)?;
                    if u.unredacted.redeemed_at.is_some() {
                        return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
                    }
                    carry_link_key(&u.redacted.link_key, &mut v.redacted.link_key);
                    revoke(&mut u.unredacted.revoked_at, v.unredacted.revoked_at)?;
                }
                (Entity::NodeInvite(u), Entity::NodeInvite(v)) => {
                    carry_link_key(&u.redacted.link_key, &mut v.redacted.link_key);
                    revoke(&mut u.unredacted.revoked_at, v.unredacted.revoked_at)?;
                }
                (Entity::AgentSessionInvite(u), Entity::AgentSessionInvite(v)) => {
                    if human(&op.header)? != u.unredacted.user_id {
                        return Err(Error::Denied);
                    }
                    carry_link_key(&u.redacted.link_key, &mut v.redacted.link_key);
                    revoke(&mut u.unredacted.revoked_at, v.unredacted.revoked_at)?;
                }
                (Entity::UserSession(u), Entity::UserSession(v)) => {
                    if human(&op.header)? != u.unredacted.user_id
                        || !self
                            .active_signers(u.unredacted.user_id, u.unredacted.id)?
                            .is_empty()
                    {
                        return Err(Error::Denied);
                    }
                    v.redacted.token_hash.clone_from(&u.redacted.token_hash);
                    revoke(&mut u.unredacted.revoked_at, v.unredacted.revoked_at)?;
                }
                (Entity::AgentSession(u), Entity::AgentSession(v)) => {
                    self.agent_decision(&op.header, u, v)?;
                }
                _ => unreachable!(),
            }
            if expected != *new {
                return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
            }
        }
        self.apply(op.header, op.signature, delta)
    }

    fn agent_decision(
        &self,
        header: &EventHeader,
        expected: &mut AgentSession,
        new: &mut AgentSession,
    ) -> Result<()> {
        use AgentSessionStatus::*;
        let self_revoke = header.author_kind == AuthorKind::User
            && header.session == Some(EventHeaderSession::AgentSessionId(expected.unredacted.id))
            && new.unredacted.status == Revoked;
        if header.author != expected.unredacted.user_id || (!self_revoke && human(header).is_err())
        {
            return Err(Error::Denied);
        }
        match (expected.unredacted.status, new.unredacted.status) {
            (Pending, Approved) if new.unredacted.approved_at.is_some() => {
                if expected.unredacted.requested_signing_key.is_some() {
                    return Err(Error::Denied);
                }
                if self.request_expired(expected.unredacted.id)? {
                    return Err(Error::Rule(Rule::AgentSessionRequestExpired));
                }
                expected.unredacted.approved_at = new.unredacted.approved_at;
            }
            (Pending, Rejected) => {}
            (Approved, Revoked)
                if !self.live_agent_key(expected.unredacted.user_id, expected.unredacted.id)? => {}
            _ => return Err(Error::Rule(Rule::ViewedUpdateChangesMore)),
        }
        expected.unredacted.status = new.unredacted.status;
        if let (Some(old), Some(token)) = (&expected.redacted.token, &mut new.redacted.token) {
            token.hash.clone_from(&old.hash);
        }
        Ok(())
    }
}

// A viewed link omits its key. Leave a supplied key in place for the
// comparison against the predecessor, so changing it is still rejected.
fn carry_link_key(held: &str, proposed: &mut String) {
    if proposed.is_empty() {
        proposed.push_str(held);
    }
}

fn revoke(held: &mut Option<i64>, proposed: Option<i64>) -> Result<()> {
    if held.is_some() || proposed.is_none() {
        return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
    }
    *held = proposed;
    Ok(())
}
