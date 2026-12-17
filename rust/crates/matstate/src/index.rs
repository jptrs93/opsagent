use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use crate::{ChunkReader, Error, MatState, Record, number_range, numbers_of, record};

/// Maintenance is common to all indexes. Query methods belong to each
/// concrete implementation and can use the complete committed state.
pub trait Index {
    /// Load or rebuild from the sources when the database is opened or created.
    fn open(&mut self, state: &MatState) -> Result<(), Error>;

    /// Called once after publication with all record changes in series ID order.
    fn apply(&mut self, state: &MatState, batch: &[ResolvedChanges<'_>]);

    /// Every index sees the chunks replaced in a series and their successors.
    /// These readers are valid during the callback. The inputs can include
    /// records removed by this commit when a full dead list forced a rewrite.
    fn compact(
        &mut self,
        _state: &MatState,
        _series: u32,
        _before: &[ChunkReader],
        _after: &[ChunkReader],
    ) {
    }

    /// Supply the query index ID and root facts when recovery requires
    /// a snapshot at this sync, or when the index elects to save one.
    fn checkpoint(&self) -> Option<(u32, Vec<u8>)> {
        None
    }

    /// Called on every index after successful sync. Advance the durable
    /// position only if this index supplied a checkpoint.
    fn synced(&mut self) {}
}

/// New and old records in input order. Each patch replaces the record
/// at the corresponding position in `replaced`.
#[derive(Debug)]
pub struct ResolvedChanges<'a> {
    pub series: u32,
    pub adds: &'a [Record],
    pub prunes: &'a [Record],
    pub patches: &'a [Record],
    pub replaced: &'a [Record],
}

/// Implement this on a struct with named, concrete index fields.
pub trait Indexes {
    fn all(&mut self) -> impl Iterator<Item = &mut dyn Index>;

    /// Without a key index the writer resolves the batch by scanning the series.
    fn key(&self, _series: u32) -> Option<&KeyIndex> {
        None
    }
}

pub type KeyIndexes = BTreeMap<u32, KeyIndex>;

impl Indexes for KeyIndexes {
    fn all(&mut self) -> impl Iterator<Item = &mut dyn Index> {
        self.values_mut().map(|index| index as &mut dyn Index)
    }

