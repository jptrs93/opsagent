//! The indexes hold version numbers and parent links. Bodies are read
//! from MatDB only for the branch and versions requested.
use crate::Engine;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct EntityIndex {
    pub versions: BTreeMap<(u32, u64), u32>,
    pub deleted: BTreeSet<(u32, u64)>,
    // (newest deletion write first, deployment ID) -> immutable space ID.
    pub(crate) deleted_deployments: BTreeMap<(Reverse<u64>, u64), u64>,
    pub instances: BTreeSet<(u64, u64)>,
}

impl EntityIndex {
    pub fn live(&self, series: u32, id: u64) -> bool {
        self.versions.contains_key(&(series, id)) && !self.deleted.contains(&(series, id))
    }

    pub fn ids(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        self.versions
            .range((s, 0)..=(s, u64::MAX))
            .map(|(&(_, id), _)| id)
    }
    pub fn instances_of(&self, deployment: u64) -> impl Iterator<Item = u64> + '_ {
        self.instances
            .range((deployment, 0)..=(deployment, u64::MAX))
            .map(|&(_, id)| id)
    }
}

impl Engine {
    pub fn live(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        self.indexes()
            .entities
            .ids(s)
            .filter(move |&id| self.indexes().entities.live(s, id))
    }
}
