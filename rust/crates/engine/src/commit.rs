//! One committer per engine thread. The shared appender receives only framed
//! bytes. Prepared MatDB records and caller replies stay on this thread.
use crate::replica::{Replicate, Replication, receipt_digest};
use crate::{Engine, Error, Proposal, Result, writer::Sealed};
use blocklog::{Appender, Durable, Notices, Record, TenantId};
use datamodel::{
    block::Block,
    block_codec::{decode_block, encode_block},
    entities::core::NonEmptyBytes,
};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, mpsc},
    thread,
};
type Receipt = (TenantId, Result<NonEmptyBytes>);

// Version 4 records the epoch's write policy and allows unsigned seals.
pub(crate) const BLOCK_VERSION: u16 = 4;

/// The log record of a sealed block.
pub fn record(id: TenantId, block: &Block) -> io::Result<Record> {
    Record::encode(id, block.block_seq.0, BLOCK_VERSION, |out| {
        encode_block(block, out)
    })
}

#[derive(Debug)]
struct Tenant<R> {
    engine: Engine,
    replica: Option<(Replication, NonEmptyBytes)>,
    in_flight: Option<Box<(Sealed, R, u64)>>,
}

/// R holds the application's replies for one turn, including any rejections
/// that depended on earlier tentative writes in that turn.
#[derive(Debug)]
pub struct Committer<R> {
    appender: Appender,
    tenants: BTreeMap<TenantId, Tenant<R>>,
    notices: Notices,
    outstanding: usize,
    replies: (mpsc::Sender<Receipt>, mpsc::Receiver<Receipt>),
}

#[derive(Debug)]
pub struct Committed<R> {
    pub tenant: TenantId,
    pub block: Block,
    pub changes: EntityChanges,
    pub record_bytes: u64,
    pub replies: R,
}

/// Changes by series and entity ID. Multiple mutations of one
/// entity produce one transition. The block retains the intermediate events.
pub type EntityChanges = BTreeMap<u32, BTreeMap<u64, EntityChange>>;

#[derive(Debug, PartialEq, Eq)]
pub struct EntityChange {
    pub previous: Option<u32>,
    pub version: u32,
    pub deleted: bool,
}

fn changes(engine: &Engine, block: &Block) -> EntityChanges {
    let entities = &engine.indexes().entities;
    let mut result = EntityChanges::new();
    for stream in block.core.iter().chain(&block.reported) {
        for event in &stream.events {
            for mutation in &event.mutations {
                let h = &mutation.header;
                let key = (h.entity_type, h.entity_id);
                result.entry(h.entity_type).or_default().insert(
                    h.entity_id,
                    EntityChange {
                        previous: entities.versions.get(&key).copied(),
                        version: h.version,
                        deleted: h.kind == datamodel::block::MutationKind::Delete,
                    },
                );
            }
        }
    }
    result
}

impl<R> Committer<R> {
    pub fn new(appender: Appender) -> Self {
        Self {
            appender,
            tenants: BTreeMap::new(),
            notices: Notices::default(),
            outstanding: 0,
            replies: mpsc::channel(),
        }
    }

    /// The host assigns each tenant to one thread. Authenticate the anchor
    /// and subsequent blocks before making this engine available for startup.
    pub fn attach(
        &mut self,
        id: TenantId,
        mut engine: Engine,
        verify: impl FnMut(&TenantId, &Block) -> Result<()>,
    ) -> Result<()> {
        assert!(
            !self.tenants.contains_key(&id) && engine.scheduler.is_none(),
            "attach a recovered tenant once, before primary startup"
        );
        engine.recover_log(&self.appender.reader, id, verify)?;
        if let Some(head) = engine.head()
            && self.appender.reader.fenced(&id, head.epoch)?
        {
            return Err(Error::Chain("local writer retired for this epoch"));
        }
        self.tenants.insert(
            id,
            Tenant {
                engine,
                in_flight: None,
                replica: None,
            },
        );
        Ok(())
    }

    pub fn log_size(&self, id: &TenantId) -> u64 {
        self.appender.reader.record_bytes(id)
    }

    /// A busy tenant queues incoming work in the host. Other tenants can run.
    pub fn ready(&self, id: &TenantId) -> Option<&Engine> {
        let tenant = &self.tenants[id];
        (tenant.in_flight.is_none() && !tenant.engine.recovery_required).then_some(&tenant.engine)
    }

