use crate::buffer::{Kind, SLOT, WriteBuffer, writable};
use crate::chunk_index;
use crate::error::Error;
use crate::pages::{
    chunk_index::ChunkIndexPage,
    root_slot::RootSlotParts,
    sealed_chunk_roots::{ChunkRoot, ChunkRootParts, ROOTS, SealedChunkRootsPage},
    series_root::{INLINE, MAX_FACTS, OPEN_DEAD, QueryIndexFacts, SeriesRootPage},
};
use crate::record::{self, Record};
use crate::series::{self, Orphans};
use crate::state::MatState;
use crate::write_ordered::{self, Writer};
use crate::{ChunkReader, Database, Indexes, KeyIndexes, ResolvedChanges, number_range};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, btree_map::Entry};
use std::sync::Arc;

/// One operation per exact key. Adds introduce new keys. Patches replace
/// the entire value of an existing key. Prunes remove existing keys.
#[derive(Debug, Default)]
pub struct Changes<'a> {
    pub adds: &'a [(&'a [u8], &'a [u8])],
    pub prunes: &'a [&'a [u8]],
    pub patches: &'a [(&'a [u8], &'a [u8])],
}

#[derive(Debug, Default)]
pub struct Removed {
    pub pruned: Vec<Record>,
    pub patched: Vec<Record>,
}

#[derive(Debug)]
pub struct Write<'a, I = KeyIndexes> {
    pub indexes: &'a mut I,
    pub state: &'a mut MatState,
    pub(crate) pending: BTreeMap<u32, Pending>,
    // None removes the persisted root. An empty fact block still has a root.
    query_indexes: BTreeMap<u32, Option<Vec<u8>>>,
}

#[derive(Debug, Default)]
pub(crate) struct Pending {
    adds: Vec<Record>,
    removed: Removed,
    // Sorted by record number, with the framed byte length of each removal.
    deaths: Vec<(u64, u64)>,
    facts: Option<Vec<u8>>,
    pub rewrites: BTreeMap<u64, Vec<Record>>,
}

#[derive(Debug, Default)]
struct Update {
    root: u32,
    retired: Vec<u32>,
    leaves: BTreeMap<u32, Vec<u32>>,
    added: Vec<u32>,
    before: Vec<ChunkReader>,
    after: Vec<u64>,
}

impl MatState {
    // Query index roots are private to the index. Their old file pages
    // remain reachable from the durable slot until the next sync.
    fn retire_index_page(&mut self, n: u32) {
        if let Some(page) = self.cache.pages.remove(&n) {
            self.pool.recycle(page);
        }
        if self.cache.unwritten.remove(&n) {
            self.free.free(&[n]);
        } else {
            self.retired_index_pages.push(n);
        }
    }

    fn remove_query_index(&mut self, id: u32) {
        let Some(tree) = self.query_index_series.remove(&id) else {
            return;
        };
        let root = SeriesRootPage::<_>::on(&self.cache.pages[&tree.page]);
        let mut indexes: Vec<_> = root.index_pages().iter().collect();
        self.retired_index_pages.extend(root.open_pages().iter());
        self.retire_index_page(tree.page);
        while let Some(n) = indexes.pop() {
            let index = ChunkIndexPage {
                bytes: &self.cache.pages[&n],
            };
            indexes.extend(index.index_pages().iter());
            self.retire_index_page(n);
        }
        for n in tree.leaves.into_values() {
            let page = SealedChunkRootsPage {
                bytes: &self.cache.pages[&n],
            };
            for root in page.roots() {
                self.retired_index_pages.extend(root.pages().iter());
            }
            self.retire_index_page(n);
        }
    }
}

impl<I: Indexes> Database<I> {
    pub fn begin_write(&mut self) -> Write<'_, I> {
        Write {
            state: &mut self.state,
            indexes: &mut self.indexes,
            pending: BTreeMap::new(),
            query_indexes: BTreeMap::new(),
        }
    }
}