    fn key(&self, series: u32) -> Option<&KeyIndex> {
        self.get(&series)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyIndex {
    pub series: u32,
    pub entries: BTreeSet<Box<[u8]>>,
}

impl Index for KeyIndex {
    fn open(&mut self, state: &MatState) -> Result<(), Error> {
        let count = state.series.get(&self.series).map_or(0, |s| s.records);
        let mut entries = Vec::with_capacity(count as usize);
        for chunk in state.chunks(self.series) {
            chunk.visit(|body, dead| {
                if !dead {
                    let (number, key, _) = record::parts(body, chunk.key_length);
                    entries.push(entry(key, number));
                }
            })?;
        }
        entries.sort_unstable();
        self.entries = entries.into_iter().collect();
        Ok(())
    }

    fn apply(&mut self, _state: &MatState, batch: &[ResolvedChanges<'_>]) {
        let Ok(i) = batch.binary_search_by_key(&self.series, |c| c.series) else {
            return;
        };
        let changes = &batch[i];
        for old in changes.prunes.iter().chain(changes.replaced) {
            self.entries.remove(&entry(&old.key, old.number));
        }
        for new in changes.adds.iter().chain(changes.patches) {
            self.entries.insert(entry(&new.key, new.number));
        }
    }
}

impl KeyIndex {
    /// Matching keys and record numbers in lexicographic key order.
    pub fn find<'a>(
        &'a self,
        prefix: &[u8],
    ) -> impl DoubleEndedIterator<Item = (&'a [u8], u64)> + use<'a> {
        with_prefix(&self.entries, prefix)
    }

    /// Look up one exact series key.
    pub fn get(&self, state: &MatState, key: &[u8]) -> Result<Option<Record>, Error> {
        assert_eq!(
            key.len(),
            state.key_lengths[&self.series] as usize,
            "an exact key of the series"
        );
        self.last(state, key)
    }

    /// The greatest matching key. A full key selects one record.
    pub fn last(&self, state: &MatState, prefix: &[u8]) -> Result<Option<Record>, Error> {
        let Some((_, number)) = self.find(prefix).next_back() else {
            return Ok(None);
        };
        let chunk = state
            .holding(self.series, number)
            .expect("an indexed record");
        Ok(chunk.read_range(number, number)?.pop())
    }

    /// All matches in record number order, reading each selected chunk once.
    pub fn prefix(&self, state: &MatState, prefix: &[u8]) -> Result<Vec<Record>, Error> {
        let mut numbers: Vec<_> = self.find(prefix).map(|(_, n)| n).collect();
        numbers.sort_unstable();
        self.read_numbers(state, &numbers)
    }

    /// Read a set of exact keys, visiting each selected chunk once.
    /// Missing keys are skipped. Results follow record number order.
    pub fn get_many(&self, state: &MatState, keys: &[Vec<u8>]) -> Result<Vec<Record>, Error> {
        let mut numbers = Vec::with_capacity(keys.len());
        for key in keys {
            assert_eq!(
                key.len(),
                state.key_lengths[&self.series] as usize,
                "an exact key of the series"
            );
            if let Some((_, number)) = self.find(key).next() {
                numbers.push(number);
            }
        }
        numbers.sort_unstable();
        numbers.dedup();
        self.read_numbers(state, &numbers)
    }

    pub(crate) fn read_numbers(
        &self,
        state: &MatState,
        mut numbers: &[u64],
    ) -> Result<Vec<Record>, Error> {
        let mut records = Vec::with_capacity(numbers.len());
        while let Some(&n) = numbers.first() {
            let chunk = state.holding(self.series, n).expect("an indexed record");
            let group = numbers_of(numbers, &chunk);
            records.extend(chunk.read_numbers(group)?);
            numbers = &numbers[group.len()..];
        }
        Ok(records)
    }

    /// Live records in an inclusive interval of record numbers.
    pub fn range(&self, state: &MatState, first: u64, last: u64) -> Result<Vec<Record>, Error> {
        let mut records = Vec::new();
        for chunk in state.chunks(self.series) {
            let (lo, hi) = number_range(&chunk);
            if lo > last {
                break;
            }
            if first <= hi {
                records.extend(chunk.read_range(first, last)?);
            }
        }
        Ok(records)
    }
}

const NUMBER: usize = 8;

fn entry(key: &[u8], number: u64) -> Box<[u8]> {
    [key, &number.to_be_bytes()].concat().into_boxed_slice()
}

fn parts(entry: &[u8]) -> (&[u8], u64) {
    let (key, number) = entry.split_at(entry.len() - NUMBER);
    (key, u64::from_be_bytes(number.try_into().expect("8 bytes")))
}

fn with_prefix<'a>(
    index: &'a BTreeSet<Box<[u8]>>,
    key_prefix: &[u8],
) -> impl DoubleEndedIterator<Item = (&'a [u8], u64)> + use<'a> {
    let mut after = key_prefix.to_vec();
    while let Some(last) = after.pop() {
        if last < u8::MAX {
            after.push(last + 1);
            break;
        }
    }
    let end = if after.is_empty() {
        Bound::Unbounded
    } else {
        Bound::Excluded(&after[..])
    };
    let entries = index.range::<[u8], _>((Bound::Included(key_prefix), end));
    entries.map(|entry| parts(entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(index: &BTreeSet<Box<[u8]>>, key_prefix: &[u8]) -> Vec<(Vec<u8>, u64)> {
        let entries = with_prefix(index, key_prefix);
        entries
            .map(|(key, number)| (key.to_vec(), number))
            .collect()
    }

    #[test]
    fn the_entries_of_a_prefix_are_in_the_order_of_the_key_and_then_of_the_number() {
        let entries = [
            (&[1, 0xff][..], 9),
            (&[1, 2], 300),
            (&[2, 0], 1),
            (&[1, 2], 7),
            (&[0, 5], 4),
        ];
        let index: BTreeSet<_> = entries
            .iter()
            .map(|&(key, number)| entry(key, number))
            .collect();
        let owned = |entries: &[(&[u8], u64)]| -> Vec<(Vec<u8>, u64)> {
            let entries = entries.iter().map(|&(key, number)| (key.to_vec(), number));
            entries.collect()
        };
        assert_eq!(
            found(&index, &[1]),
            owned(&[(&[1, 2], 7), (&[1, 2], 300), (&[1, 0xff], 9)])
        );
        assert_eq!(
            found(&index, &[1, 2]),
            owned(&[(&[1, 2], 7), (&[1, 2], 300)])
        );
        assert_eq!(found(&index, &[1, 0xff]), owned(&[(&[1, 0xff], 9)]));
        assert_eq!(found(&index, &[3]), []);
        assert_eq!(found(&index, &[]).len(), 5);
        assert_eq!(
            with_prefix(&index, &[1]).next_back(),
            Some((&[1, 0xff][..], 9))
        );
    }

    #[test]
    fn a_prefix_of_the_highest_bytes_has_no_end() {
        let index: BTreeSet<_> = [entry(&[0xff, 0xff], 2), entry(&[0xff, 0], 1)].into();
        assert_eq!(found(&index, &[0xff]).len(), 2);
        assert_eq!(found(&index, &[0xff, 0xff]), [(vec![0xff, 0xff], 2)]);
    }
}