    /// Process the host's currently ready batch and seal immediately. Only
    /// a turn without writes returns its replies here. Otherwise take them
    /// from the matching completion after log sync and MatDB application.
    pub fn run(
        &mut self,
        id: TenantId,
        work: impl FnOnce(&mut Engine) -> Result<R>,
        sign: impl FnOnce(&Proposal) -> io::Result<NonEmptyBytes>,
    ) -> Result<Option<R>> {
        let tenant = self.tenants.get_mut(&id).unwrap();
        assert!(
            tenant.in_flight.is_none(),
            "queue work until this tenant is ready"
        );
        // A turn-level error abandons the entire batch. Individual refusals
        // the host wants to return alongside successes belong in R.
        let replies = work(&mut tenant.engine).inspect_err(|_| tenant.engine.discard())?;
        let Some(mut writer) = tenant.engine.pending_writer()? else {
            return Ok(Some(replies));
        };
        // Check the configured signer before appending, including the first
        // seal after a promotion. A retired target cannot receive this block.
        let control = writer
            .view()
            .latest::<datamodel::entities::core::ControlRecord>(writer.epoch)?;
        let sealed = writer.seal(sign)?;
        if let Some(record) = control {
            let s = record.statement;
            if let Some((route, key)) = &tenant.replica
                && !s
                    .standbys
                    .iter()
                    .any(|m| m.node_id == route.node && m.signing_public_key == *key)
            {
                return Err(Error::Host(
                    "replace the durability peer before removing it",
                ));
            }
            let b = &sealed.block;
            crate::control::verify_seal(
                &s,
                &id,
                &crate::control::reference(b.epoch, b.block_seq, &b.seal),
                &b.seal.signature,
            )?;
        }
        let record = record(id, &sealed.block)?;
        let size = record.encoded_len() as u64;
        self.appender.submit(record, &self.notices)?;
        writer.submitted();
        tenant.in_flight = Some(Box::new((sealed, replies, size)));
        self.outstanding += 1;
        Ok(None)
    }

    /// Configure after catch-up, between blocks. There is no automatic
    /// fallback to local durability when this peer disconnects.
    pub fn require_replica(&mut self, id: TenantId, route: Replication) -> Result<()> {
        let engine = self.ready(&id).ok_or(Error::Busy)?;
        let control = engine.control()?.ok_or(Error::Denied)?;
        let member = control
            .statement
            .standbys
            .into_iter()
            .find(|m| m.node_id == route.node)
            .ok_or(Error::Denied)?;
        self.tenants.get_mut(&id).unwrap().replica = Some((route, member.signing_public_key));
        Ok(())
    }

    /// Consume local and remote completions without blocking another tenant.
    pub fn try_accept(&mut self) -> Result<Option<Committed<R>>> {
        while let Some(notice) = self.notices.try_recv() {
            let t = &self.tenants[&notice.tenant];
            let Some((route, _)) = &t.replica else {
                return self.accept(notice).map(Some);
            };
            let block = &t.in_flight.as_ref().unwrap().0.block;
            route
                .sender
                .send(Replicate {
                    tenant: notice.tenant,
                    node: route.node,
                    block: Arc::new(block.clone()),
                    reply: Some(self.replies.0.clone()),
                    owner: thread::current(),
                })
                .map_err(|_| Error::Unavailable)?;
        }
        if let Ok((id, signature)) = self.replies.1.try_recv() {
            let t = &self.tenants[&id];
            let (route, key) = t.replica.as_ref().unwrap();
            let block = &t.in_flight.as_ref().unwrap().0.block;
            crate::control::verify(key, &receipt_digest(&id, route.node, block), &signature?)?;
            return self
                .accept(Durable {
                    tenant: id,
                    seq: block.block_seq.0,
                })
                .map(Some);
        }
        Ok(None)
    }

    pub fn wait(&mut self) -> Result<Option<Committed<R>>> {
        if self.outstanding == 0 {
            return Ok(None);
        }
        loop {
            if let Some(done) = self.try_accept()? {
                return Ok(Some(done));
            }
            thread::park();
        }
    }

