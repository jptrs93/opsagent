//! Disposable indexes for distribution. Only a published engine is a source.
//! The unit of replacement is a source entity, the unit of delivery a path.
pub mod authorisation;
mod counts;
mod entities;
mod node;
mod render;
mod viewer;

pub use entities::EntityScope;
pub use node::{EntityReplay, ProjectionCursor};
pub use node::{NodeForest, NodeFrame, NodeLeaf, NodePublication, StoreReset};
pub use viewer::Scope;

use datamodel::{
    entities::core::*,
    projections::Wrapper,
    views::ViewRecord,
    wire::{CoreStateLeafValue as C, ReportedStateLeafValue as R},
};
use engine::{Engine, EntityChanges, EntityRecord, Result, series::*};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Source = (u32, u64);
type Pin = (u32, u64, PositiveU32);
type Path = Vec<u64>;

#[derive(Default, Debug, PartialEq, Eq)]
struct Branch {
    core: BTreeMap<Path, Box<C>>,
    reported: BTreeMap<Path, Box<R>>,
    pins: BTreeSet<Pin>,
}

/// Parents shared by several source entities exist while any child remains.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Parent {
    Host(String),
    Space(u64),
    Deployment(u64, u64),
    Sessions(u64),
}

impl Branch {
    fn core(&mut self, path: Path, v: C) {
        self.core.insert(path, Box::new(v));
    }
    fn report(&mut self, path: Path, v: R) {
        self.reported.insert(path, Box::new(v));
    }

