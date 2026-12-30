//! Approval and collection each write a key, then the leader advances the
//! corresponding read session. Only the key enters the signed proposal.
use super::proof::{require, valid_public};
use super::*;
use crate::{Caller, Change, EntityView, Operation, WriteContext};
use datamodel::views::core::AgentSigningKeyView;
use datamodel::{
    Record,
    authority::{agent_collection_open, agent_expires_at},
    block::{AuthorKind, MutationHeader, MutationKind::*, WriteEvent},
    entities::reported::{AgentSession, AgentSessionStatus},
};

pub(super) fn active(
    status: AgentSigningKeyStatus,
    lifetime: i64,
    activated: i64,
    at: i64,
) -> bool {
    status == AgentSigningKeyStatus::Active
        && (activated..agent_expires_at(activated, lifetime)).contains(&at)
}

pub(super) fn revocable(
    status: AgentSigningKeyStatus,
    lifetime: i64,
    accepted: i64,
    at: i64,
) -> bool {
    status == AgentSigningKeyStatus::AwaitingCollection || active(status, lifetime, accepted, at)
}

impl WriteContext<'_> {
    pub(crate) fn check_agent_request(&self, key: [u8; 32]) -> Result<()> {
        let view = self.view();
        let access = &view.laws().access;
        require(valid_public(&key) && access.agent_key(key).is_none())?;
        for id in access.requests_for_key(key) {
            require(self.request_expired(id)?)?;
        }
        Ok(())
    }

    fn pending_agent(&self, k: &AgentSigningKeyView) -> Result<AgentSession> {
        let view = self.view();
        let mut pending = None;
        for id in view.laws().access.requests_for_key(k.public_key()) {
            if !self.request_expired(id)? {
                let s = view.require::<AgentSession>(id)?;
                require(
                    s.unredacted.user_id == k.user_id()
                        && s.unredacted.token.is_some()
                        && pending.is_none(),
                )?;
                pending = Some(s);
            }
        }
        pending.ok_or(Error::Denied)
    }

    pub(crate) fn agent_key_decision(
        &mut self,
        caller: Caller,
        mut op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.check_user_caller(caller, &op.header)?;
        let h = &op.header;
        let mut session = None;
        match (h.operation_id, op.changes.as_mut_slice()) {
            (client::APPROVE_AGENT_KEY, [Change::Create(EntityView::AgentSigningKey(k))]) => {
                require(
                    h.author_kind == AuthorKind::User
                        && k.id() == 0
                        && k.user_id() == h.author
                        && valid_public(&k.public_key())
                        && k.status() == AgentSigningKeyStatus::AwaitingCollection,
                )?;
                *k = k.with(|e| e.id(self.next_id(AGENT_SIGNING_KEY)))?;
                let mut s = self.pending_agent(k)?;
                s.unredacted.signing_key_id = Some(k.id());
                s.unredacted.status = AgentSessionStatus::Approved;
                session = Some(s);
            }
            (
                client::REVOKE_AGENT_SIGNING_KEY,
                [
                    Change::Update {
                        entity: EntityView::AgentSigningKey(k),
                        ..
                    },
                ],
            ) => {
                require(k.user_id() == h.author && k.status() == AgentSigningKeyStatus::Revoked)?;
            }
            _ => return Err(Error::Denied),
        }
        let delta = self.prepare_changes(op.changes)?;
        let headers =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        if let Some(s) = session {
            let delta = self.prepare_changes([self.put(s)?])?;
            self.apply(
                self.leader_header(system::APPROVE_AGENT_SESSION),
                None,
                delta,
            )?;
        }
        Ok(headers)
    }

    pub(crate) fn activate_agent_key(&mut self, s: &AgentSession, op: Operation) -> Result<()> {
        let [
            Change::Update {
                entity: EntityView::AgentSigningKey(k),
                ..
            },
        ] = op.changes.as_slice()
        else {
            return Err(Error::Denied);
        };
        let h = &op.header;
        require(
            h.author_kind == AuthorKind::Agent
                && h.session.is_none()
                && h.author == k.user_id()
                && k.user_id() == s.unredacted.user_id
                && s.unredacted.requested_signing_key == Some(k.public_key())
                && s.unredacted.signing_key_id == Some(k.id())
                && k.status() == AgentSigningKeyStatus::Active,
        )?;
        let row = self
            .latest_view::<AgentSigningKey>(k.id())?
            .ok_or(Error::Denied)?;
        require(agent_collection_open(
            row.metadata.acceptance.time,
            self.now.max(self.time()),
        ))?;
        let delta = self.prepare_changes(op.changes)?;
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        Ok(())
    }

    pub(crate) fn replay_agent_key(
        &self,
        event: &WriteEvent,
        delta: &crate::delta::Delta,
        next: Option<&WriteEvent>,
    ) -> Result<()> {
        let op = event.header.operation_id;
        if op == crate::control::APPLY_CONTROL {
            return Ok(());
        }
        if !delta.affects(&[AGENT_SIGNING_KEY]) {
            return self.replay_agent_statement(event, delta);
        }
        require(matches!(
            op,
            client::APPROVE_AGENT_KEY
                | client::COLLECT_AGENT_SESSION
                | client::REVOKE_AGENT_SIGNING_KEY
        ))?;
        operation::proposal_shape(&CoreEvent::from_full(event))?;
        self.check_write_signature(&event.header, event.signature.as_ref(), delta, None)?;
        let item = &delta.items[0];
        let value = item.value.as_ref().ok_or(Error::Denied)?;
        let EntityView::AgentSigningKey(k) = value else {
            return Err(Error::Denied);
        };
        let old = self.current_view(AGENT_SIGNING_KEY, k.id())?;
        validation::validate_value(value, old.as_ref())?;
        if op == client::REVOKE_AGENT_SIGNING_KEY {
            return Ok(());
        }
        let next = next.ok_or(Error::Denied)?;
        let [m] = next.mutations.as_slice() else {
            return Err(Error::Denied);
        };
        require(m.header.entity_type == AGENT_SESSION && m.header.kind == Update)?;
        let row = self
            .latest::<AgentSession>(m.header.entity_id)?
            .ok_or(Error::Denied)?;
        let mut s = row.value.ok_or(Error::Denied)?;
        require(
            s.unredacted.user_id == k.user_id()
                && s.unredacted.requested_signing_key == Some(k.public_key())
                && s.unredacted.token.is_some(),
        )?;
        if op == client::APPROVE_AGENT_KEY {
            require(
                next.header.operation_id == system::APPROVE_AGENT_SESSION
                    && !self.request_expired(s.unredacted.id)?
                    && s.unredacted.status == AgentSessionStatus::Pending
                    && s.unredacted.signing_key_id.is_none(),
            )?;
            s.unredacted.signing_key_id = Some(k.id());
            s.unredacted.status = AgentSessionStatus::Approved;
        } else {
            require(
                next.header.operation_id == system::ACTIVATE_AGENT_SESSION
                    && agent_collection_open(row.metadata.acceptance.time, self.time())
                    && s.unredacted.status == AgentSessionStatus::Approved
                    && s.unredacted.signing_key_id == Some(k.id()),
            )?;
            s.unredacted.status = AgentSessionStatus::Active;
        }
        require(m.body.payload == Some(s.encoded()))
    }

    fn replay_agent_statement(
        &self,
        event: &WriteEvent,
        delta: &crate::delta::Delta,
    ) -> Result<()> {
        let op = event.header.operation_id;
        match op {
            client::APPROVE_AGENT_KEY | client::REVOKE_AGENT_SIGNING_KEY => {
                return Err(Error::Denied);
            }
            client::COLLECT_AGENT_SESSION
            | system::APPROVE_AGENT_SESSION
            | system::ACTIVATE_AGENT_SESSION => {}
            _ => return Ok(()),
        }
        let [item] = delta.items.as_slice() else {
            return Err(Error::Denied);
        };
        let Some(EntityView::AgentSession(s)) = &item.value else {
            return Err(Error::Denied);
        };
        let s = s.unredacted();
        require(
            item.header.kind == Update
                && event.signature.is_none()
                && event.header.author_kind == AuthorKind::ControlPrincipal,
        )?;
        if s.signing_key_id().is_none() {
            // The old leader-only activation assigned a token to an
            // unkeyed request. Its history carries the client operation ID.
            return require(
                op != system::APPROVE_AGENT_SESSION
                    && s.requested_signing_key().is_none()
                    && s.status() == AgentSessionStatus::Active,
            );
        }
        let previous = self.prepared_writes().last().ok_or(Error::Denied)?;
        // The preceding key write has already checked the complete payload.
        require(
            matches!(
                (previous.header.operation_id, op),
                (client::APPROVE_AGENT_KEY, system::APPROVE_AGENT_SESSION)
                    | (
                        client::COLLECT_AGENT_SESSION,
                        system::ACTIVATE_AGENT_SESSION
                    )
            ) && previous.mutations[0].header.entity_type == AGENT_SIGNING_KEY,
        )
    }
}
