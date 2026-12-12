use std::collections::{BTreeSet, HashMap};
use std::io;
use std::sync::Arc;

use crate::page::{self, PageFile};
use crate::pages::{
    chunk_index::ChunkIndexPage, layout, sealed_chunk_roots::SealedChunkRootsPage,
    series_root::SeriesRootPage,
};

pub(crate) const SLOT: u32 = 1 << 31;
pub(crate) type Page = Arc<[u8]>;

#[derive(Debug, Default)]
pub struct PageCache {
    pub pages: HashMap<u32, Page>,
    pub unwritten: BTreeSet<u32>,
}

#[derive(Debug)]
pub struct PagePool {
    pub size: usize,
    pub spare: Vec<Page>,
    pub run: Vec<u8>,
}

impl PagePool {
    pub fn take(&mut self, source: Option<&Page>) -> Page {
        let mut page = self
            .spare
            .pop()
            .unwrap_or_else(|| Arc::from(vec![0; self.size]));
        let bytes = writable(&mut page);
        match source {
            Some(old) => bytes.copy_from_slice(old),
            None => bytes.fill(0),
        }
        page
    }

    pub fn recycle(&mut self, mut page: Page) {
        if self.spare.len() < 128 && Arc::get_mut(&mut page).is_some() {
            self.spare.push(page);
        }
    }

    // Limit the reusable contiguous scratch space to 64 pages.
    pub fn write_runs<'a>(
        &mut self,
        file: &PageFile,
        pages: impl IntoIterator<Item = (u32, &'a Page)>,
    ) -> io::Result<()> {
        let mut pages = pages.into_iter().peekable();
        while let Some((start, page)) = pages.next() {
            let mut next = start + 1;
            let mut bytes = &page[..];
            self.run.clear();
            while next - start < 64 && pages.peek().is_some_and(|(n, _)| *n == next) {
                if next == start + 1 {
                    self.run.extend_from_slice(page);
                }
                self.run.extend_from_slice(pages.next().unwrap().1);
                next += 1;
            }
            if next > start + 1 {
                bytes = &self.run;
            }
            page::write_at_page(&file.file, file.page_size, start, bytes)?;
        }
        Ok(())
    }
}

pub(crate) fn writable(page: &mut Page) -> &mut [u8] {
    Arc::get_mut(page).expect("a private page")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Data,
    Sealed,
    Index,
    Series,
}

#[derive(Debug)]
pub(crate) struct Slot {
    pub bytes: Page,
    pub kind: Kind,
    pub replaces: Option<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct WriteBuffer {
    pub slots: Vec<Option<Slot>>,
}

impl WriteBuffer {
    pub(crate) fn push(&mut self, kind: Kind, bytes: Page, replaces: Option<u32>) -> u32 {
        let id = self.slots.len() as u32;
        self.slots.push(Some(Slot {
            bytes,
            kind,
            replaces,
        }));
        SLOT | id
    }

    pub(crate) fn discard(&mut self, reference: u32, pool: &mut PagePool) {
        let slot = self.slots[(reference ^ SLOT) as usize].take().unwrap();
        pool.recycle(slot.bytes);
    }

    pub(crate) fn resolve(&mut self, numbers: &[u32]) {
        let resolve = |r| numbers[(r ^ SLOT) as usize];
        for slot in self.slots.iter_mut().flatten() {
            let bytes = writable(&mut slot.bytes);
            match slot.kind {
                Kind::Data => (),
                Kind::Series => SeriesRootPage::<_>::on(&mut *bytes).resolve(&resolve),
                Kind::Index => ChunkIndexPage { bytes: &mut *bytes }.resolve(&resolve),
                Kind::Sealed => SealedChunkRootsPage { bytes: &mut *bytes }.resolve(&resolve),
            }
            layout::write_checksum(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;
    fn pool() -> PagePool {
        PagePool {
            size: PAGE,
            spare: vec![],
            run: vec![],
        }
    }

    #[test]
    fn a_dropped_slot_releases_its_bytes_but_not_its_number() {
        let mut pool = pool();
        let mut buffer = WriteBuffer::default();
        let mut page = pool.take(None);
        writable(&mut page).fill(5);
        let pointer = page.as_ptr();
        let first = buffer.push(Kind::Data, page, None);
        buffer.discard(first, &mut pool);
        let clean = pool.take(None);
        assert_eq!(pointer, clean.as_ptr());
        assert!(clean.iter().all(|&byte| byte == 0));
        let second = buffer.push(Kind::Data, clean, None);
        assert_ne!(first, second);
        assert!(buffer.slots[0].is_none());
    }

    #[test]
    fn a_page_still_in_a_query_stays_out_of_the_pool() {
        let mut pool = pool();
        let page = pool.take(None);
        let reader = page.clone();
        pool.recycle(page);
        assert!(pool.spare.is_empty());
        pool.recycle(reader);
        assert_eq!(pool.spare.len(), 1);
    }

    #[test]
    fn resolution_visits_only_page_references() {
        let mut pool = pool();
        let mut buffer = WriteBuffer::default();
        let reference = buffer.push(Kind::Data, pool.take(None), None);
        let mut bytes = pool.take(None);
        let mut head = SeriesRootPage::<_>::on(writable(&mut bytes));
        head.set_facts(&reference.to_le_bytes());
        head.set_open_data_pages(&[reference], &[reference as u64], 0);
        head.set_root_pages(&[45]);
        buffer.push(Kind::Series, bytes, None);
        buffer.resolve(&[12, 13]);
        let page = &buffer.slots[1].as_ref().unwrap().bytes;
        let head = SeriesRootPage::<_>::on(page);
        assert_eq!(head.open_pages().get(0), 12);
        assert_eq!(head.open_first_numbers().get(0), reference as u64);
        assert_eq!(head.root_pages().get(0), 45);
        assert_eq!(head.facts(), reference.to_le_bytes());
        assert!(layout::checksum_holds(page));
    }
}
