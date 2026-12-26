//! Session consequences run against all writes accepted so far in the block.
use crate::Rule;
use crate::operations::system;
use crate::{Error, Result, WriteContext, series::*};
use datamodel::entities::core::*;
use datamodel::entities::reported::*;
use std::collections::BTreeSet;

impl WriteContext<'_> {
    pub(crate) fn agent_invite_used(&mut self, mut invite: AgentSessionInvite) -> Result<()> {
        invite.unredacted.uses += 1;
        let delta = self.prepare_changes([self.put(invite)?])?;
        self.apply(
            self.leader_header(system::CONSUME_AGENT_INVITE),
            None,
            delta,
        )?;
        Ok(())
    }

    pub(crate) fn request_expired(&self, id: u64) -> Result<bool> {
        let request = self.version_view::<AgentSession>(id, 1)?.unwrap();
        Ok(self.now.saturating_sub(request.metadata.acceptance.time) >= 10 * 60_000)
    }

    pub(crate) fn check_pending_requests(&self, user: u64) -> Result<()> {
        for id in self.view().laws().access.pending_requests(user) {
            if !self.request_expired(id)? {
                return Err(Error::Rule(Rule::AgentSessionRequestPending));
            }
        }
        Ok(())
    }

    pub(crate) fn end_sessions(&mut self, user: u64) -> Result<()> {
        let changes = self.recovery_cleanup(user)?;
        if !changes.is_empty() {
            let delta = self.prepare_changes(changes)?;
            self.apply(self.leader_header(system::END_SESSIONS), None, delta)?;
        }
        Ok(())
    }

    pub(crate) fn recovery_cleanup(&self, user: u64) -> Result<Vec<crate::Mutation>> {
        let mut changes = vec![];
        use AgentSessionStatus::*;
        let at = self.time();
        // Use the same event order whether each session is staged or committed.
        let mut refs: BTreeSet<_> = self.view().referring_to(USER, user).collect();
        for series in [USER_SESSION, AGENT_SESSION, AGENT_INVITE] {
            refs.extend(self.created_ids(series).map(|id| (series, id)));
        }
        for (series, id) in refs {
            match series {
                USER_SESSION => {
                    let row = self.latest_view::<UserSession>(id)?.ok_or(Error::Denied)?;
                    let session = row.value.ok_or(Error::Denied)?;
                    let public = session.unredacted();
                    if public.user_id() == user
                        && public.status() == UserSessionStatus::Active
                        && row
                            .metadata
                            .acceptance
                            .time
                            .saturating_add(public.lifetime())
                            > at
                    {
                        let mut s = session.to_owned_record()?;
                        s.unredacted.status = UserSessionStatus::Revoked;
                        changes.push(self.put(s)?);
                    }
                }
                AGENT_SESSION => {
                    let session = self.view().require_view::<AgentSession>(id)?;
                    let public = session.unredacted();
                    if public.user_id() != user {
                        continue;
                    }
                    let status = match public.status() {
                        Pending => Rejected,
                        Approved | Active => Revoked,
                        Rejected | Revoked => continue,
                    };
                    let mut s = session.to_owned_record()?;
                    s.unredacted.status = status;
                    changes.push(self.put(s)?);
                }
                AGENT_INVITE => {
                    let invite = self.view().require_view::<AgentSessionInvite>(id)?;
                    let public = invite.unredacted();
                    if public.user_id() == user && crate::submission::agent_invite_open(public, at)
                    {
                        let mut link = invite.to_owned_record()?;
                        link.unredacted.status = AgentSessionInviteStatus::Revoked;
                        changes.push(self.put(link)?);
                    }
                }
                _ => {}
            }
        }
        Ok(changes)
    }
}
