//! Visible link counters, bindings and session transitions. Possession,
//! expiry at the time of use and permission checks are separate.
use super::*;
use crate::{Rule, hold, law};
use datamodel::{
    entities::reported::{AgentSessionStatus, UserSessionStatus},
    laws::Law,
    views::unredacted::{AgentSessionView, UserSessionView},
};

impl CoreVerifier {
    // Recovery must revoke all open agent invites in ID order. If no invites
    // remain, an entirely reported cleanup is invisible on this stream.
    pub(super) fn check_recovery_cleanup(&self, frame: &CoreStreamFrame, i: usize) -> Result<()> {
        let e = &frame.events[i];
        if e.header.operation_id == system::END_SESSIONS {
            let prev = &frame.events[i.checked_sub(1).ok_or(Error::Denied)?];
            proof::require(
                matches!(
                    prev.header.operation_id,
                    client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN
                ) && prev.write_seq.checked_add(1) == Some(e.write_seq)
                    && e.signature.is_none()
                    && e.header.author_time == frame.time
                    && e.header.nonce.is_none(),
            )?;
            return check_reported_cleanup(e, authority::recovery_user(prev)?);
        }
        let user = authority::recovery_user(e)?;
        proof::require(
            e.signature.is_some() && e.mutations.iter().all(|m| !reported(m.header.entity_type)),
        )?;
        let next = next_event(frame, i);
        let mut changes = next
            .iter()
            .filter(|w| w.header.operation_id == system::END_SESSIONS)
            .flat_map(|w| &w.mutations);
        for key in self.referring((USER, user)).filter(|k| k.0 == AGENT_INVITE) {
            let Value::AgentSessionInvite(link) = self.get(key)? else {
                return Err(Error::Malformed);
            };
            if crate::submission::agent_invite_open(
                datamodel::views::of(link.as_ref()).as_ref(),
                frame.time,
            ) {
                proof::require(changes.next().is_some_and(|m| m.header.entity_id == key.1))?;
            }
        }
        // Regular version and transition checks require each invite update
        // to change only the status to Revoked and preserve its commitments.
        proof::require(changes.next().is_none())
    }
}

// Only full replay can check completeness and preservation of the reported
// records. Check the owners and resulting statuses that are visible here.
fn check_reported_cleanup(e: &CoreEvent, user: u64) -> Result<()> {
    for m in e
        .mutations
        .iter()
        .filter(|m| reported(m.header.entity_type))
    {
        let body = || m.unredacted.as_deref().ok_or(Error::Malformed);
        proof::require(match (m.header.entity_type, m.header.kind) {
            (USER_SESSION, MutationKind::Update) => {
                let s = UserSessionView::validate(body()?)?;
                s.user_id() == user && s.status() == UserSessionStatus::Revoked
            }
            (AGENT_SESSION, MutationKind::Update) => {
                let s = AgentSessionView::validate(body()?)?;
                s.user_id() == user
                    && matches!(
                        s.status(),
                        AgentSessionStatus::Rejected | AgentSessionStatus::Revoked
                    )
            }
            _ => false,
        })?;
    }
    Ok(())
}