impl<I: Indexes> Write<'_, I> {
    /// Supply all record changes for a series in one call. Results follow
    /// the input order within each list. The write retains the old records
    /// for the index callbacks at commit.
    pub fn apply(&mut self, id: u32, changes: Changes<'_>) -> Result<&Removed, Error> {
        let Entry::Vacant(slot) = self.pending.entry(id) else {
            panic!("one call per series");
        };
        let length = self.state.key_lengths[&id] as usize;
        let mut keys = HashSet::with_capacity(
            changes.adds.len() + changes.prunes.len() + changes.patches.len(),
        );
        for key in changes
            .prunes
            .iter()
            .copied()
            .chain(changes.adds.iter().chain(changes.patches).map(|&(k, _)| k))
        {
            assert_eq!(key.len(), length, "an exact key of the series");
            assert!(keys.insert(key), "one change per key");
        }
        let mut pending = Pending::default();
        let removing = changes
            .prunes
            .iter()
            .copied()
            .chain(changes.patches.iter().map(|&(k, _)| k));
        let mut found = HashMap::new();
        if let Some(index) = self.indexes.key(id) {
            for &(key, _) in changes.adds {
                assert!(index.find(key).next().is_none(), "an add of a new key");
            }
            let mut numbers = Vec::new();
            for key in removing.clone() {
                let (_, n) = index
                    .find(key)
                    .next()
                    .expect("a prune or patch of a held key");
                numbers.push(n);
            }
            numbers.sort_unstable();
            for record in index.read_numbers(self.state, &numbers)? {
                pending
                    .deaths
                    .push((record.number, record.framed_length() as u64));
                found.insert(*keys.get(record.key.as_slice()).unwrap(), record);
            }
        } else if !keys.is_empty() {
            // A series without a key index needs only one pass for the batch.
            for chunk in self.state.chunks(id) {
                chunk.visit(|body, dead| {
                    if !dead {
                        let (number, key, _) = record::parts(body, chunk.key_length);
                        if let Some(&key) = keys.get(key) {
                            pending
                                .deaths
                                .push((number, codec::len_prefixed_len(body.len()) as u64));
                            found.insert(key, record::decode(body, chunk.key_length));
                        }
                    }
                })?;
            }
            for &(key, _) in changes.adds {
                assert!(!found.contains_key(key), "an add of a new key");
            }
        }
        for (i, key) in removing.enumerate() {
            let record = found.remove(key).expect("a prune or patch of a held key");
            if i < changes.prunes.len() {
                pending.removed.pruned.push(record);
            } else {
                pending.removed.patched.push(record);
            }
        }
        let next = self
            .state
            .series
            .get(&id)
            .map_or(1, |_| self.state.head(id).next_number());
        for (number, &(key, bytes)) in (next..).zip(changes.adds.iter().chain(changes.patches)) {
            pending.adds.push(Record {
                number,
                key: key.to_vec(),
                bytes: bytes.to_vec(),
            });
        }
        Ok(&slot.insert(pending).removed)
    }

    pub fn facts(&self, id: u32) -> &[u8] {
        if let Some(facts) = self.pending.get(&id).and_then(|p| p.facts.as_deref()) {
            return facts;
        }
        self.state
            .series
            .get(&id)
            .map_or(&[], |_| self.state.head(id).facts_view())
    }

    pub fn set_facts(&mut self, id: u32, facts: Vec<u8>) {
        self.pending.entry(id).or_default().facts = Some(facts);
    }

    /// Stage index-owned facts in a query index root. Its ID is independent
    /// of the IDs in the source series table.
    pub fn set_query_index_facts(&mut self, id: u32, facts: Vec<u8>) {
        self.query_indexes.insert(id, Some(facts));
    }

    pub fn drop_query_index_series(&mut self, id: u32) {
        self.query_indexes.insert(id, None);
    }

    /// All fallible work precedes publication. Dropping a write leaves
    /// the committed indexes, metadata and allocator untouched.
    pub fn commit(self, facts: Vec<u8>) -> Result<u64, Error> {
        self.publish(Some(facts))
    }

    pub(crate) fn publish_checkpoints(mut self) -> Result<(), Error> {
        for index in self.indexes.all() {
            if let Some((id, facts)) = index.checkpoint() {
                self.query_indexes.insert(id, Some(facts));
            }
        }
        if !self.query_indexes.is_empty() {
            self.publish(None)?;
        }
        Ok(())
    }

    // A checkpoint joins the current commit without advancing its sequence.
    fn publish(self, facts: Option<Vec<u8>>) -> Result<u64, Error> {
        let state = self.state;
        let extra = self
            .pending
            .keys()
            .filter(|id| !state.series.contains_key(id))
            .count();
        let mut index_count = state.query_index_series.len();
        for (&id, change) in &self.query_indexes {
            let present = state.query_index_series.contains_key(&id);
            index_count -= usize::from(present);
            index_count += usize::from(change.is_some());
            if let Some(facts) = change {
                let inline = if present {
                    state.query_index_head(id).inline().len()
                } else {
                    0
                };
                if facts.len() + 4 > MAX_FACTS
                    || INLINE + inline + facts.len() + 4 > state.pool.size
                {
                    return Err(Error::Capacity("query index facts capacity"));
                }
            }
        }
        if RootSlotParts::base_length(
            state.series.len() + extra,
            index_count,
            facts.as_ref().unwrap_or(&state.facts).len(),
        ) > state.pool.size
        {
            return Err(Error::Capacity("root slot capacity"));
        }
        let mut buffer = WriteBuffer::default();
        let mut updates = BTreeMap::new();
        for (&id, pending) in &self.pending {
            match prepare(state, id, pending, &mut buffer) {
                Ok(u) => {
                    updates.insert(id, u);
                }
                Err(error) => {
                    recycle(state, buffer);
                    return Err(error);
                }
            }
        }
        let mut index_roots = Vec::new();
        for (id, change) in self.query_indexes {
            let slot = change.map(|facts| {
                let old = state.query_index_series.get(&id).map(|t| t.page);
                let mut bytes = state.pool.take(old.map(|n| &state.cache.pages[&n]));
                let mut head = SeriesRootPage::<_, QueryIndexFacts>::on(writable(&mut bytes));
                if old.is_none() {
                    head.set_next_number(1);
                }
                head.set_query_index(id, &facts);
                buffer.push(Kind::Series, bytes, old)
            });
            index_roots.push((id, slot));
        }
        let numbers = match assign(state, &mut buffer) {
            Ok(numbers) => numbers,
            Err(error) => {
                recycle(state, buffer);
                return Err(error);
            }
        };
        if let Some(facts) = facts {
            state.root_seq += 1;
            state.facts = facts;
        }
        for (id, slot) in index_roots {
            match slot {
                Some(r) => {
                    let n = numbers[(r ^ SLOT) as usize];
                    if let Some(old) = state.query_index_series.get(&id).map(|t| t.page)
                        && old != n
                    {
                        state.retire_index_page(old);
                    }
                    state.query_index_series.entry(id).or_default().page = n;
                }
                None => state.remove_query_index(id),
            }
        }
        let mut updates_for_leaves = Vec::new();
        let mut compactions = Vec::new();
        for (&id, pending) in &self.pending {
            let mut update = updates.remove(&id).unwrap();
            let tree = state.series.entry(id).or_default();
            tree.page = numbers[(update.root ^ SLOT) as usize];
            tree.records = tree.records - pending.deaths.len() as u64 + pending.adds.len() as u64;
            if !update.before.is_empty() {
                compactions.push((id, update.before, update.after));
            }
            for &old in update.leaves.keys() {
                tree.leaves.remove(&series::first(&state.cache.pages[&old]));
            }
            updates_for_leaves.push((id, update.added));
            let mut retired = Vec::new();
            for n in update.retired.drain(..) {
                if let Some(page) = state.cache.pages.remove(&n) {
                    state.pool.recycle(page);
                }
                if state.cache.unwritten.remove(&n) {
                    // A dropped reservation has never been visible on disk.
                    state.free.free(&[n]);
                } else {
                    retired.push(n);
                }
            }
            if !retired.is_empty() {
                tree.orphans.push_back(Orphans {
                    root_seq: state.root_seq,
                    pages: retired,
                });
            }
        }
        for (i, slot) in buffer.slots.into_iter().enumerate() {
            let Some(slot) = slot else {
                continue;
            };
            let n = numbers[i];
            if slot.kind == Kind::Data {
                state.unsynced.push(n, &slot.bytes);
                state.pool.recycle(slot.bytes);
            } else {
                state.cache.unwritten.insert(n);
                if let Some(previous) = state.cache.pages.insert(n, slot.bytes) {
                    // The new version inherits the previous unwritten reservation.
                    state.pool.recycle(previous);
                }
            }
        }
        // Only changed leaves need entries in the query accelerator.
        for (id, refs) in updates_for_leaves {
            let tree = state.series.get_mut(&id).unwrap();
            for r in refs {
                let n = numbers[(r ^ SLOT) as usize];
                tree.leaves.insert(series::first(&state.cache.pages[&n]), n);
            }
        }
        let mut changes = Vec::with_capacity(self.pending.len());
        for (&series, pending) in &self.pending {
            if pending.deaths.is_empty() && pending.adds.is_empty() {
                continue;
            }
            let (adds, patches) = pending
                .adds
                .split_at(pending.adds.len() - pending.removed.patched.len());
            changes.push(ResolvedChanges {
                series,
                adds,
                patches,
                prunes: &pending.removed.pruned,
                replaced: &pending.removed.patched,
            });
        }
        if !changes.is_empty() {
            for index in self.indexes.all() {
                index.apply(state, &changes);
            }
        }
        for (id, mut before, mut firsts) in compactions {
            before.sort_unstable_by_key(|chunk| number_range(chunk).0);
            firsts.sort_unstable();
            let after: Vec<_> = firsts
                .into_iter()
                .map(|n| state.holding(id, n).unwrap())
                .collect();
            for index in self.indexes.all() {
                index.compact(state, id, &before, &after);
            }
        }
        Ok(state.root_seq)
    }
}
impl Update {
    fn compact(
        &mut self,
        pool: &mut crate::PagePool,
        buffer: &mut WriteBuffer,
        chunk: ChunkReader,
        records: &[Record],
    ) -> Result<Vec<Vec<u8>>, Error> {
        self.retired.extend(chunk.pages().iter());
        self.before.push(chunk);
        let roots = Writer { pool, buffer }.compact(records)?;
        self.after
            .extend(roots.iter().map(|r| ChunkRoot::first_in(r).first_number()));
        Ok(roots)
    }
}

