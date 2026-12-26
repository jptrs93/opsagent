//! Approve the requested public key. The leader matches it to the
//! unique pending request by owner and public key.
use super::*;
use datamodel::{
    authority::MAX_AGENT_LIFETIME,
    entities::{
        core::{AgentSigningKey, AgentSigningKeyStatus},
        reported::AgentSessionStatus,
    },
    wire::CoreStateLeafValue::AgentSessionWrapper,
};

impl Browser {
    pub(crate) async fn approve_agent(&self, id: u64, assertion: &Function) -> Result<JsValue> {
        let s = self.identity()?;
        let public_key = {
            let viewer = self.viewer.borrow();
            let Some((_, AgentSessionWrapper(row))) =
                viewer.edit_base(EntityType::AgentSession, id)
            else {
                return Err(bad("Agent session is no longer visible"));
            };
            let request = &row.value.unredacted;
            if request.user_id != s.principal_id || request.status != AgentSessionStatus::Pending {
                return Err(bad("Agent request is no longer pending for this user"));
            }
            request
                .requested_signing_key
                .filter(|_| request.token.is_some())
                .ok_or_else(|| bad("This agent needs to request a new session"))?
        };
        let ctx = self.context(&s, assertion).await?;
        let parent = current(&ctx, &s).ok_or_else(|| bad("Missing signing key"))?;
        let key = AgentSigningKey {
            id: 0,
            user_id: s.principal_id,
            user_key_id: Some(parent.user_key_id),
            public_key,
            lifetime: MAX_AGENT_LIFETIME,
            status: AgentSigningKeyStatus::AwaitingCollection,
        };
        let mut write = s.write(
            op::APPROVE_AGENT_KEY,
            ctx.issued_at,
            [Mutation::Create(key.into())],
        );
        sign(&mut write, None, &ctx, &s)?;
        self.received(
            self.client
                .approve_agent_key(write)
                .await
                .map_err(failure)?,
        )
    }
}
