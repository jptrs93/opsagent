//! Visible link counters, bindings and session transitions. Possession,
//! expiry at the time of use and permission checks are separate.
use super::*;
use crate::{Rule, hold, law};
use datamodel::laws::Law;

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
            Value::UserRecovery(_) => hold(false, &law::USER_RECOVERY_FIXED_AFTER_CREATION)?,
            _ => {}
        }
    }
    match (v, old) {
        (Value::NodeInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.revoked_at,
            Error::Rule(Rule::NodeInviteForm),
        )?,
        (Value::AgentSessionInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.revoked_at,
            Error::Rule(Rule::AgentSessionInviteForm),
        )?,
        (Value::UserInvite(n), None) => new_invite(
            n.max_uses,
            n.uses,
            n.revoked_at,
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
                p.revoked_at,
                n.uses,
                n.revoked_at,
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
                p.revoked_at,
                n.uses,
                n.revoked_at,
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
                p.revoked_at,
                n.uses,
                n.revoked_at,
                &law::USER_INVITE_REVOKED_ONCE,
            )?;
        }
        (Value::UserRecovery(n), prior) => {
            let valid = match prior {
                Some(Value::UserRecovery(p)) => {
                    hold(
                        p.expires_at == n.expires_at && p.user_id == n.user_id,
                        &law::USER_RECOVERY_FIXED_AFTER_CREATION,
                    )?;
                    hold(p.revoked_at.is_none(), &law::USER_RECOVERY_REVOKED_ONCE)?;
                    hold(p.redeemed_at.is_none(), &law::USER_RECOVERY_REDEEMED_ONCE)?;
                    if op != client::REDEEM_RECOVERY {
                        if n.revoked_at.is_none() || n.redeemed_at.is_some() {
                            return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
                        }
                        return Ok(());
                    }
                    event.mutations[0].header.entity_id == n.user_id
                        && n.redeemed_at.is_some()
                        && n.revoked_at.is_none()
                }
                _ => n.revoked_at.is_none() && n.redeemed_at.is_none(),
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
            // A recovery the primary writes sets a password. A signed
            // recovery replaces the keys and preserves the profile.
            let preserves_profile = op == client::USER_APPROVAL
                || op == client::REDEEM_RECOVERY && event.signature.is_some();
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

fn new_invite(
    max: Option<PositiveU32>,
    uses: u32,
    revoked: Option<i64>,
    form: Error,
) -> Result<()> {
    if !crate::submission::valid_new_invite(max, uses, revoked) {
        return Err(form);
    }
    Ok(())
}

fn invite(
    op: u32,
    max: Option<PositiveU32>,
    uses: u32,
    revoked: Option<i64>,
    next: u32,
    end: Option<i64>,
    revoked_once: &'static Law,
) -> Result<()> {
    hold(revoked.is_none(), revoked_once)?;
    match op {
        system::CONSUME_USER_INVITE
        | system::CONSUME_NODE_INVITE
        | system::CONSUME_AGENT_INVITE => {
            if end.is_some()
                || uses.checked_add(1) != Some(next)
                || !max.is_some_and(|n| next <= n.0)
            {
                return Err(Error::Chain("invalid use of an invite"));
            }
        }
        _ if next != uses || end.is_none() => {
            return Err(Error::Rule(Rule::ViewedUpdateChangesMore));
        }
        _ => {}
    }
    Ok(())
}
