//! State laws for redacted core history. The subscriber supplies the
//! history in order. Authenticated replay also checks control and the
//! authority of signed operations. It never reruns the scheduler.
use crate::Form;
use crate::{
    Entity, Error, Result, deployments, operations::system, references, series::*, validation,
};
use datamodel::{
    block::{MutationKind, StreamHead},
    entities::core::*,
    operation_id::{client, cluster},
    operations::CoreValue as Value,
    partitions::unredacted as public,
    wire::{CoreEvent, CoreMutation, CoreStreamFrame},
};
use std::collections::{BTreeMap, BTreeSet};

mod access;
pub(crate) mod admission;
mod authority;
mod chain;
mod change;
pub(crate) mod proof;
mod submit;
pub use proof::AuthorityPolicy;
mod operation;
mod proposal;
mod sessions;

type Key = (u32, u64);

#[derive(Debug)]
struct Row {
    version: u32,
    created_at: i64,
    // Tombstones retain the last version and prevent ID reuse.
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
    replay: admission::ReplayWindow,
    policy: Option<AuthorityPolicy>,
    anchor: Option<BlockReference>,
    last_write_time: i64,
    head: Option<StreamHead>,
    rows: BTreeMap<Key, Row>,
    incoming: BTreeSet<(Key, Key)>,
    claims: BTreeSet<(proposal::Claim, Key)>,
}

type Undo = Vec<(Key, Option<Row>)>;

impl CoreVerifier {
    /// A write sees earlier writes in the block. All its new records are
    /// visible together for reference and uniqueness checks. On failure
    /// restore only the rows touched since the start of the frame.
    pub fn apply(&mut self, frame: &CoreStreamFrame) -> Result<()> {
        if self.through.checked_add(1) != Some(frame.block_seq) {
            return Err(Error::Chain("non-contiguous core history"));
        }
        let writes = self.head.as_ref().map_or(0, |h| h.write_seq);
        if writes.checked_add(frame.events.len() as u64) != Some(frame.core_head.write_seq)
            || frame.events.is_empty() && self.head.as_ref().is_some_and(|h| h != &frame.core_head)
        {
            return Err(Error::Chain("inconsistent core head"));
        }
        if let Some(p) = &self.policy {
            self.verify_frame(p, frame)?;
        }
        let proofs = if self.policy.is_some() {
            self.fresh_proofs(frame)?
        } else {
            BTreeMap::new()
        };
        let mut undo = vec![];
        if let Err(error) = self.apply_events(frame, &mut undo, false) {
            for (key, old) in undo.into_iter().rev() {
                self.replace(key, old);
            }
            return Err(error);
        }
        if self.policy.is_some() {
            // A reported-only frame has no authenticated core timestamp.
            if !frame.events.is_empty() {
                self.replay.advance(frame.time, proofs);
            }
            self.finish_frame(frame);
        }
        self.through = frame.block_seq;
        self.head = Some(frame.core_head.clone());
        Ok(())
    }

    fn apply_events(
        &mut self,
        frame: &CoreStreamFrame,
        undo: &mut Undo,
        primary: bool,
    ) -> Result<()> {
        let strict = self
            .policy
            .as_ref()
            .filter(|p| primary && !p.verify_invites)
            .map(|p| AuthorityPolicy {
                verify_invites: true,
                ..p.clone()
            });
        for (i, event) in frame.events.iter().enumerate() {
            operation::shape(event)?;
            if let Some(p) = strict.as_ref().or(self.policy.as_ref())
                && (matches!(
                    event.header.operation_id,
                    crate::control::APPLY_CONTROL | cluster::ACQUIRE_CUSTODY
                ) || self.control(frame.epoch)?.policy.write_trust
                    == WriteTrust::VerifiedWrites)
            {
                self.authenticate(p, frame, i)?;
            }
            self.event(event, frame.time, undo)?;
        }
        if self.policy.is_some() {
            self.check_control_members(frame.epoch)?;
            if frame.block_seq == 1
                && (self.control(1)?.policy.write_trust == WriteTrust::VerifiedWrites
                    || self.rows.contains_key(&(ROOT_KEY, 1)))
            {
                self.check_root()?;
            }
        }
        Ok(())
    }

    fn event(&mut self, event: &CoreEvent, time: i64, undo: &mut Undo) -> Result<()> {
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
            let row = self.change(event, m, &undo[first..], time)?;
            undo.push((key, self.replace(key, Some(row))));
            if op == system::SCHEDULE_INSTANCES {
                self.check_row(key, None, &BTreeSet::new())?;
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
                self.check_row(*key, old.as_ref().and_then(|r| r.value.as_ref()), &creates)?;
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

/// Whether an event holds the mutations its operation makes.
pub fn shape(event: &CoreEvent) -> Result<()> {
    operation::shape(event)
}
