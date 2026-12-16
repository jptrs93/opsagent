//! Visible link counters, bindings and session transitions. Possession,
//! expiry at the time of use and permission checks are separate.
use super::*;

pub(super) fn change(
    event: &CoreEvent,
    v: &Value,
    old: Option<&Value>,
    hidden_changed: bool,
) -> Result<()> {
    let op = event.header.operation_id;
    if hidden_changed && !matches!(v, Value::User(_)) {
        return Err(Error::Invalid("hidden link or session fields changed"));
    }
    match (v, old) {
        (Value::NodeInvite(n), None) => new_invite(n.max_uses, n.uses, n.revoked_at)?,
        (Value::AgentSessionInvite(n), None) => new_invite(n.max_uses, n.uses, n.revoked_at)?,
        (Value::UserInvite(n), None) => new_invite(n.max_uses, n.uses, n.revoked_at)?,
        (Value::NodeInvite(n), Some(Value::NodeInvite(p))) => {
            if n.expires_at != p.expires_at || n.max_uses != p.max_uses {
                return Err(Error::Invalid("node invite binding changed"));
            }
            invite(op, p.max_uses, p.uses, p.revoked_at, n.uses, n.revoked_at)?;
        }
        (Value::AgentSessionInvite(n), Some(Value::AgentSessionInvite(p))) => {
            if n.expires_at != p.expires_at || n.max_uses != p.max_uses || n.user_id != p.user_id {
                return Err(Error::Invalid("agent invite binding changed"));
            }
            invite(op, p.max_uses, p.uses, p.revoked_at, n.uses, n.revoked_at)?;
        }
        (Value::UserInvite(n), Some(Value::UserInvite(p))) => {
            if n.expires_at != p.expires_at || n.max_uses != p.max_uses || n.grants != p.grants {
                return Err(Error::Invalid("user invite binding changed"));
            }
            invite(op, p.max_uses, p.uses, p.revoked_at, n.uses, n.revoked_at)?;
        }
        (Value::UserRecovery(n), prior) => {
            let valid = match prior {
                Some(Value::UserRecovery(p)) => {
                    p.expires_at == n.expires_at
                        && p.user_id == n.user_id
                        && p.revoked_at.is_none()
                        && p.redeemed_at.is_none()
                        && if op == client::REDEEM_RECOVERY {
                            event.mutations[0].header.entity_id == n.user_id
                                && n.redeemed_at.is_some()
                                && n.revoked_at.is_none()
                        } else {
                            n.revoked_at.is_some() && n.redeemed_at.is_none()
                        }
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
            // Legacy recoveries replace credentials inside User. A signed
            // recovery changes separate UserKeys and preserves the profile.
            let preserves_profile = op == client::USER_APPROVAL
                || op == client::REDEEM_RECOVERY
                    && event
                        .mutations
                        .iter()
                        .any(|m| m.header.entity_type == USER_KEY);
            if !valid || p.invite != u.invite || preserves_profile && hidden_changed {
                return Err(Error::Invalid("invalid user transition"));
            }
        }
        _ => {}
    }
    Ok(())
}

fn new_invite(max: Option<PositiveU32>, uses: u32, revoked: Option<i64>) -> Result<()> {
    if !crate::submission::valid_new_invite(max, uses, revoked) {
        return Err(Error::Invalid("invalid new invite"));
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
) -> Result<()> {
    let valid = match op {
        system::CONSUME_USER_INVITE
        | system::CONSUME_NODE_INVITE
        | system::CONSUME_AGENT_INVITE => {
            end.is_none() && uses.checked_add(1) == Some(next) && max.is_some_and(|n| next <= n.0)
        }
        _ => next == uses && end.is_some(),
    };
    if revoked.is_some() || !valid {
        return Err(Error::Invalid("invalid invite transition"));
    }
    Ok(())
}