fn recycle(state: &mut MatState, buffer: WriteBuffer) {
    for slot in buffer.slots.into_iter().flatten() {
        state.pool.recycle(slot.bytes);
    }
}

fn assign(state: &mut MatState, buffer: &mut WriteBuffer) -> Result<Vec<u32>, Error> {
    let mut numbers = vec![0; buffer.slots.len()];
    let mut order = Vec::new();
    for (i, slot) in buffer.slots.iter().enumerate() {
        let Some(slot) = slot else {
            continue;
        };
        if let Some(n) = slot.replaces
            && state.cache.unwritten.contains(&n)
        {
            numbers[i] = n;
        } else {
            order.push(i);
        }
    }
    order.sort_by_key(|&i| buffer.slots[i].as_ref().unwrap().kind);
    let short = order.len().saturating_sub(state.free.free_count as usize);
    if short > 0 {
        let available = SLOT - state.file.page_count;
        if short > available as usize {
            return Err(Error::Capacity("31-bit page numbers"));
        }
        let grow = (short as u32).max(64).min(available);
        let count = state.file.page_count + grow;
        state
            .file
            .file
            .set_len(u64::from(count) * state.pool.size as u64)?;
        state.file.page_count = count;
        state.free.grow(grow);
    }
    let taken = state.free.take_run(order.len());
    for (&i, &n) in order.iter().zip(&taken) {
        numbers[i] = n;
    }
    buffer.resolve(&numbers);
    let data = order
        .iter()
        .map(|&i| (numbers[i], buffer.slots[i].as_ref().unwrap()))
        .take_while(|(_, s)| s.kind == Kind::Data)
        .map(|(n, s)| (n, &s.bytes));
    if let Err(err) = state.pool.write_runs(&state.file, data) {
        state.free.free(&taken);
        return Err(err.into());
    }
    Ok(numbers)
}

