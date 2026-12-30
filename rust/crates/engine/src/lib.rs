#![doc = include_str!("../README.md")]

pub mod archive;
pub mod assets;
mod authorisation;
pub mod cluster;
mod commit;
pub mod control;
pub mod custody;
mod delta;
mod deployments;
mod entity_index;
mod error;
mod history;
pub mod hosting;
mod ingress;
mod laws;
pub mod observability;
mod operations;
mod operators;
mod permissions;
mod policies;
mod query;
mod references;
mod replay;
pub mod replica;
pub mod resources;
pub mod series;
pub mod sources;
mod staging;
mod store;
pub mod submission;
mod validation;
pub mod verifier;
mod writer;

pub use commit::{BLOCK_VERSION, Committed, Committer, EntityChange, EntityChanges, record};
pub use datamodel::operations::{Change, Entity, EntityRecord, EntityType, EntityView, Mutation};
pub(crate) use datamodel::wire::MalformedReason as Form;
pub use datamodel::{laws as law, wire::OperationRule as Rule};
pub use delta::View;
pub use deployments::pins as deployment_pins;
pub use deployments::{DeploymentNames, Deployments};
pub use entity_index::EntityIndex;
pub use error::{Error, Result};
pub(crate) use error::{body, hold, permit};
pub use history::{
    DeletedDeployment, DeletedFilter, DeletedPage, DeploymentChange, DeploymentChanges,
};
pub use hosting::public_origin;
pub use ingress::{ingress_pins, publish_addresses, publishes};
pub use laws::{Access, AssetEntry, Files, LawIndexes, Names, Reports, VaultEntry};
pub use permissions::{Caller, Identity, Permissions, account, builtin, root};
pub use policies::can_run;
pub use query::{Query, QueryReply};
pub use references::{References, settings as settings_pins};
pub use series::series;
pub use store::{Engine, Version};
pub use writer::{BlockLog, Operation, Proposal, WriteContext};

use datamodel::{
    Record as _, materialised::WriteMetadata, storage::Element, views::core::DeploymentView,
};
use matstate::{
    Error as StorageError, Index, Indexes, KeyIndex, KeyIndexes, MatState, Record, ResolvedChanges,
    SeriesSpec,
};
use std::cmp::Reverse;

/// The value laws of an entity and the laws of its change from the version
/// before it. A test of another crate calls this.
#[doc(hidden)]
pub fn check_value(value: &Entity, before: Option<&Entity>) -> Result<()> {
    validation::validate_value(&value.into(), before.map(Into::into).as_ref())
}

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
    pub entities: EntityIndex,
    pub drains: std::collections::BTreeMap<u64, datamodel::materialised::Acceptance>,
    read_error: Option<StorageError>,
}