pub(super) fn change(
    event: &CoreEvent,
    v: &Value,
    old: Option<&Value>,
    hidden_changed: bool,
) -> Result<()> {
    let op = event.header.operation_id;
    if hidden_changed {
        match v {
            Value::UserInvite(_) => hold(false, &law::USER_INVITE_FIXED_AFTER_CREATION)?,
            Value::NodeInvite(_) => hold(false, &law::NODE_INVITE_FIXED_AFTER_CREATION)?,
            Value::AgentSessionInvite(_) => {
                hold(false, &law::AGENT_SESSION_INVITE_FIXED_AFTER_CREATION)?
            }
            _ => {}
        }
    }
    match (v, old) {
        (Value::NodeInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.status == NodeInviteStatus::Active,
            Error::Rule(Rule::NodeInviteForm),
        )?,
        (Value::AgentSessionInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.status == AgentSessionInviteStatus::Active,
            Error::Rule(Rule::AgentSessionInviteForm),
        )?,
        (Value::UserInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.status == UserInviteStatus::Active,
            Error::Invalid("invalid new invite"),
        )?,
        (Value::NodeInvite(n), Some(Value::NodeInvite(p))) => {
            if n.expires_at != p.expires_at || n.max_uses != p.max_uses {
                return Err(Error::Law(&law::NODE_INVITE_FIXED_AFTER_CREATION));
            }
            invite(
                op,
                p.max_uses,
                p.uses,
                p.status == NodeInviteStatus::Active,
                n.uses,
                n.status == NodeInviteStatus::Active,
                &law::NODE_INVITE_REVOKED_ONCE,
            )?;
        }
        (Value::AgentSessionInvite(n), Some(Value::AgentSessionInvite(p))) => {
            if n.expires_at != p.expires_at || n.max_uses != p.max_uses || n.user_id != p.user_id {
                return Err(Error::Law(&law::AGENT_SESSION_INVITE_FIXED_AFTER_CREATION));
            }
            invite(
                op,
                p.max_uses,
                p.uses,
                p.status == AgentSessionInviteStatus::Active,
                n.uses,
                n.status == AgentSessionInviteStatus::Active,
                &law::AGENT_SESSION_INVITE_REVOKED_ONCE,
            )?;
        }
        (Value::UserInvite(n), Some(Value::UserInvite(p))) => {
            hold(
                n.expires_at == p.expires_at && n.max_uses == p.max_uses,
                &law::USER_INVITE_FIXED_AFTER_CREATION,
            )?;
            if n.grants != p.grants {
                return Err(Error::Invalid("user invite grants changed"));
            }
            invite(
                op,
                p.max_uses,
                p.uses,
                p.status == UserInviteStatus::Active,
                n.uses,
                n.status == UserInviteStatus::Active,
                &law::USER_INVITE_REVOKED_ONCE,
            )?;
        }
        (Value::Whole(Entity::UserRecovery(n)), prior) => {
            let valid = match prior {
                Some(Value::Whole(Entity::UserRecovery(p))) => {
                    hold(
                        p.expires_at == n.expires_at && p.user_id == n.user_id,
                        &law::USER_RECOVERY_FIXED_AFTER_CREATION,
                    )?;
                    hold(
                        p.status != UserRecoveryStatus::Revoked,
                        &law::USER_RECOVERY_REVOKED_ONCE,
                    )?;
                    hold(
                        p.status != UserRecoveryStatus::Redeemed,
                        &law::USER_RECOVERY_REDEEMED_ONCE,
                    )?;
                    if op != client::REDEEM_RECOVERY {
                        if n.status != UserRecoveryStatus::Revoked {
                            return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
                        }
                        return Ok(());
                    }
                    let first = &event.mutations[0].header;
                    (first.entity_type == USER_RECOVERY || first.entity_id == n.user_id)
                        && n.status == UserRecoveryStatus::Redeemed
                }
                _ => n.status == UserRecoveryStatus::Active,
            };
            if !valid {
                return Err(Error::Invalid("invalid recovery link transition"));
            }
        }
        (Value::User(u), None) if op == client::ACCEPT_INVITE => {
            if u.invite != Some(event.header.author) || u.status != UserStatus::UnapprovedLocked {
                return Err(Error::Invalid("invalid invited user"));
            }
        }
        (Value::User(u), Some(Value::User(p))) => {
            use UserStatus::*;
            let valid = match op {
                client::USER_APPROVAL => crate::submission::approval_transition(
                    p.status,
                    u.status,
                    event.mutations.len() > 1,
                ),
                client::RECOVER_ROOT_ADMIN => u.status == Active,
                client::REDEEM_RECOVERY => u.status == RecoveringLocked,
                _ => p.status == u.status,
            };
            if op == client::ENTITY_WRITES {
                let h = &event.header;
                if h.author_kind != datamodel::block::AuthorKind::User
                    || h.session.is_some()
                    || h.author != u.id
                    || p.status != Active
                {
                    return Err(Error::Denied);
                }
            }
            let preserves_profile = matches!(op, client::USER_APPROVAL | client::REDEEM_RECOVERY)
                || (op == client::RECOVER_ROOT_ADMIN && event.signature.is_some());
            hold(p.invite == u.invite, &law::USER_FIXED_AFTER_CREATION)?;
            if !valid || preserves_profile && hidden_changed {
                return Err(match op {
                    client::USER_APPROVAL => Error::Rule(Rule::UserApprovalChangesMore),
                    client::VIEWED_UPDATES => Error::Rule(Rule::ViewedUpdateChangesMore),
                    _ => Error::Invalid("invalid user transition"),
                });
            }
        }
        _ => {}
    }
    Ok(())
}

fn new_invite(max: Option<PositiveU32>, uses: u32, active: bool, form: Error) -> Result<()> {
    if !crate::submission::valid_new_invite(max, uses, active) {
        return Err(form);
    }
    Ok(())
}

fn invite(
    op: u32,
    max: Option<PositiveU32>,
    uses: u32,
    active: bool,
    next: u32,
    next_active: bool,
    revoked_once: &'static Law,
) -> Result<()> {
    hold(active, revoked_once)?;
    match op {
        system::CONSUME_USER_INVITE
        | system::CONSUME_NODE_INVITE
        | system::CONSUME_AGENT_INVITE => {
            if !next_active
                || uses.checked_add(1) != Some(next)
                || !max.is_some_and(|n| next <= n.0)
            {
                return Err(Error::Chain("invalid use of an invite"));
            }
        }
        _ if next != uses || next_active => {
            return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
        }
        _ => {}
    }
    Ok(())
}