fn prepare(
    state: &mut MatState,
    id: u32,
    pending: &Pending,
    buffer: &mut WriteBuffer,
) -> Result<Update, Error> {
    let old = state.series.get(&id).map(|tree| tree.page);
    let mut bytes = state.pool.take(old.map(|p| &state.cache.pages[&p]));
    let mut head = SeriesRootPage::<_>::on(writable(&mut bytes));
    if old.is_none() {
        head.set_key_length(state.key_lengths[&id]);
        head.set_next_number(1);
    }
    let facts = pending.facts.as_deref().unwrap_or_else(|| {
        old.map_or(&[], |n| {
            SeriesRootPage::<_>::on(&state.cache.pages[&n][..]).facts_view()
        })
    });
    if facts.len() > MAX_FACTS || facts.len() + INLINE > state.pool.size {
        return Err(Error::Capacity("series facts capacity"));
    }
    let mut update = Update::default();
    let start = buffer.slots.len();
    let first = head.open_first_number();
    let sealed = if first == 0 {
        pending.deaths.len()
    } else {
        pending.deaths.partition_point(|&(n, _)| n < first)
    };
    let deaths = &pending.deaths[sealed..];
    let mut appended = Vec::new();
    if first != 0 {
        if let Some(records) = pending.rewrites.get(&first) {
            let reader = state.holding(id, first).unwrap();
            head.clear_open();
            appended = update.compact(&mut state.pool, buffer, reader, records)?;
        } else if deaths.len() as u64 == head.open_records() {
            update.retired.extend(head.open_pages().iter());
            head.clear_open();
        } else if deaths.len() + head.open_dead().len() > OPEN_DEAD {
            // Seal the open chunk before its fixed dead-number array overflows.
            let mut roots = Writer {
                pool: &mut state.pool,
                buffer,
            }
            .append(&state.file, &mut head, &[], facts, true)?;
            let root = ChunkRoot::first_in(&roots[0]);
            if root.bytes.len() + ROOTS + 8 * deaths.len() <= state.pool.size {
                roots[0] = with_deaths(root, deaths, state.pool.size)?;
                appended = roots;
            } else {
                let reader = state.holding(id, first).unwrap();
                let mut records = reader.read_all()?;
                records.retain(|r| deaths.binary_search_by_key(&r.number, |&(n, _)| n).is_err());
                for i in start..buffer.slots.len() {
                    buffer.discard(SLOT | i as u32, &mut state.pool);
                }
                appended = update.compact(&mut state.pool, buffer, reader, &records)?;
            }
        } else {
            for &(n, bytes) in deaths {
                head.mark_open_dead(n, bytes);
            }
        }
    }
    let new = Writer {
        pool: &mut state.pool,
        buffer,
    }
    .append(&state.file, &mut head, &pending.adds, facts, false)?;
    appended.extend(new);

    // Locate only the leaves affected by this batch. A moved root carries
    // its data references with it, including private slots.
    let mut affected = BTreeSet::new();
    if let Some(tree) = state.series.get(&id) {
        for n in pending.deaths[..sealed]
            .iter()
            .map(|(n, _)| n)
            .chain(pending.rewrites.keys().filter(|&&n| n != first))
        {
            let (_, page) = tree.leaves.range(..=*n).next_back().unwrap();
            affected.insert(*page);
        }
        if !appended.is_empty()
            && let Some((_, &last)) = tree.leaves.last_key_value()
        {
            let leaf = SealedChunkRootsPage {
                bytes: &state.cache.pages[&last],
            };
            if leaf.used() + appended[0].len() <= state.pool.size / 2 || affected.contains(&last) {
                affected.insert(last);
            }
        }
        let last = tree.leaves.last_key_value().map(|(_, n)| *n);
        let mut edits = BTreeMap::new();
        let mut shrunk = Vec::new();
        for page in affected {
            let leaf = SealedChunkRootsPage {
                bytes: Arc::clone(&state.cache.pages[&page]),
            };
            let mut roots = Vec::new();
            let mut old_bytes = 0;
            for root in leaf.roots() {
                old_bytes += root.bytes.len();
                let from = root.first_number();
                let killed = &pending.deaths[pending.deaths.partition_point(|&(n, _)| n < from)
                    ..pending
                        .deaths
                        .partition_point(|&(n, _)| n <= root.last_number())];
                if let Some(records) = pending.rewrites.get(&from) {
                    let reader = state.holding(id, from).unwrap();
                    roots.extend(update.compact(&mut state.pool, buffer, reader, records)?);
                } else if killed.is_empty() {
                    roots.push(root.bytes.to_vec());
                } else if killed.len() == root.records() as usize {
                    update.retired.extend(root.pages().iter());
                } else if root.bytes.len() + ROOTS + 8 * killed.len() > state.pool.size {
                    let reader = state.holding(id, from).unwrap();
                    let mut records = reader.read_all()?;
                    records
                        .retain(|r| killed.binary_search_by_key(&r.number, |&(n, _)| n).is_err());
                    roots.extend(update.compact(&mut state.pool, buffer, reader, &records)?);
                } else {
                    roots.push(with_deaths(root, killed, state.pool.size)?);
                }
            }
            if Some(page) == last {
                roots.append(&mut appended);
            }
            if roots.iter().map(Vec::len).sum::<usize>() < old_bytes {
                shrunk.push(leaf.root(0).first_number());
            }
            edits.insert(page, roots);
        }
        merge_leaves(state, tree, &mut edits, &shrunk);
        for (page, roots) in edits {
            let refs = pack(&mut state.pool, buffer, &roots, Some(page));
            if refs.is_empty() {
                update.retired.push(page);
            }
            update.added.extend_from_slice(&refs);
            update.leaves.insert(page, refs);
        }
    }
    let extra = pack(&mut state.pool, buffer, &appended, None);
    update.added.extend_from_slice(&extra);
    if !extra.is_empty() || !update.leaves.is_empty() {
        let mut editor = chunk_index::Editor {
            cache: &state.cache,
            pool: &mut state.pool,
            buffer,
            retired: &mut update.retired,
            changes: &update.leaves,
        };
        editor.update(&mut head, &extra);
    }
    update.root = buffer.push(Kind::Series, bytes, old);
    for slot in buffer.slots[start..].iter().flatten() {
        if let Some(n) = slot.replaces
            && !state.cache.unwritten.contains(&n)
        {
            update.retired.push(n);
        }
    }
    Ok(update)
}

