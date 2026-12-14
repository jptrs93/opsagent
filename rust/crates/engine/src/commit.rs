//! One committer per engine thread. The shared appender receives only framed
//! bytes. Prepared MatDB records and caller replies stay on this thread.
use crate::{Engine, Error, Proposal, Result, writer::Sealed};
use blocklog::{Appender, Durable, Notices, Record, TenantId};
use datamodel::{
    block::Block,
    block_codec::{decode_block, encode_block},
    entities::core::NonEmptyBytes,
};
use std::{collections::BTreeMap, io};

const VERSION: u16 = 0;

#[derive(Debug)]
struct Tenant<R> {
    engine: Engine,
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
        if self.tenants.contains_key(&id) || engine.scheduler.is_some() {
            return Err(Error::Invalid(
                "attach a recovered tenant once, before primary startup",
            ));
        }
        engine.recover_log(&self.appender.reader, id, verify)?;
        self.tenants.insert(
            id,
            Tenant {
                engine,
                in_flight: None,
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
        let sealed = writer.seal(sign)?;
        let record = Record::encode(id, sealed.block.block_seq.0, VERSION, |out| {
            encode_block(&sealed.block, out)
        })?;
        let size = record.encoded_len() as u64;
        self.appender.submit(record, &self.notices)?;
        writer.submitted();
        tenant.in_flight = Some(Box::new((sealed, replies, size)));
        self.outstanding += 1;
        Ok(None)
    }

    /// The appender unparks the submitting thread once per sync group.
    /// Drain notices before parking the engine thread again.
    pub fn try_accept(&mut self) -> Result<Option<Committed<R>>> {
        self.notices
            .try_recv()
            .map(|notice| self.accept(notice))
            .transpose()
    }

    /// For an idle writer or graceful shutdown. Returns None when drained.
    pub fn wait(&mut self) -> Result<Option<Committed<R>>> {
        if self.outstanding == 0 {
            return Ok(None);
        }
        let notice = self.notices.recv();
        self.accept(notice).map(Some)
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
        let head = log.head(&id);
        let anchor = self.head().map_or(0, |b| b.block_seq.0);
        if anchor > head {
            return Err(Error::Chain("MatDB is ahead of the block log"));
        }
        for seq in anchor.max(1)..=head {
            let record = log.get(id, seq)?;
            if record.version() != VERSION {
                return Err(Error::Chain("unsupported tenant block version"));
            }
            let block = decode_block(record.payload())?;
            if block.block_seq.0 != seq {
                return Err(Error::Chain("outer header and block sequence disagree"));
            }
            verify(&id, &block)?;
            if seq == anchor {
                self.catch_up([&block])?;
            } else {
                self.replay(&block)?;
            }
        }
        Ok(())
    }
}
