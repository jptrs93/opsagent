use std::collections::BTreeMap;
use std::path::Path;

use datamodel::Record as _;
use datamodel::block::{Block, StreamHead};
use datamodel::entities::core::{NonEmptyBytes, PositiveU64};
use datamodel::materialised::{BlockMeta, WriteMetadata};
use datamodel::storage::{Element, EntitySeriesFacts, StateFacts};
use matstate::{Changes, Database, PageSize, Record};
use sha2::{Digest, Sha256};

use crate::{Entity, EntityRecord, Error, Result, TenantIndexes, WriteContext, key, series};

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Version<T> {
    pub metadata: WriteMetadata,
    pub value: Option<T>,
}

impl<T: EntityRecord> Version<T> {
    fn read(record: Record) -> Result<Self> {
        let e = Element::decode(&record.bytes)?;
        Ok(Self {
            metadata: WriteMetadata::decode(&e.metadata.0)?,
            value: e.value.map(|v| T::decode(&v.0)).transpose()?,
        })
    }
}

#[derive(Debug)]
pub struct Engine {
    pub(crate) replay: crate::verifier::admission::ReplayWindow,
    pub(crate) db: Database<TenantIndexes>,
    pub(crate) head: Option<BlockMeta>,
    pub(crate) recovery_required: bool,
    pub(crate) certificates: crate::operators::certificates::CertificateManager,
    pub(crate) recheck: Option<i64>,
    pub(crate) pending: Option<crate::writer::PendingBlock>,
    pub(crate) scheduler: Option<crate::operators::scheduler::Scheduler>,
}

impl Engine {
    pub fn create(path: impl AsRef<Path>, page: PageSize) -> Result<Self> {
        let db = Database::create_with_indexes(path, page, &series(), TenantIndexes::default())?;
        Ok(Self {
            db,
            head: None,
            replay: Default::default(),
            recovery_required: false,
            scheduler: None,
            certificates: Default::default(),
            recheck: None,
            pending: None,
        })
    }

    pub fn open(path: impl AsRef<Path>, page: PageSize) -> Result<Self> {
        let db = Database::open_with_indexes(path, page, &series(), TenantIndexes::default())?;
        let head = if db.state.facts.is_empty() {
            None
        } else {
            Some(StateFacts::decode(&db.state.facts)?.block)
        };
        Ok(Self {
            db,
            replay: crate::verifier::admission::ReplayWindow::from_checkpoint(
                head.as_ref().map(|h| h.time),
            ),
            head,
            recovery_required: false,
            scheduler: None,
            certificates: Default::default(),
            recheck: None,
            pending: None,
        })
    }

    pub fn head(&self) -> Option<&BlockMeta> {
        self.head.as_ref()
    }
    pub fn indexes(&self) -> &TenantIndexes {
        &self.db.indexes
    }

