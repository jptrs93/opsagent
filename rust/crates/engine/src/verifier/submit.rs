//! Synchronous native signed writes. Prepare one operation and all its
//! consequences, preflight the actual core events before asking the leader
//! to sign, then advance the same verifier from the committed block.
use super::proof::require;
use super::*;
use crate::{BlockLog, Caller, Engine, Mutation, Operation, WriteContext};
use datamodel::block::{Block, EventHeaderSession, WriteEvent};
use datamodel::entities::reported::*;

impl CoreVerifier {
    /// Requires the authenticated verifier for this exact engine head.
    /// The host authenticates the transport independently. This entry
    /// point never grants a read bearer on the strength of an invite.
    pub fn commit_signed(
        &mut self,
        engine: &mut Engine,
        now: i64,
        event: WriteEvent,
        log: &mut impl BlockLog,
    ) -> Result<Block> {
        let head = engine.head().ok_or(Error::Denied)?;
        let scheduler = engine.scheduler.as_ref().ok_or(Error::Denied)?;
        let epoch = scheduler.epoch;
        require(
            self.policy.is_some()
                && !engine.has_pending_writes()
                && now >= self.last_write_time
                && self.anchor.as_ref()
                    == Some(&crate::control::reference(
                        head.epoch,
                        head.block_seq,
                        &head.seal,
                    ))
                && epoch == head.epoch
                && self.control(epoch)?.leader.node_id == scheduler.primary,
        )?;
        let mut expected = CoreEvent::from_full(&event);
        expected
            .mutations
            .retain(|m| !reported(m.header.entity_type));
        operation::shape(&expected)?;
        require(event.signature.is_some())?;
        let mut w = engine.open_block(epoch, now)?;
        if w.engine.recheck.is_some() {
            w.rebuild_operators()?;
        }
        let index = w.prepared_core().len();
        prepare(&mut w, event)?;
        let frame = CoreStreamFrame {
            time: now,
            block_seq: w.block_seq(),
            epoch,
            core_head: self.head.clone().ok_or(Error::Denied)?,
            events: w.prepared_core().iter().map(CoreEvent::from_full).collect(),
            signature: vec![],
            reported_head_hash: [0; 32],
        };
        require(frame.events.get(index) == Some(&expected))?;
        self.fresh_proofs(&frame)?;
        let mut undo = vec![];
        let result = self.apply_events(&frame, &mut undo, true);
        for (key, old) in undo.into_iter().rev() {
            self.replace(key, old);
        }
        result?;
        let policy = self.policy.as_ref().ok_or(Error::Denied)?;
        let block = w.commit_checked(log, |block| {
            self.verify_frame(policy, &CoreStreamFrame::from_block(block))
        })?;
        self.apply(&CoreStreamFrame::from_block(&block))?;
        Ok(block)
    }
}