    fn parents(&self) -> Vec<Parent> {
        if let Some((path, leaf)) = self.core.first_key_value() {
            match (path.as_slice(), leaf.as_ref()) {
                ([4, user, ..], _) => return vec![Parent::Sessions(*user)],
                (_, C::AcmeIssuanceAttemptWrapper(w)) => {
                    return vec![Parent::Host(w.value.hostname.0.clone())];
                }
                _ => {}
            }
        }
        if let Some((path, _)) = self.reported.first_key_value()
            && let [1, s, 2, d, ..] = path.as_slice()
        {
            return vec![Parent::Space(*s), Parent::Deployment(*s, *d)];
        }
        vec![]
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Forest {
    branches: BTreeMap<Source, Branch>,
    parents: BTreeMap<Parent, usize>,
    pins: BTreeMap<Pin, usize>,
    counts: counts::Counts,
    assigned: BTreeMap<u64, BTreeSet<u64>>,
}

/// The replaced branches survive only while subscribers consume this commit.
/// Unchanged branches are shared across both scopes.
#[derive(Debug, Default)]
pub struct Delta {
    before: BTreeMap<Source, Branch>,
    parents: BTreeMap<Parent, bool>,
    pub rescope: bool,
}

fn hostname_key(host: &str) -> u64 {
    u64::from_be_bytes(Sha256::digest(host.as_bytes())[..8].try_into().unwrap())
}

fn current<T: EntityRecord>(e: &Engine, id: u64) -> Result<Wrapper<T>> {
    let v = e.latest::<T>(id)?.unwrap();
    Ok(Wrapper {
        metadata: v.metadata,
        value: v.value.unwrap(),
    })
}

// For a live entity consulted only to compute another leaf or count.
fn current_view<T: EntityRecord + ViewRecord>(e: &Engine, id: u64) -> Result<T::View> {
    Ok(e.latest_view::<T>(id)?.unwrap().value.unwrap())
}

impl Forest {
    pub fn build(engine: &Engine) -> Result<Self> {
        let mut forest = Self::default();
        forest.refresh(engine, engine.indexes().entities.versions.keys().copied())?;
        Ok(forest)
    }

    pub fn apply(&mut self, engine: &Engine, changes: &EntityChanges) -> Result<Delta> {
        self.refresh(
            engine,
            changes
                .iter()
                .flat_map(|(&s, ids)| ids.keys().map(move |&id| (s, id))),
        )
    }

    fn refresh(&mut self, e: &Engine, changed: impl Iterator<Item = Source>) -> Result<Delta> {
        let mut delta = Delta::default();
        let mut subjects = BTreeSet::new();
        let mut values = BTreeSet::new();
        let mut count_keys = BTreeSet::new();
        let index = &e.indexes().entities;
        for (s, id) in changed {
            if s == ASSET_CONTENT {
                continue;
            }
            delta.rescope |= matches!(
                s,
                CLUSTER_GRANT
                    | SPACE_GRANT
                    | CLUSTER_GRANT_TEMPLATE
                    | SPACE_GRANT_TEMPLATE
                    | SOURCE
                    | DOMAIN_ALLOCATION
                    | SPACE_SERVICE_ACCOUNT
                    | CLUSTER_SERVICE_ACCOUNT
                    | SPACE
                    | NODE
                    | CONTROL_WRITE
                    | NODE_ACCESS_POLICY
                    | DEPLOYMENT
                    | INGRESS
                    | NETWORK_POLICY
            );
            count_keys.insert((s, id));
            match s {
                USER_PROFILE => {
                    subjects.insert((USER, id));
                }
                SECRET | PLAIN_VALUE | ASSET | SOURCE => {
                    values.insert((s, id));
                }
                INSTANCE => {
                    if index.live(INSTANCE, id) {
                        let dep = current_view::<Instance>(e, id)?
                            .deployment()
                            .deployment_id();
                        subjects.insert((DEPLOYMENT, dep));
                        if index.live(INSTANCE_STATUS, id) {
                            subjects.insert((INSTANCE_STATUS, id));
                            count_keys.insert((INSTANCE_STATUS, id));
                        }
                    }
                    subjects.insert((s, id));
                }
                DEPLOYMENT => {
                    subjects.insert((s, id));
                    if !index.live(s, id) {
                        for i in index.instances_of(id) {
                            count_keys.insert((INSTANCE, i));
                            if index.live(INSTANCE_STATUS, i) {
                                count_keys.insert((INSTANCE_STATUS, i));
                            }
                        }
                    }
                }
                _ => {
                    subjects.insert((s, id));
                }
            }
        }
        for key in subjects {
            let new = render::branch(e, key)?;
            let old = self.branches.get(&key);
            let empty = BTreeSet::new();
            let previous = old.map_or(&empty, |b| &b.pins);
            for pin in previous.difference(&new.pins) {
                let n = self.pins.get_mut(pin).unwrap();
                *n -= 1;
                if *n == 0 {
                    self.pins.remove(pin);
                    values.insert((pin.0, pin.1));
                }
            }
            for &pin in new.pins.difference(previous) {
                let n = self.pins.entry(pin).or_default();
                *n += 1;
                if *n == 1 {
                    values.insert((pin.0, pin.1));
                }
            }
            if key.0 == DEPLOYMENT {
                count_keys.insert(key);
            }
            self.replace(&mut delta, key, new);
        }
        for key in values {
            let mut versions: BTreeSet<_> = self
                .pins
                .range((key.0, key.1, PositiveU32(0))..=(key.0, key.1, PositiveU32(u32::MAX)))
                .map(|(p, _)| p.2.0)
                .collect();
            let new = if index.live(key.0, key.1) {
                versions.insert(index.versions[&key]);
                render::values(e, key, versions)?
            } else {
                Branch::default()
            };
            self.replace(&mut delta, key, new);
            count_keys.insert(key);
        }
        for (s, branch) in self.counts.update(e, count_keys, &self.pins)? {
            // Series zero is private to the forest and owns count leaves.
            self.replace(&mut delta, (0, u64::from(s)), branch);
        }
        Ok(delta)
    }

    fn replace(&mut self, delta: &mut Delta, key: Source, new: Branch) {
        let old = self.branches.remove(&key).unwrap_or_default();
        if old != new {
            if key.0 == INSTANCE {
                self.reassign(key.1, &old, &new);
            }
            let previous = old.parents();
            let next = new.parents();
            if previous != next {
                for p in previous {
                    let n = self.parents.get_mut(&p).unwrap();
                    *n -= 1;
                    if *n == 0 {
                        self.parents.remove(&p);
                        delta.parents.entry(p).or_insert(true);
                    }
                }
                for p in next {
                    let n = self.parents.entry(p.clone()).or_default();
                    *n += 1;
                    if *n == 1 {
                        delta.parents.entry(p).or_insert(false);
                    }
                }
            }
            delta.before.insert(key, old);
        }
        if !new.core.is_empty() || !new.reported.is_empty() {
            self.branches.insert(key, new);
        }
    }
}

#[cfg(test)]
mod tests;
