//! A writer call borrows the engine only for the duration of one operation.
//! Empty calls reserve neither the next sequence nor the block timestamp.
use crate::{BlockLog, Engine, Error, Mutation, OpenBlock, Operation, Result};
use datamodel::{
    block::{Block, EventHeader, MutationHeader},
    entities::core::SealedSecret,
};

impl Engine {
    pub fn has_pending_writes(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn write<T>(
        &mut self,
        now: i64,
        f: impl FnOnce(&mut OpenBlock<'_>) -> Result<T>,
    ) -> Result<T> {
        let epoch = self
            .scheduler
            .as_ref()
            .ok_or(Error::Invalid("start the primary before writing"))?
            .epoch;
        let mut writer = self.open_block(epoch, now)?;
        if writer.engine.recheck.is_some() {
            writer.rebuild_operators().map_err(|err| Error::Operator(Box::new(err)))?;
        }
        let result = f(&mut writer);
        if writer.aborted {
            return result.map_err(|err| Error::Operator(Box::new(err)));
        }
        writer.retain();
        result
    }

    pub fn submit(
        &mut self,
        now: i64,
        operation: Operation,
        authorize: impl FnOnce(&OpenBlock<'_>, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| w.submit(operation, authorize))
    }

    pub fn submit_secret(
        &mut self,
        now: i64,
        operation: Operation,
        authorize: impl FnOnce(&OpenBlock<'_>, &Operation) -> Result<()>,
        seal: impl FnOnce(u64, &[u8]) -> Result<SealedSecret>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| w.submit_secret(operation, authorize, seal))
    }

    pub fn operate(
        &mut self,
        now: i64,
        header: EventHeader,
        build: impl FnOnce(&OpenBlock<'_>) -> Result<Vec<Mutation>>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| w.operate(header, build))
    }

    pub fn commit(&mut self, log: &mut impl BlockLog) -> Result<Option<Block>> {
        let Some(batch) = &self.pending else {
            return Ok(None);
        };
        let time = batch.time;
        let epoch = self.scheduler.as_ref().unwrap().epoch;
        self.open_block(epoch, time)?.commit(log).map(Some)
    }

    pub fn discard(&mut self) {
        if let Some(batch) = self.pending.take() {
            self.discard_staging(batch.time);
        }
    }

    pub(crate) fn discard_staging(&mut self, now: i64) {
        self.db.indexes.laws.discard_block();
        // Rebuild transient operator decisions against the committed head.
        self.recheck = Some(now);
    }

    pub fn record_applied(&mut self, now: i64, node: u64, seq: u64) -> Result<()> {
        self.write(now, |w| w.record_applied(node, seq))
    }

    pub fn forget_node(&mut self, now: i64, node: u64) -> Result<()> {
        self.write(now, |w| w.forget_node(node))
    }

    /// Earliest absolute Unix millisecond at which the writer wants another turn.
    pub fn next_wakeup(&self) -> Option<i64> {
        let scheduler = self.scheduler.as_ref()?;
        if self.recovery_required {
            return None;
        }
        if let Some(at) = self.recheck {
            return Some(at);
        }
        [scheduler.next_wakeup(self), self.certificates.next_wakeup()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Re-evaluate due work from the current view, even for a late or stale timer.
    pub fn wake(&mut self, now: i64) -> Result<()> {
        if self.next_wakeup().is_none_or(|at| at > now) {
            return Ok(());
        }
        self.write(now, |w| {
            if w.engine
                .scheduler
                .as_ref()
                .unwrap()
                .next_wakeup(w.engine)
                .is_some_and(|at| at <= now)
            {
                w.sweep_draining()?;
            }
            w.reconcile_certificates().inspect_err(|_| w.aborted = true)
        })
    }
}

impl OpenBlock<'_> {
    pub(crate) fn primary_header(&self) -> EventHeader {
        EventHeader {
            author_kind: datamodel::block::AuthorKind::Node,
            author: self.engine.scheduler.as_ref().unwrap().primary,
            session: None,
            author_time: self.time(),
            operation_group_id: 0,
        }
    }

    pub(crate) fn rebuild_operators(&mut self) -> Result<()> {
        self.rebuild_certificates()?;
        self.schedule_all()?;
        if self.engine.scheduler.as_ref().unwrap().boot_seq + 1 == self.seq {
            self.disconnect_previous_sessions()?;
        }
        self.engine.recheck = None;
        Ok(())
    }

    pub(crate) fn next_version(&self, kind: crate::EntityType, id: u64) -> Result<u32> {
        let series = kind as u32;
        self.staged(series, id)
            .map(|v| v.metadata.authorship.version.0)
            .or_else(|| {
                self.engine
                    .indexes()
                    .trees
                    .versions
                    .get(&(series, id))
                    .copied()
            })
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Error::Invalid("version exhausted"))
    }

    pub(crate) fn put(&self, value: impl Into<crate::Entity>) -> Result<Mutation> {
        let entity = value.into();
        let version = self.next_version(entity.entity_type(), entity.id())?;
        Ok(if version == 1 {
            Mutation::Create(entity)
        } else {
            Mutation::Update { entity, version }
        })
    }

    pub(crate) fn delete(&self, entity_type: crate::EntityType, id: u64) -> Result<Mutation> {
        Ok(Mutation::Delete {
            entity_type,
            id,
            version: self.next_version(entity_type, id)?,
        })
    }

    // Consequences already selected by an operator use normal validation and
    // event recording without recursively admitting another caller operation.
    pub(crate) fn apply_primary(&mut self, changes: Vec<Mutation>) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let delta = self.prepare_changes(changes)?;
        for item in &delta.items {
            crate::validation::validate_change(item)?;
        }
        self.stage(
            self.primary_header(),
            None,
            delta,
            crate::validation::validate_proposal,
        )?;
        Ok(())
    }
}
