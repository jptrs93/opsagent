//! One committer per engine thread. The shared appender receives only framed
//! bytes. Prepared MatDB records and caller replies stay on this thread.
use crate::replica::{Replicate, Replication, receipt_digest};
use crate::{Engine, Error, Proposal, Result, hold, law, writer::Sealed};
use ::control::{leader, leadership_epoch, standbys};
use blocklog::{Appender, Durable, Notices, Record, TenantId};
use datamodel::{
    block::Block,
    block_codec::{decode_block, encode_block},
    entities::core::{ControlWrite, NonEmptyBytes},
};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, mpsc},
    thread,
};
type Receipt = (TenantId, Result<NonEmptyBytes>);

/// Version 5 introduces request nonces, canonical write proof commitments
/// and the entity encodings in the same release. Upgrade v4 offline.
pub const BLOCK_VERSION: u16 = 5;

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
    for event in &block.writes {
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
            "attach a recovered tenant once, before leader startup"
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
        if let Some((route, key)) = &tenant.replica
            && !standbys(&writer.verified().state).any(|p| {
                p.signing_key.public_key == key.0 && writer.bound_node(p.id) == Some(route.node)
            })
        {
            return Err(Error::Host(
                "replace the durability peer before removing it",
            ));
        }
        // Check the configured signer before appending, including the first
        // seal after a promotion. A retired target cannot receive this block.
        let sealed = writer.seal(sign)?;
        let b = &sealed.block;
        crate::control::verify_seal(
            sealed.control.as_ref().unwrap_or_else(|| writer.verified()),
            b.epoch,
            &crate::control::reference(b.block_seq.0, &b.seal),
            crate::control::replaces_leader(b),
            &b.seal.signature,
        )?;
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
        let control = engine.control().ok_or(Error::Denied)?;
        let standby = standbys(&control.state)
            .find(|p| engine.bound_node(p.id) == Some(route.node))
            .ok_or(Error::Denied)?;
        let key = NonEmptyBytes(standby.signing_key.public_key.clone());
        self.tenants.get_mut(&id).unwrap().replica = Some((route, key));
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
        control_seq: u32,
        write: &ControlWrite,
    ) -> Result<Engine> {
        let engine = self.ready(&id).ok_or(Error::Busy)?;
        let current = engine.control().ok_or(Error::Denied)?;
        let next = ::control::accept(
            current,
            control_seq,
            &write.changes,
            &write.signatures,
            crate::control::verify_signing_key,
        )?;
        let Some(resume_from) = ::control::resume_from(&write.changes) else {
            return Err(Error::Law(&law::CONTROL_WRITE_LEADERSHIP));
        };
        hold(
            engine.block_reference().as_ref() == Some(resume_from),
            &law::CONTROL_WRITE_LEADERSHIP,
        )?;
        if leader(&next.state).id == leader(&current.state).id {
            return Err(Error::Denied);
        }
        let epoch = u64::from(leadership_epoch(&current.state));
        self.tenants.get_mut(&id).unwrap().engine.sync()?;
        self.appender.reader.fence(&id, epoch)?;
        let mut engine = self.detach(&id);
        engine.scheduler = None;
        Ok(engine)
    }

    fn accept(&mut self, notice: Durable) -> Result<Committed<R>> {
        let tenant = self.tenants.get_mut(&notice.tenant).unwrap();
        let (sealed, replies, record_bytes) = *tenant.in_flight.take().unwrap();
        let Sealed {
            block,
            groups,
            control,
        } = sealed;
        assert_eq!(notice.seq, block.block_seq.0);
        self.outstanding -= 1;
        let changes = changes(&tenant.engine, &block);
        tenant.engine.publish(&block, groups, control)?;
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

    /// Recovery under the control sequence: the cluster ID is the pinned
    /// one, the leader of the committed state sealed the head and each
    /// later block is authenticated before it is replayed.
    pub fn recover_controlled(&mut self, log: &blocklog::Reader, id: TenantId) -> Result<()> {
        if self.head().is_some() {
            hold(
                self.verified().cluster_id == id,
                &law::CONTROL_WRITE_COMMITMENT,
            )?;
            self.verify_head_seal()?;
        }
        self.recover(log, id, |e, id, b| {
            if e.head().is_some_and(|h| h.block_seq == b.block_seq) {
                Ok(())
            } else {
                e.authenticate(id, b)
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
            let block = read_block(log, id, seq)?;
            verify(self, &id, &block)?;
            if seq == anchor {
                self.catch_up([&block])?;
                self.replay = restore_requests(log, id, block)?;
            } else {
                self.replay(&block)?;
            }
        }
        Ok(())
    }
}

fn read_block(log: &blocklog::Reader, id: TenantId, seq: u64) -> Result<Block> {
    let record = log.get(id, seq)?;
    if record.version() != BLOCK_VERSION {
        return Err(Error::Chain("unsupported tenant block version"));
    }
    let block = decode_block(record.payload())?;
    if block.block_seq.0 != seq {
        return Err(Error::Chain("outer header and block sequence disagree"));
    }
    Ok(block)
}

/// Walk the recent suffix backwards from the authenticated MatDB anchor.
/// An altered header or omitted request would change a stream hash.
fn restore_requests(
    log: &blocklog::Reader,
    id: TenantId,
    mut block: Block,
) -> Result<crate::verifier::admission::ReplayWindow> {
    use crate::verifier::admission::{REQUEST_WINDOW, ReplayWindow, committed_marker};
    use datamodel::block_codec::{CORE_TAG, REPORTED_TAG, history_hash};

    let mut window = ReplayWindow::default();
    let at = block.time;
    loop {
        let seq = block.block_seq.0;
        let previous = if seq > 1 {
            Some(read_block(log, id, seq - 1)?)
        } else {
            None
        };
        if previous.as_ref().is_some_and(|b| b.time > block.time) {
            return Err(Error::Chain("block time went backwards"));
        }
        let first = previous.as_ref().map_or(0, |b| b.seal.write_seq);
        if first.checked_add(block.writes.len() as u64) != Some(block.seal.write_seq) {
            return Err(Error::Chain("non-contiguous write sequence"));
        }
        for (field, head, prior) in [
            (
                CORE_TAG,
                &block.seal.core,
                previous.as_ref().map(|b| &b.seal.core),
            ),
            (
                REPORTED_TAG,
                &block.seal.reported,
                previous.as_ref().map(|b| &b.seal.reported),
            ),
        ] {
            let before = prior.map_or([0; 32], |p| p.hash);
            let hash = history_hash(
                &before,
                field,
                seq,
                block.time,
                block.seal.write_seq,
                &block.writes,
            );
            if hash != head.hash {
                return Err(Error::Chain("request history diverges from stream head"));
            }
        }
        window.advance(at, block.writes.iter().filter_map(committed_marker));
        let Some(prev) = previous else { break };
        // Authenticate the boundary block before trusting its time.
        if at.saturating_sub(block.time) > REQUEST_WINDOW {
            window.recovered_from(block.time);
            break;
        }
        block = prev;
    }
    Ok(window)
}