fn prepare(w: &mut WriteContext<'_>, event: WriteEvent) -> Result<()> {
    let h = event.header;
    let op = h.operation_id;
    let id = h.author;
    let first = &event.mutations[0].header;
    let target = first.entity_id;
    let mut changes = event
        .mutations
        .into_iter()
        .map(Mutation::try_from)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let agent_invite = matches!(
        changes.as_slice(),
        [Mutation::Create(Entity::AgentSessionInvite(_))]
    );
    if op == client::ENTITY_WRITES && !agent_invite {
        require(!contains_link(&changes))?;
        // Ordinary operations still run the full engine checks and
        // scheduler. The signed result must match after ID assignment.
        let caller = match h.session.as_ref() {
            Some(EventHeaderSession::UserSessionId(s)) => Caller::UserSession(*s),
            Some(EventHeaderSession::AgentSessionId(s)) => Caller::AgentSession(*s),
            Some(EventHeaderSession::InstanceSessionId(s)) => Caller::InstanceSession(*s),
            None => return Err(Error::Denied),
        };
        for m in &mut changes {
            if let Mutation::Create(entity) = m {
                entity.assign(0)?;
            }
        }
        w.submit(
            Operation {
                header: h,
                changes,
                signature: event.signature,
            },
            |w, op| w.authorize(caller, op),
        )?;
        return Ok(());
    }
    match op {
        client::ENTITY_WRITES if agent_invite => {}
        client::CREATE_ROOT_ADMIN
        | client::RECOVER_ROOT_ADMIN
        | client::REDEEM_RECOVERY
        | client::ACCEPT_INVITE
        | client::USER_APPROVAL
        | client::CREATE_RECOVERY
        | client::CREATE_INVITE
        | client::PASSKEY_REGISTER
        | client::DELETE_PASSKEY
        | client::REVOKE_SESSION
        | client::LOGOUT
        | client::REVOKE_AGENT_SESSION => {}
        client::PASSKEY_LOGIN
            if matches!(
                changes.last(),
                Some(Mutation::Create(Entity::UserSigningKey(_)))
            ) => {}
        client::COLLECT_AGENT_SESSION
            if matches!(h.session, Some(EventHeaderSession::AgentSessionId(_))) => {}
        client::VIEWED_UPDATES
            if changes.iter().all(|m| {
                matches!(
                    m,
                    Mutation::Update {
                        entity: Entity::AgentSession(_)
                            | Entity::AgentSessionInvite(_)
                            | Entity::UserInvite(_)
                            | Entity::UserRecovery(_)
                            | Entity::NodeInvite(_)
                            | Entity::UserSession(_),
                        ..
                    } | Mutation::Create(Entity::AgentSigningKey(_))
                )
            }) => {}
        client::REQUEST_AGENT_SESSION => {
            let Mutation::Create(Entity::AgentSession(s)) = &changes[0] else {
                return Err(Error::Denied);
            };
            w.check_pending_requests(s.unredacted.user_id)?;
        }
        client::ENROLLMENT_REQUEST => {
            let Mutation::Create(Entity::Node(n)) = &changes[0] else {
                return Err(Error::Denied);
            };
            validation::validate_enrollment(n)?;
        }
        _ => return Err(Error::Denied),
    }
    // Keep legacy passwords, server-side link secrets and opaque passkeys
    // out of new credentials. Full records also carry the read token hash.
    for change in &changes {
        let entity = match change {
            Mutation::Create(e) | Mutation::Update { entity: e, .. } => e,
            _ => return Err(Error::Denied),
        };
        match entity {
            Entity::User(u) => require(
                u.redacted.password_hash.is_none()
                    && u.redacted.authentication.credentials.is_empty(),
            )?,
            Entity::AgentSessionInvite(v) => require(v.redacted.link_key.is_empty())?,
            Entity::UserInvite(v) => require(v.redacted.link_key.is_empty())?,
            Entity::UserRecovery(v) => require(v.redacted.link_key.is_empty())?,
            Entity::UserSession(s) => require(
                s.redacted
                    .token_hash
                    .as_ref()
                    .is_some_and(|h| h.0.len() == 32),
            )?,
            Entity::AgentSession(s) if op == client::COLLECT_AGENT_SESSION => require(
                s.redacted
                    .token
                    .as_ref()
                    .and_then(|t| t.hash.as_ref())
                    .is_some_and(|h| h.0.len() == 32),
            )?,
            _ => {}
        }
    }
    validate_session_binding(w, &h, &changes)?;
    let delta = w.prepare_changes(changes)?;
    w.apply(h, event.signature, delta)?;
    match op {
        client::REQUEST_AGENT_SESSION => {
            w.agent_invite_used(w.view().require::<AgentSessionInvite>(id)?)
        }
        client::ACCEPT_INVITE => w.user_invite_used(w.view().require::<UserInvite>(id)?),
        client::ENROLLMENT_REQUEST => w.node_invite_used(w.view().require::<NodeInvite>(id)?),
        client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN => w.end_sessions(target),
        _ => Ok(()),
    }
}

// Avoid the legacy entity handler for links that take a server-held secret.
fn contains_link(changes: &[Mutation]) -> bool {
    changes.iter().any(|m| {
        matches!(
            m,
            Mutation::Create(
                Entity::AgentSessionInvite(_) | Entity::UserInvite(_) | Entity::UserRecovery(_)
            )
        )
    })
}

fn validate_session_binding(
    w: &WriteContext<'_>,
    h: &datamodel::block::EventHeader,
    changes: &[Mutation],
) -> Result<()> {
    let reported: Vec<_> = changes
        .iter()
        .filter_map(|m| match m {
            Mutation::Create(e) | Mutation::Update { entity: e, .. } if reported(e.series()) => {
                Some(e)
            }
            _ => None,
        })
        .collect();
    match (h.operation_id, changes, reported.as_slice()) {
        (
            client::PASSKEY_LOGIN,
            [
                Mutation::Create(Entity::UserSession(s)),
                Mutation::Create(Entity::UserSigningKey(k)),
            ],
            [_],
        ) => {
            let s = &s.unredacted;
            require(
                s.id == w.next_id(USER_SESSION)
                    && s.id == k.session_id
                    && s.user_id == h.author
                    && s.revoked_at.is_none()
                    && k.expires_at <= s.expires_at,
            )
        }
        (client::PASSKEY_LOGIN, [Mutation::Create(Entity::UserSigningKey(k))], []) => {
            let s = w.view().require::<UserSession>(k.session_id)?.unredacted;
            require(s.user_id == h.author && s.revoked_at.is_none() && k.expires_at <= s.expires_at)
        }
        (_, _, []) => Ok(()),
        _ => Err(Error::Denied),
    }
}
