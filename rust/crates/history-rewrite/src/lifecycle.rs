//! Format 4 stores optional timestamps where format 5 stores a status.
//! Both use varints. Only the source log version can distinguish them.
use datamodel::{
    Record,
    authority::{MAX_AGENT_LIFETIME, MAX_USER_SESSION_LIFETIME},
    block::WriteEvent,
    codec::{self, Malformed, Reader},
    entities::{
        core::UserRecoveryStatus,
        reported::{AgentSession, AgentSessionStatus, UserSession, UserSessionStatus},
    },
    operations::EntityType as T,
};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

/// A revoked session keeps the lifetime of its Active version.
#[derive(Debug, Default)]
pub(crate) struct Lifecycle {
    users: HashMap<u64, i64>,
    agents: HashMap<u64, i64>,
}

// Format 4 stored absolute expiry at the same tag as lifetime. Only
// activation starts the clock, even if revocation comes after expiry.
fn lifetime(
    sessions: &mut HashMap<u64, i64>,
    id: u64,
    active: bool,
    remaining: i64,
    limit: i64,
) -> Result<i64, &'static str> {
    if !active {
        return sessions
            .remove(&id)
            .ok_or("revoked bearer without activation");
    }
    if remaining <= 0 {
        return Err("bearer expired before activation");
    }
    let lifetime = remaining.min(limit);
    sessions.insert(id, lifetime);
    Ok(lifetime)
}

impl Lifecycle {
    pub(crate) fn rewrite(&mut self, writes: &mut [WriteEvent], time: i64) -> crate::Result<u64> {
        let mut records = 0;
        for change in writes.iter_mut().flat_map(|w| &mut w.mutations) {
            let ty = change.header.entity_type;
            let id = change.header.entity_id;
            let context = |why: &'static str| format!("entity type {ty}, id {id}: {why}");
            if ty == T::UserSigningKey as u32 || ty == T::AgentSigningKey as u32 {
                return Err(context("unexpected signing key in trusted history").into());
            }
            let Some(payload) = &mut change.body.payload else {
                continue;
            };
            let Some(updated) = convert(ty, payload).map_err(context)? else {
                continue;
            };
            *payload = updated;
            if ty == T::UserSession as u32 {
                self.user_session(id, time, payload).map_err(context)?;
            } else if ty == T::AgentSession as u32 {
                self.token(id, time, payload).map_err(context)?;
            }
            records += 1;
        }
        Ok(records)
    }

    fn user_session(
        &mut self,
        id: u64,
        time: i64,
        payload: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        let mut session = UserSession::decode(payload).map_err(|_| "invalid user session")?;
        if session.unredacted.id != id || session.encoded() != *payload {
            return Err("invalid user session record");
        }
        let row = &mut session.unredacted;
        row.lifetime = lifetime(
            &mut self.users,
            id,
            row.status == UserSessionStatus::Active,
            row.lifetime.saturating_sub(time),
            MAX_USER_SESSION_LIFETIME,
        )?;
        *payload = session.encoded();
        Ok(())
    }

    fn token(&mut self, id: u64, time: i64, payload: &mut Vec<u8>) -> Result<(), &'static str> {
        let mut session = AgentSession::decode(payload).map_err(|_| "invalid agent session")?;
        if session.unredacted.id != id || session.encoded() != *payload {
            return Err("invalid agent session record");
        }
        if session.unredacted.signing_key_id.is_some() {
            return Err("unexpected signing key reference in format 4");
        }
        let Some(token) = &mut session.unredacted.token else {
            return Ok(());
        };
        // The first version holding a token is its activation,
        // including self-creation.
        token.lifetime = lifetime(
            &mut self.agents,
            id,
            session.unredacted.status == AgentSessionStatus::Active,
            token.lifetime.saturating_sub(time),
            MAX_AGENT_LIFETIME,
        )?;
        *payload = session.encoded();
        Ok(())
    }
}