// Use the record order in the tree, including neighbours across index
// pages. Decide against the final contents of both leaves in this batch.
fn merge_leaves(
    state: &MatState,
    tree: &series::SeriesTree,
    edits: &mut BTreeMap<u32, Vec<Vec<u8>>>,
    shrunk: &[u64],
) {
    use std::ops::Bound::{Excluded, Unbounded};
    let limit = chunk_index::merge_limit(state.pool.size - ROOTS);
    let leaf = |n| SealedChunkRootsPage {
        bytes: &state.cache.pages[&n][..],
    };
    for &first in shrunk {
        let page = tree.leaves[&first];
        let size = edits[&page].iter().map(Vec::len).sum::<usize>();
        if size == 0 || size >= limit {
            continue;
        }
        // A single batch may have removed entire pages between survivors.
        let present = |(_, n): &(&u64, &u32)| edits.get(*n).is_none_or(|roots| !roots.is_empty());
        let left = tree.leaves.range(..first).rfind(present);
        let right = tree
            .leaves
            .range((Excluded(first), Unbounded))
            .find(present);
        for (&key, &other) in [left, right].into_iter().flatten() {
            let used = match edits.get(&other) {
                Some(roots) => roots.iter().map(Vec::len).sum(),
                None => leaf(other).used() - ROOTS,
            };
            if size + used > limit {
                continue;
            }
            let mut neighbour = edits
                .insert(other, Vec::new())
                .unwrap_or_else(|| leaf(other).roots().map(|r| r.bytes.to_vec()).collect());
            let roots = edits.get_mut(&page).unwrap();
            if key < first {
                std::mem::swap(roots, &mut neighbour);
            }
            roots.append(&mut neighbour);
            break;
        }
    }
}

