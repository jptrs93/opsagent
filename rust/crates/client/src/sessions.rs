//! A session revocation uses the owner's full projected document. The
//! authenticated caller authorises the update independently of signing keys.
use crate::viewer::Viewer;
use datamodel::{
    codec::Malformed,
    entities::reported::{AgentSessionStatus, UserSessionStatus},
    operation_id::client,
    operations::{EntityType, Mutation},
    protocols::{ProposedWrite, SessionInfo, SessionKind},
    wire::CoreStateLeafValue::{AgentSessionWrapper, UserSessionWrapper},
};

impl Viewer {
    /// Prepare a single, unsigned RevokeSession or RevokeAgentSession.
    /// Return None if the view has no edit base. A caller without a live
    /// subscription can use a snapshot of its own projection.
    pub fn session_revocation(
        &self,
        caller: &SessionInfo,
        target: SessionKind,
        id: u64,
        now: i64,
    ) -> Result<Option<ProposedWrite>, Malformed> {
        let kind = match (caller.kind, target) {
            (SessionKind::User, SessionKind::User) => EntityType::UserSession,
            (SessionKind::User, SessionKind::Agent) => EntityType::AgentSession,
            (SessionKind::Agent, SessionKind::Agent) if id == caller.session_id => {
                EntityType::AgentSession
            }
            _ => return Err(Malformed),
        };
        let Some((version, leaf)) = self.edit_base(kind, id) else {
            return Ok(None);
        };
        let (operation, entity) = match leaf {
            UserSessionWrapper(row) => {
                let mut session = row.value.clone();
                if session.unredacted.user_id != caller.principal_id
                    || session.unredacted.status != UserSessionStatus::Active
                {
                    return Err(Malformed);
                }
                session.unredacted.status = UserSessionStatus::Revoked;
                (client::REVOKE_SESSION, session.into())
            }
            AgentSessionWrapper(row) => {
                let mut session = row.value.clone();
                if session.unredacted.user_id != caller.principal_id {
                    return Err(Malformed);
                }
                use AgentSessionStatus::*;
                session.unredacted.status = match session.unredacted.status {
                    Pending => Rejected,
                    Approved | Active => Revoked,
                    Rejected | Revoked => return Err(Malformed),
                };
                (client::REVOKE_AGENT_SESSION, session.into())
            }
            _ => return Err(Malformed),
        };
        let version = version.checked_add(1).ok_or(Malformed)?;
        Ok(Some(caller.write(
            operation,
            now,
            [Mutation::Update { entity, version }],
        )))
    }
}
