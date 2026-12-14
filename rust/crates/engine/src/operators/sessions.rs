//! Session consequences run against all writes accepted so far in the block.
use crate::operations::system;
use crate::{Error, Result, WriteContext, series::*};
use datamodel::entities::core::*;
use std::collections::BTreeSet;

impl WriteContext<'_> {
    pub(crate) fn agent_invite_used(&mut self, mut invite: AgentSessionInvite) -> Result<()> {
        invite.uses += 1;
        let delta = self.prepare_changes([self.put(invite)?])?;
        self.apply(
            self.primary_header(system::CONSUME_AGENT_INVITE),
            None,
            delta,
        )?;
        Ok(())
    }

    pub(crate) fn request_expired(&self, id: u64) -> Result<bool> {
        let request = self.version::<AgentSession>(id, 1)?.unwrap();
        Ok(self.now.saturating_sub(request.metadata.acceptance.time) >= 10 * 60_000)
    }

    pub(crate) fn check_pending_requests(&self, user: u64) -> Result<()> {
        for id in self.view().laws().access.pending_requests(user) {
            if !self.request_expired(id)? {
                return Err(Error::Invalid("agent session request already pending"));
            }
        }
        Ok(())
    }

    pub(crate) fn end_sessions(&mut self, user: u64) -> Result<()> {
        use AgentSessionStatus::*;
        let at = self.time();
        let mut changes = Vec::new();
        // Use the same event order whether each session is staged or committed.
        let refs: BTreeSet<_> = self.view().referring_to(USER, user).collect();
        for (series, id) in refs {
            match series {
                USER_SESSION => {
                    let mut s = self.view().require::<UserSession>(id)?;
                    if s.revoked_at.is_none() && s.expires_at > at {
                        s.revoked_at = Some(at);
                        changes.push(self.put(s)?);
                    }
                }
                AGENT_SESSION => {
                    let mut s = self.view().require::<AgentSession>(id)?;
                    s.status = match s.status {
                        Pending => Rejected,
                        Approved => Revoked,
                        Rejected | Revoked => continue,
                    };
                    changes.push(self.put(s)?);
                }
                AGENT_INVITE => {
                    let mut link = self.view().require::<AgentSessionInvite>(id)?;
                    if link.revoked_at.is_none()
                        && link.expires_at > at
                        && link.max_uses.is_none_or(|max| link.uses < max.0)
                    {
                        link.revoked_at = Some(at);
                        changes.push(self.put(link)?);
                    }
                }
                _ => {}
            }
        }
        if !changes.is_empty() {
            let delta = self.prepare_changes(changes)?;
            self.apply(self.primary_header(system::END_SESSIONS), None, delta)?;
        }
        Ok(())
    }
}
