use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Arc;

use crate::buffer::{Page, PageCache, PagePool};
use crate::checksum::{self, CHECKSUM};
use crate::error::{Corrupt, CorruptReason, Error};
use crate::free::FreePages;
use crate::page::{self, PageFile, PageSize, Slot};
use crate::pages::sealed_chunk_roots::Scheme;
use crate::pages::{
    chunk_index::ChunkIndexPage,
    layout,
    root_slot::{CURRENT_FORMAT, RootSlotPage, RootSlotParts, SeriesAt},
    sealed_chunk_roots::SealedChunkRootsPage,
    series_root::{QueryIndexFacts, SeriesRootPage},
    write_ordered_data::WriteOrdered,
};
use crate::query::ChunkReader;
use crate::series::SeriesTree;

#[derive(Debug)]
pub struct MatState {
    pub file: PageFile,
    pub slot: Slot,
    pub root_seq: u64,
    pub facts: Vec<u8>,
    pub key_lengths: BTreeMap<u32, u32>,
    pub series: BTreeMap<u32, SeriesTree>,
    pub query_index_series: BTreeMap<u32, SeriesTree>,
    pub(crate) retired_index_pages: Vec<u32>,
    pub free: FreePages,
    pub queries: Vec<QueryMark>,
    pub durable_root_seq: u64,
    pub unsynced: WrittenPages,
    pub pool: PagePool,
    pub cache: PageCache,
    pub root_buffer: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct WrittenPages {
    pub pages: Vec<u32>,
    pub checksum: u64,
}
impl WrittenPages {
    pub(crate) fn push(&mut self, page: u32, bytes: &[u8]) {
        self.pages.push(page);
        self.checksum = checksum::extend_checksum(self.checksum, &bytes[..CHECKSUM]);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SeriesSpec {
    pub id: u32,
    pub key_length: u32,
}
#[derive(Debug, PartialEq, Eq)]
pub struct QueryMark {
    pub series: u32,
    pub root_seq: u64,
}

impl MatState {
    fn empty(file: PageFile, table: &[SeriesSpec]) -> Self {
        let size = file.page_size.bytes() as usize;
        Self {
            free: FreePages::new(file.page_count),
            file,
            slot: Slot::B,
            root_seq: 1,
            facts: Vec::new(),
            key_lengths: table.iter().map(|s| (s.id, s.key_length)).collect(),
            series: BTreeMap::new(),
            query_index_series: BTreeMap::new(),
            retired_index_pages: Vec::new(),
            queries: vec![],
            durable_root_seq: 0,
            unsynced: WrittenPages::default(),
            pool: PagePool {
                size,
                spare: vec![],
                run: vec![],
            },
            cache: PageCache::default(),
            root_buffer: vec![0; size],
        }
    }

    pub(crate) fn create(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
    ) -> Result<Self, Error> {
        if (page_size.bytes() as usize) < crate::pages::series_root::INLINE {
            return Err(Error::Capacity("available space for the series header"));
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;
        file.set_len(2 * u64::from(page_size.bytes()))?;
        let mut state = Self::empty(
            PageFile {
                file: Arc::new(file),
                page_size,
                page_count: 2,
            },
            table,
        );
        state.sync()?;
        Ok(state)
    }

    pub(crate) fn open(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
    ) -> Result<Self, Error> {
        let file = PageFile::open(path.as_ref(), page_size)?;
        let a = read_slot(&file, Slot::A)?;
        let b = read_slot(&file, Slot::B)?;
        let (slot, bytes) = choose_root(&file, a, b)?;
        let root = RootSlotPage { bytes: &bytes };
        if root.page_size() != page_size.bytes() {
            return Err(Error::PageSize {
                opened_with: page_size.bytes(),
                root_states: root.page_size(),
            });
        }
        let mut state = Self::empty(file, table);
        state.slot = slot;
        state.root_seq = root.root_seq();
        state.durable_root_seq = root.root_seq();
        state.facts = root.facts().to_vec();
        for entry in root.series() {
            let page = state.load(entry.page)?;
            let head = SeriesRootPage::<_>::on(&page[..]);
            if state.key_lengths.get(&entry.id) != Some(&head.key_length()) {
                return Err(Error::SeriesTable {
                    series: entry.id,
                    opened_with: state.key_lengths.get(&entry.id).copied(),
                    file_states: head.key_length(),
                });
            }
            let tree = state.load_tree(entry.page, &head)?;
            state.series.insert(entry.id, tree);
        }
        for number in root.query_index_series().iter() {
            let page = state.load(number)?;
            let head = SeriesRootPage::<_, QueryIndexFacts>::on(&page[..]);
            let id = head.query_index_id();
            let tree = state.load_tree(number, &head)?;
            if state.query_index_series.insert(id, tree).is_some() {
                return Err(Corrupt {
                    page: number,
                    reason: CorruptReason::Malformed,
                }
                .into());
            }
        }
        Ok(state)
    }

    pub fn query_index_head(&self, id: u32) -> SeriesRootPage<&[u8], QueryIndexFacts> {
        SeriesRootPage::on(&self.cache.pages[&self.query_index_series[&id].page][..])
    }

    fn load_tree<F>(
        &mut self,
        page: u32,
        head: &SeriesRootPage<&[u8], F>,
    ) -> Result<SeriesTree, Error> {
        let mut tree = SeriesTree {
            page,
            records: head.open_records(),
            ..Default::default()
        };
        for n in head.open_pages().iter() {
            self.claim(n)?;
        }
        self.load_children(
            &mut tree,
            head.index_pages().iter(),
            head.root_pages().iter(),
        )?;
        Ok(tree)
    }

    fn claim(&mut self, page: u32) -> Result<(), Error> {
        if page >= self.file.page_count || !self.free.is_free(page) {
            return Err(Corrupt {
                page,
                reason: CorruptReason::Malformed,
            }
            .into());
        }
        self.free.claim(page);
        Ok(())
    }
    fn load(&mut self, page: u32) -> Result<Page, Error> {
        self.claim(page)?;
        let bytes: Page = self.file.read_page(page)?.into();
        checksum::checked(&bytes).map_err(|reason| Corrupt { page, reason })?;
        self.cache.pages.insert(page, bytes.clone());
        Ok(bytes)
    }
    fn load_children(
        &mut self,
        tree: &mut SeriesTree,
        indexes: impl Iterator<Item = u32>,
        leaves: impl Iterator<Item = u32>,
    ) -> Result<(), Error> {
        for n in indexes {
            let index = ChunkIndexPage {
                bytes: self.load(n)?,
            };
            self.load_children(tree, index.index_pages().iter(), index.root_pages().iter())?;
        }
        for n in leaves {
            let bytes = self.load(n)?;
            tree.leaves.insert(crate::series::first(&bytes), n);
            for chunk in (SealedChunkRootsPage { bytes }).roots() {
                if chunk.scheme_id() != WriteOrdered::ID {
                    return Err(Corrupt {
                        page: n,
                        reason: CorruptReason::Malformed,
                    }
                    .into());
                }
                tree.records += u64::from(chunk.records());
                for p in chunk.pages().iter() {
                    self.claim(p)?;
                }
            }
        }
        Ok(())
    }

    /// A failed sync can leave either slot durable. Reopen the state file
    /// before proceeding after a sync error.
    pub(crate) fn sync(&mut self) -> Result<(), Error> {
        let pages = self
            .cache
            .unwritten
            .iter()
            .map(|&n| (n, &self.cache.pages[&n]));
        self.pool.write_runs(&self.file, pages.clone())?;
        // Keep the data-page list intact until the new slot is durable.
        let mut written = WrittenPages {
            pages: self.unsynced.pages.clone(),
            checksum: self.unsynced.checksum,
        };
        for (n, page) in pages {
            written.push(n, page);
        }
        let series: Vec<_> = self
            .series
            .iter()
            .map(|(&id, t)| SeriesAt { id, page: t.page })
            .collect();
        let query_index_series: Vec<_> = self
            .query_index_series
            .values()
            .map(|tree| tree.page)
            .collect();
        let mut parts = RootSlotParts {
            root_seq: self.root_seq,
            written_checksum: written.checksum,
            series: &series,
            query_index_series: &query_index_series,
            facts: &self.facts,
            written: &written.pages,
        };
        if parts.length() > self.root_buffer.len() {
            self.file.file.sync_data()?;
            parts.written = &[];
            parts.written_checksum = 0;
        }
        RootSlotPage {
            bytes: &mut self.root_buffer,
        }
        .write(&parts);
        layout::write_checksum(&mut self.root_buffer);
        let slot = self.slot.other();
        page::write_at_page(
            &self.file.file,
            self.file.page_size,
            slot.page(),
            &self.root_buffer,
        )?;
        self.file.file.sync_data()?;
        self.slot = slot;
        self.unsynced.pages.clear();
        self.unsynced.checksum = 0;
        self.cache.unwritten.clear();
        self.durable_root_seq = self.root_seq;
        self.free.free(&self.retired_index_pages);
        self.retired_index_pages.clear();
        for (&id, tree) in &mut self.series {
            tree.free_orphans(oldest(&self.queries, id, self.root_seq), &mut self.free);
        }
        Ok(())
    }

    /// Keep the mark until the last read through the selected readers.
    /// Their metadata is immutable, but their data lives in the file.
    pub fn init_query(
        &mut self,
        id: u32,
        select: impl FnOnce(&mut dyn Iterator<Item = ChunkReader>) -> Vec<ChunkReader>,
    ) -> (Vec<ChunkReader>, QueryMark) {
        let readers = select(&mut self.chunks(id));
        let mark = || QueryMark {
            series: id,
            root_seq: self.root_seq,
        };
        self.queries.push(mark());
        (readers, mark())
    }
    pub fn finish_query(&mut self, mark: QueryMark) {
        let at = self
            .queries
            .iter()
            .position(|m| *m == mark)
            .expect("active query");
        self.queries.swap_remove(at);
        if let Some(t) = self.series.get_mut(&mark.series) {
            t.free_orphans(
                oldest(&self.queries, mark.series, self.durable_root_seq),
                &mut self.free,
            );
        }
    }
}
fn oldest(queries: &[QueryMark], id: u32, durable: u64) -> u64 {
    queries
        .iter()
        .filter(|q| q.series == id)
        .map(|q| q.root_seq)
        .fold(durable, u64::min)
}

type Candidate = Result<Vec<u8>, CorruptReason>;
fn read_slot(file: &PageFile, slot: Slot) -> Result<Candidate, Error> {
    let bytes = file.read_page(slot.page())?;
    if !layout::checksum_holds(&bytes) {
        return Ok(Err(CorruptReason::Checksum));
    }
    let root = RootSlotPage { bytes: &bytes };
    if root.format() != CURRENT_FORMAT {
        return Ok(Err(CorruptReason::Malformed));
    }
    Ok(Ok(bytes))
}

fn choose_root(
    file: &PageFile,
    mut a: Candidate,
    mut b: Candidate,
) -> Result<(Slot, Vec<u8>), Error> {
    let seq = |candidate: &Candidate| {
        candidate
            .as_ref()
            .map_or(0, |bytes| RootSlotPage { bytes }.root_seq())
    };
    let newest = if seq(&a) > seq(&b) { &mut a } else { &mut b };
    if let Ok(bytes) = newest
        && !written_hold(file, bytes)?
    {
        *newest = Err(CorruptReason::WrittenPages);
    }
    let take_a = seq(&a) > seq(&b);
    match (a, b) {
        (Err(slot_a), Err(slot_b)) => Err(Error::NoValidRoot { slot_a, slot_b }),
        (Ok(bytes), _) if take_a => Ok((Slot::A, bytes)),
        (_, Ok(bytes)) => Ok((Slot::B, bytes)),
        _ => unreachable!(),
    }
}

fn written_hold(file: &PageFile, bytes: &[u8]) -> Result<bool, Error> {
    let root = RootSlotPage { bytes };
    let mut checksum = 0;
    for n in root.written().iter() {
        if n >= file.page_count {
            return Ok(false);
        }
        let page = file.read_page(n)?;
        if !layout::checksum_holds(&page) {
            return Ok(false);
        }
        checksum = checksum::extend_checksum(checksum, &page[..CHECKSUM]);
    }
    Ok(checksum == root.written_checksum())
}