    /// Called only after admission stops and all accepted turns have drained.
    pub fn retire(
        &mut self,
        id: TenantId,
        decision: &datamodel::entities::core::ControlRecord,
    ) -> Result<Engine> {
        let engine = self.ready(&id).ok_or(Error::Busy)?;
        let current = engine.control()?.ok_or(Error::Denied)?.statement;
        engine.check_successor(&id, Some(&current), decision)?;
        if !current.standbys.contains(&decision.statement.leader) {
            return Err(Error::Denied);
        }
        let epoch = current.sequence.0;
        self.tenants.get_mut(&id).unwrap().engine.sync()?;
        self.appender.reader.fence(&id, epoch)?;
        let mut engine = self.detach(&id);
        engine.scheduler = None;
        Ok(engine)
    }

    fn accept(&mut self, notice: Durable) -> Result<Committed<R>> {
        let tenant = self.tenants.get_mut(&notice.tenant).unwrap();
        let (Sealed { block, groups }, replies, record_bytes) = *tenant.in_flight.take().unwrap();
        assert_eq!(notice.seq, block.block_seq.0);
        self.outstanding -= 1;
        let changes = changes(&tenant.engine, &block);
        tenant.engine.publish(&block, groups)?;
        Ok(Committed {
            tenant: notice.tenant,
            changes,
            record_bytes,
            block,
            replies,
        })
    }

    /// Drain completions before detaching a tenant for shutdown or handoff.
    pub fn detach(&mut self, id: &TenantId) -> Engine {
        assert!(self.tenants[id].in_flight.is_none());
        self.tenants.remove(id).unwrap().engine
    }
}

impl Engine {
    /// Authenticate the anchor and replay the durable tail. During offline
    /// recovery a fresh engine checks both stream heads from genesis.
    pub fn recover_log(
        &mut self,
        log: &blocklog::Reader,
        id: TenantId,
        mut verify: impl FnMut(&TenantId, &Block) -> Result<()>,
    ) -> Result<()> {
        self.recover(log, id, |_, id, b| verify(id, b))
    }

    pub fn recover_controlled(&mut self, log: &blocklog::Reader, id: TenantId) -> Result<()> {
        self.recover_history(log, id, crate::control::ControlVerification::Required)
    }

    pub fn recover_history(
        &mut self,
        log: &blocklog::Reader,
        id: TenantId,
        mode: crate::control::ControlVerification,
    ) -> Result<()> {
        if let Some(head) = self.head() {
            let mut prior = None;
            for epoch in 1..=head.epoch {
                let record = self
                    .latest::<datamodel::entities::core::ControlRecord>(epoch)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Chain("missing control record"))?;
                datamodel::control::verify_history(
                    &id,
                    prior.as_ref(),
                    &record,
                    mode,
                    |key, hash, sig| crate::control::verify(key, hash, sig).is_ok(),
                )
                .map_err(Error::Chain)?;
                prior = Some(record.statement);
            }
            crate::control::verify_seal(
                &prior.ok_or(Error::Chain("missing control genesis"))?,
                &id,
                &self.block_reference().unwrap(),
                &head.seal.signature,
            )?;
        }
        self.recover(log, id, |e, id, b| {
            if e.head().is_some_and(|h| h.block_seq == b.block_seq) {
                Ok(())
            } else {
                e.authenticate_history(id, b, mode)
            }
        })
    }

    fn recover(
        &mut self,
        log: &blocklog::Reader,
        id: TenantId,
        mut verify: impl FnMut(&Engine, &TenantId, &Block) -> Result<()>,
    ) -> Result<()> {
        let head = log.head(&id);
        let anchor = self.head().map_or(0, |b| b.block_seq.0);
        if anchor > head {
            return Err(Error::Chain("MatDB is ahead of the block log"));
        }
        for seq in anchor.max(1)..=head {
            let record = log.get(id, seq)?;
            if record.version() != BLOCK_VERSION {
                return Err(Error::Chain("unsupported tenant block version"));
            }
            let block = decode_block(record.payload())?;
            if block.block_seq.0 != seq {
                return Err(Error::Chain("outer header and block sequence disagree"));
            }
            verify(self, &id, &block)?;
            if seq == anchor {
                self.catch_up([&block])?;
            } else {
                self.replay(&block)?;
            }
        }
        Ok(())
    }
}
