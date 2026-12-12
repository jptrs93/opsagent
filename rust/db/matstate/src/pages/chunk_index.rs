use crate::pages::layout::{self as layout, CHECKSUM, U32s};

// A page of references of one series: to other chunk index pages, and to
// sealed chunk roots pages. Every integer is little-endian.
//
//    0  u64  checksum, of the bytes after it
//    8  u32  index_page_count
//   12  u32  root_page_count
//   16  index_pages[index_page_count]  u32: chunk index pages
//       root_pages[root_page_count]    u32: sealed chunk roots pages
//       zeros to the end of the page
#[derive(Debug)]
pub struct ChunkIndexPage<B> {
    pub bytes: B,
}

const INDEX_PAGE_COUNT: usize = CHECKSUM;
const ROOT_PAGE_COUNT: usize = INDEX_PAGE_COUNT + 4;
const REFERENCES: usize = ROOT_PAGE_COUNT + 4;

const _: () = assert!(REFERENCES == 16);

pub const fn capacity(page_size: usize) -> usize {
    (page_size - REFERENCES) / 4
}

impl<B: AsRef<[u8]>> ChunkIndexPage<B> {
    fn count(&self, at: usize) -> usize {
        layout::u32_at(self.bytes.as_ref(), at) as usize
    }

    pub fn index_pages(&self) -> U32s<'_> {
        U32s::at(
            self.bytes.as_ref(),
            REFERENCES,
            self.count(INDEX_PAGE_COUNT),
        )
    }

    pub fn root_pages(&self) -> U32s<'_> {
        let at = REFERENCES + 4 * self.count(INDEX_PAGE_COUNT);
        U32s::at(self.bytes.as_ref(), at, self.count(ROOT_PAGE_COUNT))
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> ChunkIndexPage<B> {
    pub(crate) fn resolve(&mut self, resolve: &impl Fn(u32) -> u32) {
        let count = self.count(INDEX_PAGE_COUNT) + self.count(ROOT_PAGE_COUNT);
        layout::resolve(self.bytes.as_mut(), REFERENCES, count, resolve);
    }

    pub fn write(&mut self, index_pages: &[u32], root_pages: &[u32]) {
        let bytes = self.bytes.as_mut();
        assert!(
            index_pages.len() + root_pages.len() <= capacity(bytes.len()),
            "the references of a chunk index page within its room"
        );
        bytes[CHECKSUM..].fill(0);
        layout::put_u32(bytes, INDEX_PAGE_COUNT, index_pages.len() as u32);
        layout::put_u32(bytes, ROOT_PAGE_COUNT, root_pages.len() as u32);
        layout::put_u32s(bytes, REFERENCES, index_pages);
        layout::put_u32s(bytes, REFERENCES + 4 * index_pages.len(), root_pages);
    }

    pub fn set_index_page(&mut self, at: usize, page: u32) {
        assert!(at < self.count(INDEX_PAGE_COUNT), "a reference of the page");
        layout::put_u32(self.bytes.as_mut(), REFERENCES + 4 * at, page);
    }

    pub fn set_root_page(&mut self, at: usize, page: u32) {
        assert!(at < self.count(ROOT_PAGE_COUNT), "a reference of the page");
        let at = REFERENCES + 4 * (self.count(INDEX_PAGE_COUNT) + at);
        layout::put_u32(self.bytes.as_mut(), at, page);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    #[test]
    fn a_chunk_index_page_is_two_counts_and_then_references_of_4_bytes() {
        let mut page = ChunkIndexPage {
            bytes: vec![0xff; PAGE],
        };
        page.write(&[5], &[6, 7]);
        let bytes = &page.bytes;
        assert_eq!(bytes[8..12], 1u32.to_le_bytes());
        assert_eq!(bytes[12..16], 2u32.to_le_bytes());
        assert_eq!(bytes[16..28], [5, 0, 0, 0, 6, 0, 0, 0, 7, 0, 0, 0]);
        assert!(bytes[28..].iter().all(|&byte| byte == 0));
        assert_eq!(page.index_pages().iter().collect::<Vec<_>>(), [5]);
        assert_eq!(page.root_pages().iter().collect::<Vec<_>>(), [6, 7]);
    }

    #[test]
    fn a_reference_is_replaced_in_place() {
        let mut page = ChunkIndexPage {
            bytes: vec![0; PAGE],
        };
        page.write(&[5], &[6, 7]);
        page.set_index_page(0, 50);
        page.set_root_page(1, 70);
        assert_eq!(page.index_pages().iter().collect::<Vec<_>>(), [50]);
        assert_eq!(page.root_pages().iter().collect::<Vec<_>>(), [6, 70]);
    }

    #[test]
    fn a_chunk_index_page_holds_a_reference_for_every_4_bytes_after_its_counts() {
        assert_eq!(capacity(16384), 4092);
        let room = capacity(PAGE);
        let references: Vec<u32> = (2..2 + room as u32).collect();
        let mut page = ChunkIndexPage {
            bytes: vec![0; PAGE],
        };
        page.write(&references[..3], &references[3..]);
        assert_eq!(page.root_pages().len(), room - 3);
        assert_eq!(page.root_pages().iter().last(), references.last().copied());
    }

    #[test]
    #[should_panic(expected = "the references of a chunk index page within its room")]
    fn a_chunk_index_page_takes_no_reference_past_its_room() {
        let references = vec![2; capacity(PAGE) + 1];
        let mut page = ChunkIndexPage {
            bytes: vec![0; PAGE],
        };
        page.write(&[], &references);
    }
}
