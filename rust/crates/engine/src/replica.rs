//! Full-stream follower. The log appender owns fsync. There is at most one
//! verified block in flight for this tenant, and no leader operators run.
use crate::{Engine, Error, Result, control};
use blocklog::{Appender, Notices, TenantId};
use datamodel::{
    block::Block,
    control::EntityVersion,
    entities::core::{ControlWrite, NonEmptyBytes},
    protocols::{ControlProposal, SubscriptionRequest, messages::ClusterSubscribe},
};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, mpsc},
    thread,
};

#[derive(Debug)]
pub struct Standby {
    pub tenant: TenantId,
    pub node: u64,
    engine: Engine,
    log: Appender,
    notices: Notices,
    pending: Option<Arc<Block>>,
    pub received: u64,
    pub durable: u64,
}

impl Standby {
    pub fn open(tenant: TenantId, node: u64, mut engine: Engine, log: Appender) -> Result<Self> {
        assert!(
            engine.scheduler.is_none(),
            "a standby takes a passive engine"
        );
        engine.recover_controlled(&log.reader, tenant)?;
        let durable = log.reader.head(&tenant);
        Ok(Self {
            tenant,
            node,
            engine,
            log,
            received: durable,
            durable,
            notices: Notices::default(),
            pending: None,
        })
    }
    pub fn engine(&self) -> &Engine {
        &self.engine
    }
    /// The same change set the committer constructs before publishing.
    pub fn changes(&self, block: &Block) -> crate::EntityChanges {
        crate::commit::changes(&self.engine, block)
    }

    pub fn core_frame(&self, sequence: u64) -> Result<datamodel::wire::CoreStreamFrame> {
        let block = crate::commit::read_block(&self.log.reader, self.tenant, sequence)?;
        Ok(datamodel::wire::CoreStreamFrame::from_block(&block))
    }

    pub fn hello(&self, software_version: String) -> SubscriptionRequest {
        SubscriptionRequest {
            delegated: false,
            software_version,
            core_through: None,
            full_through: self.engine.block_reference(),
            entities: false,
            checkpoint: None,
        }
    }
    pub fn begin(&mut self, block: Arc<Block>) -> Result<()> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.engine.authenticate(&self.tenant, &block)?;
        self.engine.verify_next(&block)?;
        let seq = block.block_seq.0;
        let record = crate::commit::record(self.tenant, &block)?;
        self.log.submit(record, &self.notices)?;
        self.pending = Some(block);
        self.received = seq;
        Ok(())
    }
    fn apply(&mut self, durable: blocklog::Durable) -> Result<()> {
        let block = self.pending.take().unwrap();
        assert_eq!(
            (durable.tenant, durable.seq),
            (self.tenant, block.block_seq.0)
        );
        self.durable = durable.seq;
        self.engine.replay(&block)
    }
    pub fn try_apply(&mut self) -> Result<bool> {
        let Some(notice) = self.notices.try_recv() else {
            return Ok(false);
        };
        self.apply(notice)?;
        Ok(true)
    }
    /// Blocking adapter for a dedicated replica or a blocking pool task.
    pub fn receive(&mut self, message: ClusterSubscribe) -> Result<()> {
        match message {
            ClusterSubscribe::Replay(batch) => {
                for block in batch.full_blocks(self.durable)? {
                    self.persist(Arc::new(block))?;
                }
                Ok(())
            }
            ClusterSubscribe::Full(block) => self.persist(block),
            ClusterSubscribe::CaughtUp(seq) if seq == self.durable && self.pending.is_none() => {
                self.engine.sync()
            }
            _ => Err(Error::Chain("unexpected full-stream message")),
        }
    }
    fn persist(&mut self, block: Arc<Block>) -> Result<()> {
        self.begin(block)?;
        let notice = self.notices.recv();
        self.apply(notice)
    }
    /// The promotion of this standby from the block it has.
    pub fn proposal(&self) -> Result<ControlProposal> {
        let seq = self.next_control_seq()?;
        let current = self.engine.verified();
        let own = ::control::standbys(&current.state)
            .find(|p| self.engine.participant_route(p.id) == self.node)
            .ok_or(Error::Denied)?;
        let mut decision = ::control::Decision::new(&current.state);
        decision.promote(own.id, self.engine.block_reference().unwrap());
        Ok(ControlProposal {
            control_seq: EntityVersion(seq),
            changes: decision.finish(),
            resume_signature: self.engine.head().unwrap().seal.signature.clone(),
        })
    }
    /// Validate this machine and all effects against the exact local head
    /// before asking the old writer to retire. Promotion repeats the check.
    pub fn check_promotion(&mut self, write: &ControlWrite, now: i64) -> Result<()> {
        let seq = self.next_control_seq()?;
        drop(
            self.engine
                .stage_promotion(now, seq, write.clone(), Some(self.node))?,
        );
        Ok(())
    }

    fn next_control_seq(&self) -> Result<u32> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.engine
            .control()
            .ok_or(Error::Unavailable)?
            .control_seq
            .checked_add(1)
            .ok_or(Error::Stale)
    }

    /// Persist the accepted decision as a standalone block before admitting
    /// writes, serving the tenant, or allowing leader operators to run.
    pub fn promote(
        self,
        write: ControlWrite,
        now: i64,
        sign: impl FnOnce(&[u8; 32]) -> NonEmptyBytes,
    ) -> Result<Engine> {
        let seq = self.next_control_seq()?;
        let id = self.tenant;
        let mut writer = crate::Committer::new(self.log);
        let previous = self.engine.verified().clone();
        writer.attach(id, self.engine, |_, b| {
            control::verify_seal(
                &previous,
                b.epoch,
                &control::reference(b.block_seq.0, &b.seal),
                control::replaces_leader(b),
                &b.seal.signature,
            )
        })?;
        writer.run(
            id,
            |e| {
                e.stage_promotion(now, seq, write, Some(self.node))?
                    .retain();
                Ok(())
            },
            |p| Ok(sign(&p.seal_digest(&id))),
        )?;
        writer.wait()?.unwrap();
        let mut engine = writer.detach(&id);
        engine.sync()?;
        Ok(engine)
    }
}

