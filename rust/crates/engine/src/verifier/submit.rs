//! Synchronous native signed writes. Prepare one operation and all its
//! consequences, preflight the actual core events before asking the leader
//! to sign, then advance the same verifier from the committed block.
use super::proof::require;
use super::*;
use crate::{BlockLog, Caller, Engine, Entity, Mutation, Operation, WriteContext};
use datamodel::block::{Block, WriteEvent};

impl CoreVerifier {
    /// Requires the authenticated verifier for this exact engine head.
    /// The host authenticates the transport independently. This entry
    /// point never grants a read bearer on the strength of an invite.
    pub fn commit_signed(
        &mut self,
        engine: &mut Engine,
        now: i64,
        caller: Option<Caller>,
        event: WriteEvent,
        log: &mut impl BlockLog,
    ) -> Result<Block> {
        let head = engine.head().ok_or(Error::Denied)?;
        let scheduler = engine.scheduler.as_ref().ok_or(Error::Denied)?;
        let epoch = scheduler.epoch;
        let control = self.control.as_ref().ok_or(Error::Denied)?;
        require(
            self.policy.is_some()
                && !engine.has_pending_writes()
                && now >= self.last_write_time
                && self.anchor.as_ref()
                    == Some(&crate::control::reference(head.block_seq.0, &head.seal))
                && self.epoch == head.epoch
                && epoch == head.epoch
                && engine.control() == Some(control)
                && engine.leader_route() == scheduler.leader,
        )?;
        let mut expected = CoreEvent::from_full(&event);
        shape(&expected)?;
        require(event.signature.is_some())?;
        let mut w = engine.open_block(epoch, now)?;
        w.user_key_policy = self.policy.clone();
        if let Some(p) = &mut w.user_key_policy {
            p.set_public_origin(self.public_origin())?;
        }
        if w.engine.recheck.is_some() {
            w.rebuild_operators()?;
        }
        expected.write_seq = self.write_seq + w.prepared_writes().len() as u64 + 1;
        prepare(&mut w, caller, event)?;
        let writes = w.prepared_writes();
        let write_seq = self.write_seq + writes.len() as u64;
        let frame = CoreStreamFrame {
            write_seq,
            time: now,
            block_seq: w.block_seq(),
            epoch,
            core_head: self.head.clone().ok_or(Error::Denied)?,
            events: CoreStreamFrame::events_from_writes(write_seq, writes),
            signature: vec![],
            reported_head_hash: [0; 32],
        };
        require(frame.events.contains(&expected))?;
        self.fresh_proofs(&frame)?;
        let mut undo = vec![];
        let result = self.apply_events(&frame, &mut undo, true, None);
        for (key, old) in undo.into_iter().rev() {
            self.replace(key, old);
        }
        result?;
        let block = w.commit_checked(log, |block| {
            self.verify_frame(&CoreStreamFrame::from_block(block))
                .map(drop)
        })?;
        self.apply(&CoreStreamFrame::from_block(&block))?;
        Ok(block)
    }
}

fn prepare(w: &mut WriteContext<'_>, caller: Option<Caller>, event: WriteEvent) -> Result<()> {
    require(
        event
            .mutations
            .iter()
            .all(|m| !reported(m.header.entity_type)),
    )?;
    let h = event.header.clone();
    let op = h.operation_id;
    let id = h.author;
    let first = &event.mutations[0].header;
    let target = if op == client::RECOVER_ROOT_ADMIN {
        authority::recovery_user(&CoreEvent::from_full(&event))?
    } else {
        first.entity_id
    };
    let mut changes = event
        .mutations
        .into_iter()
        .map(Mutation::try_from)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if matches!(
        op,
        client::APPROVE_AGENT_KEY | client::REVOKE_AGENT_SIGNING_KEY
    ) {
        if let [Mutation::Create(entity)] = changes.as_mut_slice() {
            entity.assign(0)?;
        }
        w.agent_key_decision(
            caller.ok_or(Error::Denied)?,
            Operation {
                signing_context_hint: None,
                header: h,
                changes: changes.into_iter().map(Into::into).collect(),
                signature: event.signature,
            },
        )?;
        return Ok(());
    }
    if matches!(
        op,
        client::ENTITY_WRITES | client::ROTATE_CUSTODIAL_KEYS | client::ROTATE_GUARD_KEY
    ) {
        require(!contains_link(&changes))?;
        // Ordinary operations still run the full engine checks and
        // scheduler. The signed result must match after ID assignment.
        for m in &mut changes {
            if let Mutation::Create(entity) = m {
                entity.assign(0)?;
            }
        }
        w.submit_as(
            caller.ok_or(Error::Denied)?,
            Operation {
                signing_context_hint: None,
                header: h,
                changes: changes.into_iter().map(Into::into).collect(),
                signature: event.signature,
            },
        )?;
        return Ok(());
    }
    if matches!(
        h.author_kind,
        datamodel::block::AuthorKind::User | datamodel::block::AuthorKind::Agent
    ) {
        w.check_user_caller(caller.ok_or(Error::Denied)?, &h)?;
    }
    match op {
        client::ADMIT_ADMIN
        | client::RECOVER_ROOT_ADMIN
        | client::REDEEM_RECOVERY
        | client::ACCEPT_INVITE
        | client::USER_APPROVAL
        | client::CREATE_RECOVERY
        | client::CREATE_INVITE
        | client::REGISTER_USER_KEY
        | client::ENABLE_WRITES
        | client::REVOKE_USER_SIGNING_KEY => {}
        client::REVOKE_LINK => {
            w.revoke(
                Operation {
                    signing_context_hint: None,
                    header: h,
                    changes: changes.into_iter().map(Into::into).collect(),
                    signature: event.signature,
                },
                |w, op| w.authorize(caller.ok_or(Error::Denied)?, op),
            )?;
            return Ok(());
        }
        client::ENROLLMENT_REQUEST => {
            let Mutation::Create(Entity::Node(n)) = &changes[0] else {
                return Err(Error::Denied);
            };
            validation::validate_enrollment(&datamodel::views::of(&**n))?;
        }
        _ => return Err(Error::Denied),
    }
    require(
        changes
            .iter()
            .all(|m| matches!(m, Mutation::Create(_) | Mutation::Update { .. })),
    )?;
    let delta = w.prepare_changes(changes)?;
    w.apply(h, event.signature, delta)?;
    match op {
        client::ACCEPT_INVITE => w.user_invite_used(w.view().require::<UserInvite>(id)?),
        client::ENROLLMENT_REQUEST => w.node_invite_used(w.view().require::<NodeInvite>(id)?),
        client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN => w.end_sessions(target),
        _ => Ok(()),
    }
}

// User invitations and recovery use their own handlers.
fn contains_link(changes: &[Mutation]) -> bool {
    changes.iter().any(|m| {
        matches!(
            m,
            Mutation::Create(Entity::UserInvite(_) | Entity::UserRecovery(_))
        )
    })
}
