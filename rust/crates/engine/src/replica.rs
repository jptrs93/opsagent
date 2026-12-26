//! Full-stream follower. The log appender owns fsync. There is at most one
//! verified block in flight for this tenant, and no leader operators run.
use crate::{
    Engine, Error, Result,
    control::{self, ControlInput},
};
use blocklog::{Appender, Notices, TenantId};
use datamodel::{
    block::Block,
    control::EntityVersion,
    entities::core::{ControlWrite, NonEmptyBytes},
    protocols::{ControlProposal, NodeHello, messages::Connect},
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
    pub fn hello(&self, software_version: String) -> NodeHello {
        NodeHello {
            software_version,
            cluster_protocol_version: datamodel::CLUSTER_PROTOCOL_VERSION,
            redacted_through: None,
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
    pub fn receive(&mut self, message: Connect) -> Result<()> {
        match message {
            Connect::Replay(batch) => {
                for block in batch.full_blocks(self.durable)? {
                    self.persist(Arc::new(block))?;
                }
                Ok(())
            }
            Connect::Full(block) => self.persist(block),
            Connect::CaughtUp(seq) if seq == self.durable && self.pending.is_none() => Ok(()),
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
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        let current = self.engine.control().ok_or(Error::Unavailable)?;
        let own = ::control::standbys(&current.state)
            .find(|p| self.engine.bound_node(p.id) == Some(self.node))
            .ok_or(Error::Denied)?;
        let mut decision = ::control::Decision::new(&current.state);
        decision.promote(own.id, self.engine.block_reference().unwrap());
        Ok(ControlProposal {
            control_seq: EntityVersion(current.control_seq + 1),
            changes: decision.finish(),
            resume_signature: self.engine.head().unwrap().seal.signature.clone(),
        })
    }
    /// Persist the accepted decision as a standalone block before admitting
    /// writes, serving the tenant, or allowing leader operators to run.
    pub fn promote(
        self,
        write: ControlWrite,
        now: i64,
        sign: impl FnOnce(&[u8; 32]) -> NonEmptyBytes,
    ) -> Result<Engine> {
        let proposal = self.proposal()?;
        if proposal.changes != write.changes {
            return Err(Error::Chain("promotion does not match local history"));
        }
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
        let input = ControlInput {
            nodes: vec![],
            leader: None,
            seal: None,
        };
        writer.run(
            id,
            |e| e.apply_control(now, proposal.control_seq.0, write, input),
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
    pub node: u64,
    pub sender: mpsc::Sender<Replicate>,
}

#[derive(Debug)]
pub struct Replicate {
    pub tenant: TenantId,
    pub node: u64,
    pub block: Arc<Block>,
    pub(crate) reply: Option<mpsc::Sender<(TenantId, Result<NonEmptyBytes>)>>,
    pub(crate) owner: thread::Thread,
}

pub fn receipt_digest(id: &TenantId, node: u64, block: &Block) -> [u8; 32] {
    let parent = control::reference(block.block_seq.0, &block.seal);
    Sha256::new()
        .chain_update(b"OpenDeploy/replica-durable/v1")
        .chain_update(node.to_be_bytes())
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
        let result = if standby.tenant != self.tenant || standby.node != self.node {
            Err(Error::Denied)
        } else {
            standby
                .receive(Connect::Full(self.block.clone()))
                .map(|()| sign(&receipt_digest(&self.tenant, self.node, &self.block)))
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