    pub(crate) fn open_block(&mut self, epoch: u64, time: i64) -> Result<WriteContext<'_>> {
        if self.recovery_required {
            return Err(Error::RecoveryRequired);
        }
        if self.head.as_ref().is_some_and(|h| epoch < h.epoch) {
            return Err(Error::Chain("epoch went backwards"));
        }
        Ok(WriteContext::new(self, epoch, time))
    }

    // Version continuity has already established that this entity is live.
    pub(crate) fn previous(&self, series: u32, id: u64) -> Result<Entity> {
        let r = self.db.indexes.keys[&series]
            .last(&self.db.state, &id.to_be_bytes())?
            .unwrap();
        let value = Element::decode(&r.bytes)?.value.unwrap();
        Ok(Entity::decode(series, &value.0)?)
    }

    pub fn latest<T: EntityRecord>(&self, id: u64) -> Result<Option<Version<T>>> {
        self.db.indexes.keys[&(T::TYPE as u32)]
            .last(&self.db.state, &id.to_be_bytes())?
            .map(Version::read)
            .transpose()
    }

    pub fn version<T: EntityRecord>(&self, id: u64, version: u32) -> Result<Option<Version<T>>> {
        self.db.indexes.keys[&(T::TYPE as u32)]
            .get(&self.db.state, &key(id, version))?
            .map(Version::read)
            .transpose()
    }

    pub fn history<T: EntityRecord>(&self, id: u64) -> Result<Vec<Version<T>>> {
        self.db.indexes.keys[&(T::TYPE as u32)]
            .prefix(&self.db.state, &id.to_be_bytes())?
            .into_iter()
            .map(Version::read)
            .collect()
    }

    pub fn sync(&mut self) -> Result<()> {
        if self.recovery_required {
            return Err(Error::RecoveryRequired);
        }
        self.recovery_required = true;
        self.db.sync()?;
        self.recovery_required = false;
        Ok(())
    }

    pub fn compact(
        &mut self,
        strategy: &mut dyn matstate::Strategy,
    ) -> Result<matstate::Compacted> {
        if self.recovery_required {
            return Err(Error::RecoveryRequired);
        }
        Ok(self.db.compact(strategy)?)
    }

    pub fn close(mut self) -> Result<()> {
        if self.has_pending_writes() {
            return Err(Error::Invalid(
                "commit or discard pending writes before close",
            ));
        }
        self.sync()
    }

    pub(crate) fn series_facts(&self, series: u32) -> EntitySeriesFacts {
        let state = &self.db.state;
        let bytes = state
            .series
            .get(&series)
            .map_or(&[][..], |_| state.head(series).facts_view());
        EntitySeriesFacts::decode(bytes).expect("committed series facts")
    }

    pub(crate) fn stream(&self, reported: bool) -> StreamHead {
        match &self.head {
            None => StreamHead {
                write_seq: 0,
                hash: [0; 32],
                state_root: [0; 32],
            },
            Some(h) if reported => h.seal.reported.clone(),
            Some(h) => h.seal.core.clone(),
        }
    }

    pub(crate) fn publish(&mut self, block: &Block, groups: BTreeMap<u32, Group>) -> Result<()> {
        // A failed materialisation after log acceptance requires replay.
        self.recovery_required = true;
        let mut write = self.db.begin_write();
        for (series, group) in groups {
            let adds: Vec<_> = group
                .records
                .iter()
                .map(|(k, v)| (k.as_slice(), v.as_slice()))
                .collect();
            write.apply(
                series,
                Changes {
                    adds: &adds,
                    ..Default::default()
                },
            )?;
            let mut bytes = Vec::new();
            group.facts.encode(&mut bytes);
            write.set_facts(series, bytes);
        }
        let facts = StateFacts {
            block: BlockMeta {
                block_seq: block.block_seq,
                epoch: block.epoch,
                time: block.time,
                seal: block.seal.clone(),
            },
            versions: Vec::new(),
        };
        let mut bytes = Vec::new();
        facts.encode(&mut bytes);
        write.commit(bytes)?;
        if let Some(error) = self.db.indexes.read_error.take() {
            return Err(error.into());
        }
        if let Some(scheduler) = &mut self.scheduler {
            scheduler.epoch = block.epoch;
            scheduler
                .released
                .retain(|id| self.db.indexes.drains.contains_key(id));
        }
        self.replay.advance(
            block.time,
            block
                .core
                .iter()
                .flat_map(|s| &s.events)
                .filter_map(crate::verifier::admission::committed_marker),
        );
        self.head = Some(facts.block);
        self.recovery_required = false;
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Group {
    pub facts: EntitySeriesFacts,
    pub records: Vec<([u8; 12], Vec<u8>)>,
}

impl Group {
    pub(crate) fn new(facts: EntitySeriesFacts) -> Self {
        Self {
            facts,
            records: Vec::new(),
        }
    }

    // Same provisional additive group hash as the replay benchmark.
    pub(crate) fn add(&mut self, id: u64, metadata: &WriteMetadata, value: Option<&[u8]>) {
        let version = metadata.authorship.version.0;
        let metadata = metadata.encoded();
        let mut hash = Sha256::new();
        hash.update(id.to_le_bytes());
        hash.update(version.to_le_bytes());
        hash.update(Sha256::digest(&metadata));
        hash.update(Sha256::digest(value.unwrap_or_default()));
        let sum = self
            .facts
            .group_hash
            .get_or_insert_with(|| NonEmptyBytes(vec![0; 32]));
        let mut carry = 0;
        for (byte, n) in sum.0.iter_mut().zip(hash.finalize()) {
            let total = u16::from(*byte) + u16::from(n) + carry;
            *byte = total as u8;
            carry = total >> 8;
        }
        self.facts.next_entity_id = self.facts.next_entity_id.max(Some(PositiveU64(id + 1)));
        let element = Element {
            metadata: NonEmptyBytes(metadata),
            value: value.map(|v| NonEmptyBytes(v.to_vec())),
        };
        let mut bytes = Vec::new();
        element.encode(&mut bytes);
        self.records.push((key(id, version), bytes));
    }
}