/// A separately provisioned replication route. Only the acknowledged tenant
/// is held back. The engine thread continues accepting other local syncs.
#[derive(Debug, Clone)]
pub struct Replication {
    pub principal_id: u32,
    pub sender: mpsc::Sender<Replicate>,
}

#[derive(Debug)]
pub struct Replicate {
    pub tenant: TenantId,
    pub principal_id: u32,
    pub block: Arc<Block>,
    pub(crate) reply: Option<mpsc::Sender<(TenantId, Result<NonEmptyBytes>)>>,
    pub(crate) owner: thread::Thread,
}

pub fn receipt_digest(id: &TenantId, principal_id: u32, block: &Block) -> [u8; 32] {
    let parent = control::reference(block.block_seq.0, &block.seal);
    Sha256::new()
        .chain_update(b"OpenDeploy/replica-durable/v1")
        .chain_update(principal_id.to_be_bytes())
        .chain_update(control::seal_digest(id, block.epoch, &parent))
        .finalize()
        .into()
}
impl Replicate {
    pub fn finish(mut self, result: Result<NonEmptyBytes>) {
        let _ = self.reply.take().unwrap().send((self.tenant, result));
        self.owner.unpark();
    }
    pub fn persist(self, standby: &mut Standby, sign: impl FnOnce(&[u8; 32]) -> NonEmptyBytes) {
        let result = if standby.tenant != self.tenant
            || standby.engine().member_principal(standby.node) != Some(self.principal_id)
        {
            Err(Error::Denied)
        } else {
            standby
                .receive(ClusterSubscribe::Full(self.block.clone()))
                .map(|()| {
                    sign(&receipt_digest(
                        &self.tenant,
                        self.principal_id,
                        &self.block,
                    ))
                })
        };
        self.finish(result);
    }
}
impl Drop for Replicate {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send((self.tenant, Err(Error::Unavailable)));
            self.owner.unpark();
        }
    }
}