fn with_deaths(root: ChunkRoot<'_>, killed: &[(u64, u64)], size: usize) -> Result<Vec<u8>, Error> {
    let mut dead: Vec<_> = root
        .dead()
        .iter()
        .chain(killed.iter().map(|&(n, _)| n))
        .collect();
    dead.sort_unstable();
    write_ordered::encode_root(
        &ChunkRootParts {
            first_number: root.first_number(),
            last_number: root.last_number(),
            records: root.records() - killed.len() as u32,
            byte_length: root.byte_length(),
            dead_bytes: root.dead_bytes() + killed.iter().map(|&(_, len)| len).sum::<u64>(),
            scheme: root.scheme_id(),
            pages: &root.pages().iter().collect::<Vec<_>>(),
            facts: root.facts_bytes(),
            dead: &dead,
        },
        size,
    )
}

fn pack(
    pool: &mut crate::PagePool,
    buffer: &mut WriteBuffer,
    mut roots: &[Vec<u8>],
    mut replaces: Option<u32>,
) -> Vec<u32> {
    let mut refs = Vec::new();
    let capacity = pool.size - ROOTS;
    let repack = replaces.is_some();
    let mut remaining: usize = roots.iter().map(Vec::len).sum();
    while !roots.is_empty() {
        // Fresh leaves reserve space for future deaths. When an existing
        // leaf overflows, divide its bytes as evenly as whole roots allow
        // so repeated growth does not push off one root at a time.
        let target = if repack {
            let pages = remaining.div_ceil(capacity);
            remaining.div_ceil(pages)
        } else {
            pool.size / 2 - ROOTS
        };
        let mut count = 1;
        let mut used = roots[0].len();
        while used < target && count < roots.len() {
            let end = used + roots[count].len();
            if end > capacity || (end > target && !repack) {
                break;
            }
            if end.abs_diff(target) >= target - used {
                break;
            }
            used = end;
            count += 1;
        }

        let (group, rest) = roots.split_at(count);
        let mut bytes = pool.take(None);
        SealedChunkRootsPage {
            bytes: writable(&mut bytes),
        }
        .write_roots(group);
        refs.push(buffer.push(Kind::Sealed, bytes, replaces.take()));
        roots = rest;
        remaining -= used;
    }
    refs
}
