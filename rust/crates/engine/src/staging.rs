//! Each index records just the keys it needs. The accepted prefix belongs
//! to earlier operations in this block. The suffix is the current proposal.
use crate::{Error, Result};
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Staged<T> {
    pub entries: Vec<T>,
    accepted: usize,
}

impl<T> Default for Staged<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            accepted: 0,
        }
    }
}

impl<T> Staged<T> {
    pub(crate) fn operation(&self) -> &[T] {
        &self.entries[self.accepted..]
    }
}

pub(crate) trait Staging {
    fn accept_operation(&mut self);
    fn discard_operation(&mut self);
    fn discard_block(&mut self);
}

impl<T> Staging for Staged<T> {
    fn accept_operation(&mut self) {
        self.accepted = self.entries.len();
    }
    fn discard_operation(&mut self) {
        self.entries.truncate(self.accepted);
    }
    fn discard_block(&mut self) {
        self.entries.clear();
        self.accepted = 0;
    }
}

// A key can be released and claimed in the same operation. All releases
// are staged first, even when the mutations arrived in the opposite order.
impl<K: Eq, V: Copy> Staged<(K, Option<V>)> {
    pub(crate) fn get(&self, key: &K, committed: impl FnOnce() -> Option<V>) -> Option<V> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map_or_else(committed, |(_, v)| *v)
    }
}

impl<K: Eq + Hash, V> Staged<(K, Option<V>)> {
    pub(crate) fn apply_map(&mut self, map: &mut HashMap<K, V>) {
        for (k, v) in self.entries.drain(..) {
            update(map, k, v);
        }
    }
    /// Refuses a key that two values hold. `refusal` names the law of the
    /// key from the value that claims it and the value that holds it.
    pub(crate) fn check_unique(
        &self,
        held: impl Fn(&K) -> Option<V>,
        refusal: impl Fn(&K, &V, &V) -> Error,
    ) -> Result<()>
    where
        V: Copy,
    {
        let mut seen = HashMap::new();
        let start = self.accepted + self.operation().partition_point(|(_, v)| v.is_none());
        for (key, value) in &self.entries[start..] {
            let claim = value.as_ref().unwrap();
            let holder = seen.insert(key, *claim).or_else(|| {
                self.entries[..start]
                    .iter()
                    .rev()
                    .find(|(k, _)| k == key)
                    .map_or_else(|| held(key), |(_, v)| *v)
            });
            if let Some(holder) = holder {
                return Err(refusal(key, claim, &holder));
            }
        }
        Ok(())
    }
}

// Membership changes can repeat. Only the last change for a member is visible.
impl<K: Ord + Copy> Staged<(K, bool)> {
    pub(crate) fn range<'a>(
        &'a self,
        committed: &'a BTreeSet<K>,
        range: impl std::ops::RangeBounds<K> + Clone + 'a,
    ) -> impl Iterator<Item = K> + 'a {
        let entries = &self.entries;
        committed
            .range(range.clone())
            .filter(move |k| !entries.iter().any(|(v, _)| v == *k))
            .copied()
            .chain(
                entries
                    .iter()
                    .enumerate()
                    .filter_map(move |(pos, &(k, add))| {
                        (add && range.contains(&k)
                            && !entries[pos + 1..].iter().any(|(v, _)| *v == k))
                        .then_some(k)
                    }),
            )
    }
}

impl<K: Ord> Staged<(K, bool)> {
    pub(crate) fn apply_set(&mut self, set: &mut BTreeSet<K>) {
        for (key, add) in self.entries.drain(..) {
            if add {
                set.insert(key);
            } else {
                set.remove(&key);
            }
        }
    }
}

pub(crate) fn update<K: Hash + Eq, V>(map: &mut HashMap<K, V>, key: K, value: Option<V>) {
    if let Some(v) = value {
        assert!(map.insert(key, v).is_none(), "stored index keys are unique");
    } else {
        map.remove(&key);
    }
}
