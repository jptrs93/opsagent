#![doc = include_str!("../README.md")]

mod delta;
mod deployments;
mod error;
mod laws;
mod operations;
mod operators;
mod policies;
mod references;
mod replay;
pub mod series;
mod staging;
mod store;
pub mod submission;
mod trees;
mod validation;
mod writer;

pub use datamodel::operations::{Entity, EntityRecord, EntityType, Mutation};
pub use delta::View;
pub use deployments::{DeploymentNames, Deployments};
pub use error::{Error, Result};
pub use laws::{Access, AssetEntry, Files, LawIndexes, Names, Reports, VaultEntry};
pub use references::References;
pub use series::series;
pub use store::{Engine, Version};
pub use trees::TreeIndex;
pub use writer::{BlockLog, OpenBlock, Operation, Proposal};

use datamodel::{Record as _, storage::Element};
use matstate::{
    Error as StorageError, Index, Indexes, KeyIndex, KeyIndexes, MatState, Record, ResolvedChanges,
    SeriesSpec,
};

pub fn key(id: u64, version: u32) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[..8].copy_from_slice(&id.to_be_bytes());
    bytes[8..].copy_from_slice(&version.to_be_bytes());
    bytes
}

fn id(key: &[u8]) -> u64 {
    u64::from_be_bytes(key[..8].try_into().unwrap())
}

/// The latest live version of each entity owns its current index entries.
#[derive(Debug)]
pub struct TenantIndexes {
    pub keys: KeyIndexes,
    pub laws: LawIndexes,
    pub trees: TreeIndex,
    pub(crate) drains: std::collections::BTreeMap<u64, datamodel::materialised::Acceptance>,
    read_error: Option<StorageError>,
}

impl Default for TenantIndexes {
    fn default() -> Self {
        Self {
            keys: matstate::key_indexes(&series()),
            laws: LawIndexes::default(),
            trees: TreeIndex::default(),
            drains: Default::default(),
            read_error: None,
        }
    }
}

impl TenantIndexes {
    /// A retained tombstone has a key but does not supply a value.
    pub fn version(
        &self,
        state: &MatState,
        series: u32,
        entity: u64,
        version: u32,
    ) -> std::result::Result<Option<Element>, StorageError> {
        Ok(self.keys[&series]
            .get(state, &key(entity, version))?
            .map(|r| Element::decode(&r.bytes).expect("stored element")))
    }

    fn insert(&mut self, series: u32, record: &Record) {
        let element = Element::decode(&record.bytes).expect("stored element");
        let entity = id(&record.key);
        let version = u32::from_be_bytes(record.key[8..].try_into().unwrap());
        self.trees.versions.insert((series, entity), version);
        if let Some(value) = element.value {
            let v = Entity::decode(series, &value.0).expect("stored entity");
            if let Entity::Instance(i) = &v {
                if i.state == datamodel::entities::core::InstanceTarget::RunDraining {
                    let meta = datamodel::materialised::WriteMetadata::decode(&element.metadata.0)
                        .expect("stored instance metadata");
                    self.drains.insert(entity, meta.acceptance);
                }
                self.trees
                    .instances
                    .insert((i.deployment.deployment_id, entity));
            }
            self.laws.stage_mutation(&v, true);
        } else {
            self.trees.deleted.insert((series, entity));
        }
    }
}

// The law indexes consume the updated key indexes. Keep their order explicit.
impl Indexes for TenantIndexes {
    fn all(&mut self) -> impl Iterator<Item = &mut dyn Index> {
        std::iter::once(self as &mut dyn Index)
    }

    fn key(&self, series: u32) -> Option<&KeyIndex> {
        self.keys.get(&series)
    }
}

impl Index for TenantIndexes {
    fn open(&mut self, state: &MatState) -> std::result::Result<(), StorageError> {
        self.laws = LawIndexes::default();
        self.trees = TreeIndex::default();
        self.drains.clear();
        for SeriesSpec { id: series, .. } in series() {
            let keys = self.keys.get_mut(&series).unwrap();
            keys.open(state)?;
            // Walk the keys in descending version order, then read just the
            // newest records in physical order, one chunk at a time.
            let mut numbers = Vec::new();
            let mut last = None;
            for (key, number) in keys.find(&[]).rev() {
                let entity = id(key);
                if last != Some(entity) {
                    numbers.push(number);
                    last = Some(entity);
                }
            }
            numbers.sort_unstable();
            for chunk in state.chunks(series) {
                let selected = matstate::numbers_of(&numbers, &chunk);
                if !selected.is_empty() {
                    for record in chunk.read_numbers(selected)? {
                        self.insert(series, &record);
                    }
                    self.laws.apply_committed();
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, state: &MatState, batch: &[ResolvedChanges<'_>]) {
        self.laws.discard_block();
        // MatDB publishes before calling indexes. Surface any failed
        // predecessor read to the writer before it accepts another block.
        if let Err(error) = self.refresh(state, batch) {
            // Drop any releases collected before the read failed.
            self.laws.discard_block();
            self.read_error = Some(error);
        }
    }
}

impl TenantIndexes {
    fn release(&mut self, s: u32, record: &Record) {
        let e = Element::decode(&record.bytes).expect("stored element");
        let value = e.value.expect("updates follow a live version");
        let old = Entity::decode(s, &value.0).expect("stored entity");
        if let Entity::Instance(i) = &old {
            self.drains.remove(&i.id);
            self.trees
                .instances
                .remove(&(i.deployment.deployment_id, i.id));
        }
        self.laws.stage_mutation(&old, false);
    }

    fn refresh(
        &mut self,
        state: &MatState,
        batch: &[ResolvedChanges<'_>],
    ) -> std::result::Result<(), StorageError> {
        let mut newest = Vec::new();
        for change in batch {
            let s = change.series;
            self.keys.get_mut(&s).unwrap().apply(state, batch);
            // Pruning history does not affect ownership. If this batch
            // also retires the current version, its body is in the batch.
            for record in change.prunes {
                let subject = (s, id(&record.key));
                let version = u32::from_be_bytes(record.key[8..].try_into().unwrap());
                if self.trees.versions.get(&subject) == Some(&version) {
                    self.trees.versions.remove(&subject);
                    if !self.trees.deleted.remove(&subject) {
                        self.release(s, record);
                    }
                }
            }
            for record in change.adds {
                let entity = id(&record.key);
                let (_, last) = self.keys[&s].find(&record.key[..8]).next_back().unwrap();
                if record.number != last {
                    continue;
                }
                // The tree still points at the version preceding this batch.
                if let Some(&version) = self.trees.versions.get(&(s, entity)) {
                    let previous = self.keys[&s]
                        .get(state, &key(entity, version))?
                        .expect("retained predecessor");
                    self.release(s, &previous);
                }
                newest.push((s, record));
            }
        }
        // This order permits swaps, including transfers across series.
        for (s, r) in newest {
            self.insert(s, r);
        }
        self.laws.apply_committed();
        Ok(())
    }
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod tests;