impl Default for TenantIndexes {
    fn default() -> Self {
        Self {
            keys: matstate::key_indexes(&series()),
            laws: LawIndexes::default(),
            entities: EntityIndex::default(),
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

    fn insert(
        &mut self,
        state: &MatState,
        series: u32,
        record: &Record,
    ) -> std::result::Result<(), StorageError> {
        let (metadata, body) = store::element(&record.bytes).expect("stored element");
        let entity = id(&record.key);
        let version = u32::from_be_bytes(record.key[8..].try_into().unwrap());
        self.entities.versions.insert((series, entity), version);
        if series == series::CUSTODIAN_PAIR {
            // Pair claims survive retirement. A tombstone carries no
            // points, so recover the immutable record during index rebuild.
            let created;
            let bytes = if let Some(bytes) = body {
                bytes
            } else {
                created = self.version(state, series, entity, 1)?.unwrap();
                &created.value.as_ref().unwrap().0
            };
            let pair = datamodel::views::core::CustodianPairView::trusted_ref(bytes)
                .expect("stored custodian pair");
            self.laws
                .pair_points
                .insert((pair.key_id(), pair.custodian_point()));
        }
        if let Some(bytes) = body {
            self.stage_stored(series, entity, metadata, bytes, true);
        } else {
            self.entities.deleted.insert((series, entity));
            if series == series::DEPLOYMENT {
                // The deletion has no space. Read its predecessor once, including
                // when creation and deletion were published in the same block.
                let last = self.version(state, series, entity, version - 1)?.unwrap();
                let deployment = DeploymentView::trusted_ref(&last.value.as_ref().unwrap().0)
                    .expect("stored deployment");
                let deleted = WriteMetadata::decode(metadata).expect("stored deletion");
                self.entities.deleted_deployments.insert(
                    (Reverse(deleted.acceptance.write_seq), entity),
                    deployment.unredacted().space_id().0,
                );
            }
        }
        Ok(())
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
        self.entities = EntityIndex::default();
        self.drains.clear();
        for SeriesSpec { id: series, .. } in series() {
            let keys = self.keys.get_mut(&series).unwrap();
            keys.open(state)?;
            // Walk the keys in descending version order, then read just the
            // newest records in physical order, one chunk at a time.
            // Deleted deployments also need their last live space.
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
                        self.insert(state, series, &record)?;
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
    // Status rows contribute just the reference to their subject. Deployment
    // indexes use only the public fields. Never build the hidden image spec,
    // environment map or status details during index rebuild and replacement.
    fn stage_stored(&mut self, s: u32, id: u64, metadata: &[u8], bytes: &[u8], add: bool) {
        use datamodel::views::reported::*;
        use series::*;
        let source = (s, id);
        let mut edge = |target| self.laws.references.stage_edge(source, target, add);
        match s {
            INSTANCE_STATUS => edge((
                INSTANCE,
                InstanceStatusView::trusted_ref(bytes)
                    .expect("stored status")
                    .unredacted()
                    .instance_id(),
            )),
            NODE_OBSERVED_STATUS => edge((
                NODE,
                NodeObservedStatusView::trusted_ref(bytes)
                    .expect("stored observation")
                    .unredacted()
                    .node_id(),
            )),
            NODE_REPORTED_STATUS => edge((
                NODE,
                NodeReportedStatusView::trusted_ref(bytes)
                    .expect("stored report")
                    .unredacted()
                    .node_id(),
            )),
            DEPLOYMENT => {
                let d = DeploymentView::trusted_ref(bytes).expect("stored deployment");
                let public = d.unredacted();
                self.laws.deployments.stage_deployment(&public, add);
                references::deployment(&public, edge);
            }
            _ => {
                let v = EntityView::trusted(s, bytes.to_vec().into()).expect("stored entity");
                if let EntityView::Instance(i) = &v {
                    let placement = (i.deployment().deployment_id(), id);
                    if add {
                        if i.state() == datamodel::entities::core::InstanceTarget::RunDraining {
                            let meta =
                                WriteMetadata::decode(metadata).expect("stored instance metadata");
                            self.drains.insert(id, meta.acceptance);
                        }
                        self.entities.instances.insert(placement);
                    } else {
                        self.drains.remove(&id);
                        self.entities.instances.remove(&placement);
                    }
                }
                self.laws.stage_mutation(&v, add);
            }
        }
    }

    fn release(&mut self, s: u32, record: &Record) {
        let (metadata, body) = store::element(&record.bytes).expect("stored element");
        self.stage_stored(
            s,
            id(&record.key),
            metadata,
            body.expect("updates follow a live version"),
            false,
        );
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
                if self.entities.versions.get(&subject) == Some(&version) {
                    self.entities.versions.remove(&subject);
                    if !self.entities.deleted.remove(&subject) {
                        self.release(s, record);
                    } else if s == series::DEPLOYMENT {
                        let row = Element::decode(&record.bytes).expect("stored deletion");
                        let deleted =
                            WriteMetadata::decode(&row.metadata.0).expect("stored deletion");
                        self.entities
                            .deleted_deployments
                            .remove(&(Reverse(deleted.acceptance.write_seq), subject.1));
                    }
                }
            }
            for record in change.adds {
                let entity = id(&record.key);
                let (_, last) = self.keys[&s].find(&record.key[..8]).next_back().unwrap();
                if record.number != last {
                    continue;
                }
                // The entity index still points at the version preceding this batch.
                if let Some(&version) = self.entities.versions.get(&(s, entity)) {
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
            self.insert(state, s, r)?;
        }
        self.laws.apply_committed();
        Ok(())
    }
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod tests;
