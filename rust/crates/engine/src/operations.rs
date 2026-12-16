//! A writer call borrows the engine only for the duration of one operation.
//! Empty calls reserve neither the next sequence nor the block timestamp.
use crate::{BlockLog, Caller, Engine, Entity, Error, Mutation, Operation, Result, WriteContext};
use datamodel::{
    block::{Block, EventHeader, MutationHeader},
    entities::core::{SecretSealed, SpaceNumber},
};

pub(crate) use datamodel::operation_id::system;

impl Engine {
    pub fn has_pending_writes(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn write<T>(
        &mut self,
        now: i64,
        f: impl FnOnce(&mut WriteContext<'_>) -> Result<T>,
    ) -> Result<T> {
        let epoch = self
            .scheduler
            .as_ref()
            .ok_or(Error::Invalid("start the primary before writing"))?
            .epoch;
        let mut writer = self.open_block(epoch, now)?;
        if writer.engine.recheck.is_some() {
            writer
                .rebuild_operators()
                .map_err(|err| Error::Operator(Box::new(err)))?;
            // Rebuilt decisions precede this caller's proposal.
            writer.abort_on_error = false;
        }
        match f(&mut writer) {
            Err(err) if writer.abort_on_error => Err(Error::Operator(Box::new(err))),
            result => {
                writer.retain();
                result
            }
        }
    }

    /// Install the trusted initial identities and grants of an empty tenant.
    /// The host supplies their explicit IDs. No connection request can invoke this.
    pub fn bootstrap_access(&mut self, now: i64, initial: Vec<Entity>) -> Result<()> {
        if self.head().is_some()
            || initial.is_empty()
            || self.has_pending_writes() && !self.pending.as_ref().unwrap().genesis_control_only()
        {
            return Err(Error::Invalid("access bootstrap requires an empty tenant"));
        }
        self.write(now, |w| {
            if !initial.iter().all(|v| {
                matches!(
                    v,
                    Entity::User(_)
                        | Entity::UserSession(_)
                        | Entity::AuthzGrant(_)
                        | Entity::AuthzGrantTemplate(_)
                        | Entity::RootKey(_)
                        | Entity::SecretKeyslot(_)
                )
            }) {
                return Err(Error::Invalid("expected initial access records"));
            }
            let delta = w.prepare_changes(initial.into_iter().map(Mutation::Create))?;
            w.apply(
                EventHeader {
                    author_kind: datamodel::block::AuthorKind::RootKey,
                    author: 0,
                    session: None,
                    author_time: now,
                    operation_id: system::BOOTSTRAP_ACCESS,
                },
                None,
                delta,
            )?;
            Ok(())
        })
    }

    /// Install the cluster settings of a tenant that has none. A session
    /// can only update them. No connection request can invoke this.
    pub fn provision_settings(
        &mut self,
        now: i64,
        config: datamodel::entities::core::SystemConfig,
    ) -> Result<()> {
        self.write(now, |w| {
            let delta = w.prepare_changes([Mutation::Create(config.into())])?;
            w.apply(
                EventHeader {
                    author_kind: datamodel::block::AuthorKind::RootKey,
                    author: 0,
                    session: None,
                    author_time: now,
                    operation_id: system::PROVISION_SETTINGS,
                },
                None,
                delta,
            )?;
            Ok(())
        })
    }

    pub fn submit(
        &mut self,
        now: i64,
        caller: Caller,
        operation: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            if operation.header.operation_id == datamodel::operation_id::client::VIEWED_UPDATES
                && matches!(
                    operation.changes.first(),
                    Some(
                        crate::Mutation::Create(crate::Entity::AgentSigningKey(_))
                            | crate::Mutation::Update {
                                entity: crate::Entity::AgentSigningKey(_),
                                ..
                            }
                    )
                )
            {
                return w.agent_key_decision(caller, operation);
            }
            if operation.header.operation_id
                == datamodel::operation_id::client::REVOKE_SIGNING_SESSION
            {
                return w.revoke_signing_session(caller, operation);
            }
            w.submit(operation, |w, op| w.authorize(caller, op))
        })
    }

    /// Only the host opens the source ciphertext and binds it to the new ID.
    pub fn submit_secret_move(
        &mut self,
        now: i64,
        caller: Caller,
        operation: Operation,
        reseal: impl FnOnce(u64, u64, &SecretSealed) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        if operation.header.operation_id != crate::submission::SECRET_MOVE {
            return Err(Error::Invalid("expected a secret move"));
        }
        self.write(now, |w| {
            w.move_entity(operation, |w, op| w.authorize(caller, op), reseal)
        })
    }

    pub fn submit_protected(
        &mut self,
        now: i64,
        caller: Caller,
        operation: Operation,
        space: SpaceNumber,
        seal: impl FnOnce(u64) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            w.submit_value(
                operation,
                |w, op| w.authorize(caller, op),
                |id, v| {
                    if v.redacted.value.is_some() || v.unredacted.space_id != Some(space) {
                        return Err(Error::Invalid("invalid protected value placement"));
                    }
                    seal(id)
                },
            )
        })
    }

    pub fn submit_secret(
        &mut self,
        now: i64,
        caller: Caller,
        operation: Operation,
        seal: impl FnOnce(u64, &[u8]) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            w.submit_secret(operation, |w, op| w.authorize(caller, op), seal)
        })
    }

    pub(crate) fn pending_writer(&mut self) -> Result<Option<WriteContext<'_>>> {
        let Some(batch) = &self.pending else {
            return Ok(None);
        };
        let time = batch.time;
        let epoch = batch.epoch;
        self.open_block(epoch, time).map(Some)
    }

    pub fn commit(&mut self, log: &mut impl BlockLog) -> Result<Option<Block>> {
        self.pending_writer()?
            .map(|writer| writer.commit(log))
            .transpose()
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

    /// Supply releases before dispatching the next batch. Keep them until
    /// publication so a discarded batch can repeat the same decision.
    pub fn wake_with_releases(
        &mut self,
        now: i64,
        released: impl IntoIterator<Item = u64>,
    ) -> Result<()> {
        self.scheduler.as_mut().unwrap().released.extend(released);
        self.wake(now)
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
            w.sweep_draining()?;
            w.reconcile_certificates()
                .inspect_err(|_| w.abort_on_error = true)
        })
    }
}

impl WriteContext<'_> {
    pub(crate) fn primary_header(&self, operation_id: u32) -> EventHeader {
        EventHeader {
            author_kind: datamodel::block::AuthorKind::Node,
            author: self.engine.scheduler.as_ref().unwrap().primary,
            session: None,
            author_time: self.time(),
            operation_id,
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
                    .entities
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
}
