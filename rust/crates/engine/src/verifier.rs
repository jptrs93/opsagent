//! State laws for redacted core history. The subscriber supplies the
//! history in order. Replay checks every decision of the control sequence
//! and its effects. Authenticated replay also pins the cluster ID and checks
//! the authority of signed operations. It never reruns the scheduler.
use crate::Form;
use crate::{
    Entity, Error, Result, deployments, operations::system, references, series::*, validation,
};
use datamodel::{
    block::{MutationKind, StreamHead},
    control::{BlockReference, WriteTrust},
    entities::core::*,
    operation_id::{client, cluster},
    operations::CoreValue as Value,
    partitions::unredacted as public,
    wire::{CoreEvent, CoreMutation, CoreStreamFrame},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

mod access;
pub(crate) mod admission;
mod agent;
mod authority;
pub(crate) use authority::recovery_user;
mod chain;
mod change;
pub(crate) use change::node_laws;
pub(crate) mod proof;
mod submit;
pub use proof::AuthorityPolicy;
mod operation;
mod origin;
mod proposal;
mod sessions;

type Key = (u32, u64);

#[derive(Debug)]
struct Row {
    version: u32,
    accepted_at: i64,
    // Tombstones retain the last version.
    value: Option<Value>,
    // Preserve CoreMutation.commitments in order for comparisons across versions.
    parts: Vec<[u8; 32]>,
    references: BTreeSet<Key>,
    claims: Vec<proposal::Claim>,
    // Capture these from the pinned version at instance creation. Its
    // deployment may later change accounts, move or be deleted.
    account: Option<u64>,
}

#[derive(Debug, Default)]
pub struct CoreVerifier {
    through: u64,
    write_seq: u64,
    replay: admission::ReplayWindow,
    policy: Option<AuthorityPolicy>,
    control: Option<::control::Verified>,
    epoch: u64,
    anchor: Option<BlockReference>,
    last_write_time: i64,
    head: Option<StreamHead>,
    rows: BTreeMap<Key, Row>,
    // Pinned workloads and reveals can refer to older secret versions.
    secret_parts: BTreeMap<(u64, u32), [[u8; 32]; 3]>,
    incoming: BTreeSet<(Key, Key)>,
    claims: BTreeSet<(proposal::Claim, Key)>,
}

type Undo = Vec<(Key, Option<Row>)>;

impl CoreVerifier {
    /// A write sees earlier writes in the block. All its new records are
    /// visible together for reference and uniqueness checks. On failure
    /// restore only the rows touched since the start of the frame.
    pub fn apply(&mut self, frame: &CoreStreamFrame) -> Result<()> {
        let next = self.verify_frame(frame)?;
        let proofs = self.fresh_proofs(frame)?;
        let mut undo = vec![];
        if let Err(error) = self.apply_events(frame, &mut undo, false, next.as_ref()) {
            for (key, old) in undo.into_iter().rev() {
                self.replace(key, old);
            }
            return Err(error);
        }
        if !frame.events.is_empty() {
            self.last_write_time = frame.time;
            self.replay.advance(frame.time, proofs);
        }
        self.finish_frame(frame);
        // Record only accepted frames, after the last fallible check.
        for m in frame.events.iter().flat_map(|e| &e.mutations) {
            if m.header.entity_type == SECRET
                && let [_, key, value, wrap] = m.commitments.as_slice()
            {
                self.secret_parts.insert(
                    (m.header.entity_id, m.header.version),
                    [*key, *value, *wrap],
                );
            }
        }
        if next.is_some() {
            self.control = next;
        }
        self.through = frame.block_seq;
        self.write_seq = frame.write_seq;
        self.head = Some(frame.core_head.clone());
        Ok(())
    }

    pub fn control(&self) -> Option<&::control::Verified> {
        self.control.as_ref()
    }

    fn in_force<'a>(&'a self, next: Option<&'a ::control::Verified>) -> &'a ::control::Verified {
        next.or(self.control.as_ref())
            .expect("a verified frame has a control state")
    }

    fn apply_events(
        &mut self,
        frame: &CoreStreamFrame,
        undo: &mut Undo,
        admission: bool,
        next: Option<&::control::Verified>,
    ) -> Result<()> {
        let mut policy = self.policy.clone();
        if let Some(p) = &mut policy {
            p.set_public_origin(self.public_origin()?)?;
        }
        let verified =
            self.in_force(next).state.verification.value.write_trust == WriteTrust::VerifiedWrites;
        let mut revoking = false;
        for (i, event) in frame.events.iter().enumerate() {
            for m in &event.mutations {
                if reported(m.header.entity_type) {
                    change::check_reported(m)?;
                }
            }
            operation::proposal_shape(event)?;
            crate::custody::check_key_event(
                frame.block_seq,
                event.header.operation_id,
                event.mutations.iter().map(|m| &m.header),
            )?;
            let event = core_only(event);
            operation::shape(&event)?;
            let control_head = self.in_force(next).control_head;
            self.check_custodial_epochs(control_head, frame, i, &event)?;
            self.check_guard_keys(&event)?;
            let op = event.header.operation_id;
            if op == crate::control::APPLY_CONTROL {
                self.check_effects(self.in_force(next), &frame.events[i])?;
            }
            proof::require(revoking == (op == system::REVOKE_PASSKEYS))?;
            if let Some(p) = &policy
                && (admission
                    || verified
                    || matches!(
                        op,
                        cluster::ACQUIRE_CUSTODY
                            | cluster::REWRAP_CUSTODY
                            | client::ROTATE_CUSTODIAL_KEYS
                            | client::ROTATE_GUARD_KEY
                            | client::ADMIT_ADMIN
                            | client::RECOVER_ROOT_ADMIN
                            | client::REWRAP_RECOVERY
                            | client::RETIRE_RECOVERY_COPIES
                    ))
            {
                self.authenticate(p, self.in_force(next), frame, i, &event)?;
            }
            if matches!(
                op,
                client::REVOKE_USER_KEY
                    | client::REDEEM_RECOVERY
                    | client::RECOVER_ROOT_ADMIN
                    | system::END_SESSIONS
            ) && verified
            {
                if op == client::REVOKE_USER_KEY {
                    self.retain_signing_key(event.mutations[0].header.entity_id)?;
                } else {
                    self.check_recovery_cleanup(frame, i)?;
                }
            }
            let start = undo.len();
            self.event(&event, frame.time, undo, next)?;
            revoking = false;
            for (key, prior) in &undo[start..] {
                if *key != (SYSTEM_CONFIG, 1) {
                    continue;
                }
                let origin = self.public_origin()?;
                if let Some(p) = &mut policy {
                    p.set_public_origin(origin)?;
                }
                if let Some(Value::SystemConfig(old)) =
                    prior.as_ref().and_then(|r| r.value.as_ref())
                    && old.settings.auth.public_origin.as_deref() != origin
                {
                    revoking = self.check_passkey_revocations(next_event(frame, i).as_deref())?;
                }
            }
        }
        Ok(())
    }

    fn event(
        &mut self,
        event: &CoreEvent,
        time: i64,
        undo: &mut Undo,
        next: Option<&::control::Verified>,
    ) -> Result<()> {
        let op = event.header.operation_id;
        let first = undo.len();
        let mut changed = BTreeSet::new();
        for m in &event.mutations {
            let key = (m.header.entity_type, m.header.entity_id);
            // The scheduler records an ordered run of decisions as one
            // event. A single instance can transition more than once.
            if !changed.insert(key) && op != system::SCHEDULE_INSTANCES {
                return Err(Error::Form(Form::EntityTwice));
            }
            let row = self.change(self.in_force(next), event, m, &undo[first..], time)?;
            undo.push((key, self.replace(key, Some(row))));
            if op == system::SCHEDULE_INSTANCES {
                let control = self.in_force(next);
                self.check_row(control, control.control_head, key, None, &BTreeSet::new())?;
            }
        }
        let control = self.in_force(next);
        let mut proof_head = control.control_head;
        if op == crate::control::APPLY_CONTROL {
            self.check_decided(control)?;
            if let Some(before) = &self.control {
                proof_head = before.control_head;
            }
        }
        if op != system::SCHEDULE_INSTANCES {
            if self.policy.is_some() {
                self.check_policies(&changed)?;
            }
            let creates = undo[first..]
                .iter()
                .filter_map(|(k, old)| (old.is_none() && op == client::ENTITY_WRITES).then_some(*k))
                .collect();
            for (key, old) in &undo[first..] {
                self.check_row(
                    control,
                    proof_head,
                    *key,
                    old.as_ref().and_then(|r| r.value.as_ref()),
                    &creates,
                )?;
            }
        }
        Ok(())
    }

    fn replace(&mut self, key: Key, new: Option<Row>) -> Option<Row> {
        let old = self.rows.remove(&key);
        if let Some(row) = &old {
            for target in &row.references {
                self.incoming.remove(&(*target, key));
            }
            for claim in &row.claims {
                self.claims.remove(&(claim.clone(), key));
            }
        }
        if let Some(row) = new {
            self.incoming
                .extend(row.references.iter().map(|k| (*k, key)));
            self.claims
                .extend(row.claims.iter().cloned().map(|c| (c, key)));
            self.rows.insert(key, row);
        }
        old
    }

    fn get(&self, key: Key) -> Result<&Value> {
        self.rows
            .get(&key)
            .and_then(|row| row.value.as_ref())
            .ok_or(Error::Missing {
                series: key.0,
                id: key.1,
            })
    }

    fn deployment(&self, id: u64) -> Result<&public::Deployment> {
        let Value::Deployment(d) = self.get((DEPLOYMENT, id))? else {
            unreachable!()
        };
        Ok(d)
    }
}

// The seal covers every mutation in a mixed write. Only its core
// mutations participate in core state and authorisation checks.
fn core_only(event: &CoreEvent) -> Cow<'_, CoreEvent> {
    let mut event = Cow::Borrowed(event);
    if event
        .mutations
        .iter()
        .any(|m| reported(m.header.entity_type))
    {
        event
            .to_mut()
            .mutations
            .retain(|m| !reported(m.header.entity_type));
    }
    event
}

// Adjacent entries in a frame can have reported-only writes between them.
fn next_event(frame: &CoreStreamFrame, index: usize) -> Option<Cow<'_, CoreEvent>> {
    let next = frame.events.get(index + 1)?;
    (frame.events[index].write_seq.checked_add(1) == Some(next.write_seq)).then(|| core_only(next))
}

fn previous_event(frame: &CoreStreamFrame, index: usize) -> Option<Cow<'_, CoreEvent>> {
    let previous = frame.events.get(index.checked_sub(1)?)?;
    (previous.write_seq.checked_add(1) == Some(frame.events[index].write_seq))
        .then(|| core_only(previous))
}

/// Whether a write holds the core mutations its operation makes.
pub fn shape(event: &CoreEvent) -> Result<()> {
    operation::proposal_shape(event)?;
    operation::shape(&core_only(event))
}