pub(super) fn convert(ty: u32, payload: &[u8]) -> Result<Option<Vec<u8>>, &'static str> {
    if ty == crate::legacy::ROOT_KEY {
        return Err(crate::legacy::NOT_WRITTEN);
    }
    let Some(kind) = T::from_tag(ty) else {
        return Ok(None);
    };
    let tag = match kind {
        T::UserKey | T::UserRecovery | T::AgentSession => 4,
        T::UserSession => 5,
        T::NodeInvite | T::UserInvite | T::AgentSessionInvite => 6,
        _ => return Ok(None),
    };
    let malformed = |_| "invalid format 4 lifecycle fields";
    let (hidden, visible) = if crate::legacy::is_split(ty) {
        let (hidden, visible) = crate::legacy::split(payload).map_err(malformed)?;
        // Format 4 user, agent and node links carried a bearer string. Discard it while
        // preserving an invite label. Recovery has no remaining private fields.
        match kind {
            T::UserRecovery => {
                let mut input = Reader::new(hidden);
                input.len_field(6).map_err(malformed)?;
                input.finish().map_err(malformed)?;
                (None, visible)
            }
            T::UserInvite | T::NodeInvite | T::AgentSessionInvite => {
                let mut input = Reader::new(hidden);
                input.len_field(2).map_err(malformed)?;
                let label = &hidden[..hidden.len() - input.len()];
                input
                    .len_field(if kind == T::NodeInvite { 7 } else { 8 })
                    .map_err(malformed)?;
                input.finish().map_err(malformed)?;
                (Some(label), visible)
            }
            _ => (Some(hidden), visible),
        }
    } else {
        (None, payload)
    };
    let mut input = Reader::new(visible);
    while input
        .next_tag()
        .map_err(malformed)?
        .is_some_and(|n| n < tag)
    {
        match input.varint().map_err(malformed)? & 7 {
            0 => {
                input.varint().map_err(malformed)?;
            }
            2 => {
                input.len_prefixed().map_err(malformed)?;
            }
            _ => return Err("invalid field before lifecycle state"),
        }
    }
    let mut updated = visible[..visible.len() - input.len()].to_vec();
    let first = input.varint_field(tag).map_err(malformed)?;
    let status = match kind {
        T::AgentSession => agent_session(first, &mut input).map_err(malformed)?,
        T::UserRecovery => match (first, input.varint_field(5).map_err(malformed)?) {
            (None, None) => UserRecoveryStatus::Active as u64,
            (Some(_), None) => UserRecoveryStatus::Revoked as u64,
            (None, Some(_)) => UserRecoveryStatus::Redeemed as u64,
            (Some(_), Some(_)) => return Err("recovery is both revoked and redeemed"),
        },
        // All other affected types use Active@1 and Revoked@2.
        _ => {
            if first.is_some() {
                2
            } else {
                1
            }
        }
    };
    codec::put_varint_field(&mut updated, tag, status);
    updated.extend_from_slice(&visible[visible.len() - input.len()..]);
    if let Some(hidden) = hidden {
        let mut out = Vec::new();
        codec::put_len_field(&mut out, 2, hidden);
        codec::put_len_field(&mut out, 3, &updated);
        Ok(Some(out))
    } else {
        Ok(Some(updated))
    }
}

fn agent_session(status: Option<u64>, input: &mut Reader<'_>) -> Result<u64, Malformed> {
    use AgentSessionStatus::*;
    input.varint_field(5)?; // approved_at
    // Tag 8 is the first visible field after approved_at. Token presence
    // distinguishes collection (including self-creation) from approval.
    let token = input.clone().len_field(8)?.is_some();
    Ok(match (status, token) {
        (Some(1), false) => Pending,
        (Some(2), false) => Approved,
        (Some(2), true) => Active,
        (Some(3), false) => Rejected,
        (Some(4), _) => Revoked,
        _ => return Err(Malformed),
    } as u64)
}
