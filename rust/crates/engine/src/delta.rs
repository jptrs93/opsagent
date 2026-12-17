//! Entity versions and tentative ID allocation for a single operation.
//! Each specialist index owns the corresponding provisional keys.
use crate::{
    AssetEntry, Entity, EntityRecord, Error, LawIndexes, Result, VaultEntry, WriteContext,
    series::*,
};
use datamodel::{
    block::MutationHeader,
    entities::core::{DeploymentName, FileName, Label, SpaceNumber},
};
use std::collections::BTreeMap;

/// Reads see the proposed operation, then accepted operations in this
/// block, then the durable or unsynced committed root.
#[derive(Debug)]
pub struct View<'a> {
    pub(crate) open: &'a WriteContext<'a>,
    pub(crate) operation: &'a Delta,
}

#[derive(Debug)]
pub(crate) struct Item {
    pub header: MutationHeader,
    pub before: Option<Entity>,
    pub value: Option<Entity>,
}

#[derive(Debug, Default)]
pub(crate) struct Delta {
    pub items: Vec<Item>,
    pub last: BTreeMap<(u32, u64), usize>,
    pub next: BTreeMap<u32, u64>,
}

impl Delta {
    pub(crate) fn affects(&self, series: &[u32]) -> bool {
        series
            .iter()
            .any(|&s| self.last.range((s, 0)..=(s, u64::MAX)).next().is_some())
    }
}

impl View<'_> {
    pub fn latest<T: EntityRecord>(&self, id: u64) -> Result<Option<T>> {
        if let Some(&pos) = self.operation.last.get(&(T::TYPE as u32, id)) {
            return Ok(self.operation.items[pos]
                .value
                .as_ref()
                .map(|v| T::borrow(v).clone()));
        }
        Ok(self.open.latest::<T>(id)?.and_then(|v| v.value))
    }

    pub(crate) fn require<T: EntityRecord>(&self, id: u64) -> Result<T> {
        self.latest(id)?.ok_or(Error::Missing {
            series: T::TYPE as u32,
            id,
        })
    }

    pub(crate) fn pinned<T: EntityRecord>(&self, id: u64, version: u32) -> Result<T> {
        let s = T::TYPE as u32;
        let value = if let Some(item) = self.operation.items.iter().find(|i| {
            let h = &i.header;
            (h.entity_type, h.entity_id, h.version) == (s, id, version)
        }) {
            item.value.as_ref().map(|v| T::borrow(v).clone())
        } else {
            self.open.version::<T>(id, version)?.and_then(|v| v.value)
        };
        value.ok_or(Error::Missing { series: s, id })
    }

    pub fn exists(&self, s: u32, id: u64) -> bool {
        if let Some(&pos) = self.operation.last.get(&(s, id)) {
            return self.operation.items[pos].value.is_some();
        }
        self.open.exists(s, id)
    }

    pub(crate) fn current_version<T: EntityRecord>(&self, id: u64) -> Result<Option<u32>> {
        if let Some(&pos) = self.operation.last.get(&(T::TYPE as u32, id)) {
            return Ok(Some(self.operation.items[pos].header.version));
        }
        Ok(self
            .open
            .latest::<T>(id)?
            .map(|v| v.metadata.authorship.version.0))
    }

    pub(crate) fn laws(&self) -> &LawIndexes {
        &self.open.engine.indexes().laws
    }
    pub fn deployment_owner(&self, space: SpaceNumber, name: &DeploymentName) -> Option<u64> {
        self.laws().deployments.names.owner(space, name)
    }
    pub fn space(&self, name: &Label) -> Option<u64> {
        self.laws().names.space(name)
    }
    pub fn vault_entry(
        &self,
        key: &(Option<SpaceNumber>, Option<u64>, FileName),
    ) -> Option<VaultEntry> {
        self.laws().files.vault_entry(key)
    }
    pub fn asset_entry(&self, key: &(SpaceNumber, Option<u64>, FileName)) -> Option<AssetEntry> {
        self.laws().files.asset_entry(key)
    }
    pub(crate) fn directory(&self, s: u32, id: u64) -> Option<(SpaceNumber, Option<u64>)> {
        let files = &self.laws().files;
        if s == VAULT_DIRECTORY {
            files.vault_parent(id)
        } else {
            files.asset_parent(id)
        }
    }
    pub fn referring_to(&self, s: u32, id: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.laws().referring_to(s, id)
    }
}
