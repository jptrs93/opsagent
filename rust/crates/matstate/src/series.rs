use crate::buffer::Page;
use crate::free::FreePages;
use crate::pages::{sealed_chunk_roots::SealedChunkRootsPage, series_root::SeriesRootPage};
use crate::query::{ChunkReader, number_range};
use crate::state::MatState;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct SeriesTree {
    pub page: u32,
    pub records: u64,
    // Query accelerator, rebuilt at open. Each entry locates a page,
    // without retaining any decoded chunk roots.
    pub leaves: BTreeMap<u64, u32>,
    pub orphans: VecDeque<Orphans>,
}

#[derive(Debug)]
pub struct Orphans {
    pub root_seq: u64,
    pub pages: Vec<u32>,
}

impl SeriesTree {
    pub(crate) fn free_orphans(&mut self, oldest_reader: u64, free: &mut FreePages) {
        while self
            .orphans
            .front()
            .is_some_and(|o| oldest_reader >= o.root_seq)
        {
            let o = self.orphans.pop_front().unwrap();
            free.free(&o.pages);
        }
    }
}

pub(crate) fn first(page: &Page) -> u64 {
    SealedChunkRootsPage { bytes: page }.root(0).first_number()
}

impl MatState {
    pub fn head(&self, series: u32) -> SeriesRootPage<&[u8]> {
        SeriesRootPage::on(&self.cache.pages[&self.series[&series].page][..])
    }

    fn reader(&self, id: u32, page: u32, offset: Option<usize>) -> ChunkReader {
        ChunkReader {
            page: Arc::clone(&self.cache.pages[&page]),
            offset,
            file: Arc::clone(&self.file.file),
            page_size: self.file.page_size,
            key_length: self.key_lengths[&id] as usize,
        }
    }

    fn leaf_readers(&self, id: u32, page: u32) -> impl Iterator<Item = ChunkReader> + '_ {
        let bytes = &self.cache.pages[&page][..];
        SealedChunkRootsPage { bytes }
            .offsets()
            .map(move |at| self.reader(id, page, Some(at)))
    }

    pub fn chunks(&self, id: u32) -> impl Iterator<Item = ChunkReader> + '_ {
        self.series.get(&id).into_iter().flat_map(move |tree| {
            let sealed = tree
                .leaves
                .values()
                .flat_map(move |&p| self.leaf_readers(id, p));
            let open =
                (self.head(id).open_first_number() != 0).then(|| self.reader(id, tree.page, None));
            sealed.chain(open)
        })
    }

    pub fn holding(&self, id: u32, n: u64) -> Option<ChunkReader> {
        let tree = self.series.get(&id)?;
        let head = self.head(id);
        if head.open_first_number() != 0 && n >= head.open_first_number() {
            return (n < head.next_number()).then(|| self.reader(id, tree.page, None));
        }
        let (_, &page) = tree.leaves.range(..=n).next_back()?;
        self.leaf_readers(id, page).find(|chunk| {
            let (lo, hi) = number_range(chunk);
            (lo..=hi).contains(&n)
        })
    }
}
