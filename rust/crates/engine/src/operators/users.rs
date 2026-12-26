//! The leader records use of a redeemed invitation independently of its issuer.
use crate::{Result, WriteContext, operations::system};
use datamodel::entities::core::UserInvite;

impl WriteContext<'_> {
    pub(crate) fn user_invite_used(&mut self, mut invite: UserInvite) -> Result<()> {
        invite.unredacted.uses += 1;
        let delta = self.prepare_changes([self.put(invite)?])?;
        self.apply(self.leader_header(system::CONSUME_USER_INVITE), None, delta)?;
        Ok(())
    }
}
