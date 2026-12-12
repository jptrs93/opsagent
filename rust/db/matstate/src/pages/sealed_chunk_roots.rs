use std::marker::PhantomData;

use crate::pages::layout::{self as layout, CHECKSUM, U32s, U64s};

// A page of the roots of sealed chunks of one series, in the order of their
// record numbers. How many it holds depends on their lengths.
//
//    0  u64  checksum, of the bytes after it
//    8  u32  count
//   12  the chunk roots, one after the other
//       zeros to the end of the page
#[derive(Debug)]
pub struct SealedChunkRootsPage<B> {
    pub bytes: B,
}

// The root of a sealed chunk, in a sealed chunk roots page. Offsets are from
// its start. Its length follows from its three counts, and a dead number is
// the one thing that makes it longer. Every integer is little-endian.
//
//    0  u64  first_number
//    8  u64  last_number
//   16  u64  byte_length       of its blob
//   24  u32  records           the ones not removed
//   28  u32  dead_count
//   32  u16  data_page_count
//   34  u16  facts_len
//   36  u32  scheme
//   40  u64  dead_bytes        including record length prefixes
//   48  pages[data_page_count]  u32: the data pages
//       facts[facts_len]        the facts of the scheme, in the form of S
//       dead[dead_count]        u64: the numbers of its removed records, ascending
#[derive(Debug)]
pub struct ChunkRoot<'a, S = AnyScheme> {
    pub bytes: &'a [u8],
    pub scheme: PhantomData<S>,
}

const FIRST_NUMBER: usize = 0;
const LAST_NUMBER: usize = FIRST_NUMBER + 8;
const BYTE_LENGTH: usize = LAST_NUMBER + 8;
const RECORDS: usize = BYTE_LENGTH + 8;
const DEAD_COUNT: usize = RECORDS + 4;
const DATA_PAGE_COUNT: usize = DEAD_COUNT + 4;
const FACTS_LEN: usize = DATA_PAGE_COUNT + 2;
const SCHEME: usize = FACTS_LEN + 2;
const DEAD_BYTES: usize = SCHEME + 4;
const PAGES: usize = DEAD_BYTES + 8;

const COUNT: usize = CHECKSUM;
pub(crate) const ROOTS: usize = COUNT + 4;

const _: () = assert!(PAGES == 48);
const _: () = assert!(ROOTS == 12);

#[derive(Debug, Clone, Copy)]
pub struct ChunkRootParts<'a> {
    pub scheme: u32,
    pub first_number: u64,
    pub last_number: u64,
    pub byte_length: u64,
    pub dead_bytes: u64,
    pub records: u32,
    pub pages: &'a [u32],
    pub facts: &'a [u8],
    pub dead: &'a [u64],
}

pub trait Scheme {
    const ID: u32;
    type Facts<'a>;

    fn facts(bytes: &[u8]) -> Self::Facts<'_>;
}

#[derive(Debug, Clone, Copy)]
pub struct AnyScheme;

impl<'a> ChunkRoot<'a> {
    pub fn first_in(bytes: &'a [u8]) -> Self {
        let pages = usize::from(layout::u16_at(bytes, DATA_PAGE_COUNT));
        let facts = usize::from(layout::u16_at(bytes, FACTS_LEN));
        let dead = layout::u32_at(bytes, DEAD_COUNT) as usize;
        Self {
            bytes: &bytes[..PAGES + 4 * pages + facts + 8 * dead],
            scheme: PhantomData,
        }
    }

    pub fn of<S: Scheme>(&self) -> ChunkRoot<'a, S> {
        assert_eq!(self.scheme_id(), S::ID, "a chunk root of the scheme");
        ChunkRoot {
            bytes: self.bytes,
            scheme: PhantomData,
        }
    }
}

impl<'a, S> ChunkRoot<'a, S> {
    fn facts_at(&self) -> usize {
        PAGES + 4 * usize::from(layout::u16_at(self.bytes, DATA_PAGE_COUNT))
    }

    fn dead_at(&self) -> usize {
        self.facts_at() + usize::from(layout::u16_at(self.bytes, FACTS_LEN))
    }

    pub fn first_number(&self) -> u64 {
        layout::u64_at(self.bytes, FIRST_NUMBER)
    }

    pub fn last_number(&self) -> u64 {
        layout::u64_at(self.bytes, LAST_NUMBER)
    }

    pub fn byte_length(&self) -> u64 {
        layout::u64_at(self.bytes, BYTE_LENGTH)
    }

    pub fn dead_bytes(&self) -> u64 {
        layout::u64_at(self.bytes, DEAD_BYTES)
    }

    pub fn records(&self) -> u32 {
        layout::u32_at(self.bytes, RECORDS)
    }

    pub fn scheme_id(&self) -> u32 {
        layout::u32_at(self.bytes, SCHEME)
    }

    pub fn pages(&self) -> U32s<'a> {
        let count = usize::from(layout::u16_at(self.bytes, DATA_PAGE_COUNT));
        U32s::at(self.bytes, PAGES, count)
    }

    pub fn facts_bytes(&self) -> &'a [u8] {
        &self.bytes[self.facts_at()..self.dead_at()]
    }

    pub fn dead(&self) -> U64s<'a> {
        let count = layout::u32_at(self.bytes, DEAD_COUNT) as usize;
        U64s::at(self.bytes, self.dead_at(), count)
    }
}

impl<'a, S: Scheme> ChunkRoot<'a, S> {
    pub fn facts(&self) -> S::Facts<'a> {
        S::facts(self.facts_bytes())
    }
}

impl ChunkRootParts<'_> {
    pub fn length(&self) -> usize {
        PAGES + 4 * self.pages.len() + self.facts.len() + 8 * self.dead.len()
    }

    pub fn write(&self, out: &mut [u8]) {
        assert_eq!(out.len(), self.length(), "the bytes of the chunk root");
        let pages = u16::try_from(self.pages.len()).expect("the data pages of a chunk");
        let facts = u16::try_from(self.facts.len()).expect("the facts of a scheme");
        layout::put_u64(out, FIRST_NUMBER, self.first_number);
        layout::put_u64(out, LAST_NUMBER, self.last_number);
        layout::put_u64(out, BYTE_LENGTH, self.byte_length);
        layout::put_u64(out, DEAD_BYTES, self.dead_bytes);
        layout::put_u32(out, RECORDS, self.records);
        layout::put_u32(out, DEAD_COUNT, self.dead.len() as u32);
        layout::put_u16(out, DATA_PAGE_COUNT, pages);
        layout::put_u16(out, FACTS_LEN, facts);
        layout::put_u32(out, SCHEME, self.scheme);
        let facts = PAGES + 4 * self.pages.len();
        let dead = facts + self.facts.len();
        layout::put_u32s(out, PAGES, self.pages);
        out[facts..dead].copy_from_slice(self.facts);
        layout::put_u64s(out, dead, self.dead);
    }
}

impl<'a> SealedChunkRootsPage<&'a [u8]> {
    pub fn offsets(self) -> impl Iterator<Item = usize> + 'a {
        let mut at = ROOTS;
        (0..self.count()).map(move |_| {
            let start = at;
            at += ChunkRoot::first_in(&self.bytes[start..]).bytes.len();
            start
        })
    }
}

impl<B: AsRef<[u8]>> SealedChunkRootsPage<B> {
    pub fn count(&self) -> usize {
        layout::u32_at(self.bytes.as_ref(), COUNT) as usize
    }

    pub fn roots(&self) -> impl Iterator<Item = ChunkRoot<'_>> {
        let mut rest = &self.bytes.as_ref()[ROOTS..];
        (0..self.count()).map(move |_| {
            let root = ChunkRoot::first_in(rest);
            rest = &rest[root.bytes.len()..];
            root
        })
    }

    pub fn root(&self, at: usize) -> ChunkRoot<'_> {
        self.roots().nth(at).expect("a chunk root of the page")
    }

    fn start_of(&self, at: usize) -> usize {
        let before = self.roots().take(at);
        ROOTS + before.map(|root| root.bytes.len()).sum::<usize>()
    }

    pub fn used(&self) -> usize {
        self.start_of(self.count())
    }

    pub fn free(&self) -> usize {
        self.bytes.as_ref().len() - self.used()
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> SealedChunkRootsPage<B> {
    pub(crate) fn resolve(&mut self, resolve: &impl Fn(u32) -> u32) {
        let mut start = ROOTS;
        for _ in 0..self.count() {
            let root = ChunkRoot::first_in(&self.bytes.as_ref()[start..]);
            let (len, count) = (root.bytes.len(), root.pages().len());
            layout::resolve(self.bytes.as_mut(), start + PAGES, count, resolve);
            start += len;
        }
    }

    pub(crate) fn write_roots(&mut self, roots: &[Vec<u8>]) {
        let bytes = self.bytes.as_mut();
        layout::put_u32(bytes, COUNT, roots.len() as u32);
        let mut at = ROOTS;
        for root in roots {
            bytes[at..at + root.len()].copy_from_slice(root);
            at += root.len();
        }
    }

    pub fn push(&mut self, root: &ChunkRootParts<'_>) {
        let (count, used) = (self.count(), self.used());
        let bytes = self.bytes.as_mut();
        let end = used + root.length();
        assert!(
            end <= bytes.len(),
            "a chunk root within the room of its page"
        );
        root.write(&mut bytes[used..end]);
        layout::put_u32(bytes, COUNT, count as u32 + 1);
    }

    pub fn mark_dead(&mut self, at: usize, number: u64, framed_length: u64) {
        let (start, used) = (self.start_of(at), self.used());
        let root = self.root(at);
        let (records, dead) = (root.records(), root.dead());
        let dead_bytes = root.dead_bytes() + framed_length;
        let range = root.first_number()..=root.last_number();
        assert!(range.contains(&number), "a record of the chunk");
        assert!(records > 1, "a chunk holds a record");
        let place = dead.search(number).expect_err("a record is removed once");
        let from = start + root.bytes.len() - 8 * (dead.len() - place);
        let dead = dead.len() as u32;
        let bytes = self.bytes.as_mut();
        assert!(
            used + 8 <= bytes.len(),
            "a dead number within the room of its page"
        );
        bytes.copy_within(from..used, from + 8);
        layout::put_u64(bytes, from, number);
        layout::put_u32(bytes, start + DEAD_COUNT, dead + 1);
        layout::put_u32(bytes, start + RECORDS, records - 1);
        layout::put_u64(bytes, start + DEAD_BYTES, dead_bytes);
    }

    pub fn remove(&mut self, at: usize) {
        let (count, used) = (self.count(), self.used());
        let start = self.start_of(at);
        let length = self.root(at).bytes.len();
        let bytes = self.bytes.as_mut();
        bytes.copy_within(start + length..used, start);
        bytes[used - length..used].fill(0);
        layout::put_u32(bytes, COUNT, count as u32 - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;
    use crate::pages::write_ordered_data::WriteOrdered;

    fn parts<'a>(first_number: u64, pages: &'a [u32], facts: &'a [u8]) -> ChunkRootParts<'a> {
        ChunkRootParts {
            scheme: WriteOrdered::ID,
            first_number,
            last_number: first_number + 99,
            byte_length: 5000,
            dead_bytes: 0,
            records: 100,
            pages,
            facts,
            dead: &[],
        }
    }

    fn page_of_three() -> SealedChunkRootsPage<Vec<u8>> {
        let mut page = SealedChunkRootsPage {
            bytes: vec![0; PAGE],
        };
        page.push(&parts(1, &[10, 11], &WriteOrdered::facts_bytes(&[1, 40])));
        page.push(&parts(101, &[12], &WriteOrdered::facts_bytes(&[101])));
        page.push(&parts(
            201,
            &[13, 14, 15],
            &WriteOrdered::facts_bytes(&[201, 230, 260]),
        ));
        page
    }

    fn first_numbers(page: &SealedChunkRootsPage<Vec<u8>>) -> Vec<u64> {
        page.roots().map(|root| root.first_number()).collect()
    }

    #[test]
    fn a_chunk_root_is_its_fixed_fields_then_its_pages_its_facts_and_its_dead_numbers() {
        let root = ChunkRootParts {
            dead: &[7, 9],
            dead_bytes: 93,
            ..parts(1, &[10, 11], b"fact")
        };
        let mut bytes = vec![0xff; root.length()];
        root.write(&mut bytes);
        assert_eq!(bytes.len(), 48 + 8 + 4 + 16);
        assert_eq!(bytes[0..8], 1u64.to_le_bytes());
        assert_eq!(bytes[8..16], 100u64.to_le_bytes());
        assert_eq!(bytes[16..24], 5000u64.to_le_bytes());
        assert_eq!(bytes[24..28], 100u32.to_le_bytes());
        assert_eq!(bytes[28..32], 2u32.to_le_bytes());
        assert_eq!(bytes[32..34], 2u16.to_le_bytes());
        assert_eq!(bytes[34..36], 4u16.to_le_bytes());
        assert_eq!(bytes[36..40], 1u32.to_le_bytes());
        assert_eq!(bytes[40..48], 93u64.to_le_bytes());
        assert_eq!(bytes[48..56], [10, 0, 0, 0, 11, 0, 0, 0]);
        assert_eq!(bytes[56..60], *b"fact");
        assert_eq!(bytes[60..68], 7u64.to_le_bytes());
        assert_eq!(bytes[68..76], 9u64.to_le_bytes());
    }

    #[test]
    fn a_chunk_root_is_read_as_it_was_written_with_the_facts_of_its_scheme() {
        let facts = WriteOrdered::facts_bytes(&[1, 40]);
        let root = ChunkRootParts {
            dead: &[7, 9],
            dead_bytes: 93,
            ..parts(1, &[10, 11], &facts)
        };
        let mut bytes = vec![0; root.length() + 20];
        root.write(&mut bytes[..root.length()]);
        let read = ChunkRoot::first_in(&bytes);
        assert_eq!(read.bytes.len(), root.length());
        assert_eq!(read.first_number(), 1);
        assert_eq!(read.last_number(), 100);
        assert_eq!(read.byte_length(), 5000);
        assert_eq!(read.dead_bytes(), 93);
        assert_eq!(read.records(), 100);
        assert_eq!(read.scheme_id(), WriteOrdered::ID);
        assert_eq!(read.pages().iter().collect::<Vec<_>>(), [10, 11]);
        assert_eq!(read.facts_bytes(), facts);
        assert_eq!(read.dead().iter().collect::<Vec<_>>(), [7, 9]);
        let first_numbers = read.of::<WriteOrdered>().facts().first_numbers;
        assert_eq!(first_numbers.iter().collect::<Vec<_>>(), [1, 40]);
    }

    #[test]
    fn a_chunk_root_of_32_data_pages_with_no_dead_number_is_432_bytes() {
        let pages = [2; 32];
        let facts = WriteOrdered::facts_bytes(&[1; 32]);
        assert_eq!(parts(1, &pages, &facts).length(), 432);
    }

    #[test]
    fn a_sealed_chunk_roots_page_is_a_count_and_then_its_chunk_roots_one_after_the_other() {
        let page = page_of_three();
        assert_eq!(page.bytes[8..12], 3u32.to_le_bytes());
        assert_eq!(page.bytes[12..20], 1u64.to_le_bytes());
        assert_eq!(page.count(), 3);
        assert_eq!(first_numbers(&page), [1, 101, 201]);
        let lengths = [48 + 8 + 16, 48 + 4 + 8, 48 + 12 + 24];
        assert_eq!(page.used(), 12 + lengths.iter().sum::<usize>());
        assert_eq!(page.free(), PAGE - page.used());
        assert_eq!(page.root(1).pages().iter().collect::<Vec<_>>(), [12]);
        assert_eq!(page.root(2).bytes.len(), lengths[2]);
    }

    #[test]
    fn a_dead_number_grows_its_chunk_root_by_8_bytes_and_moves_the_ones_after_it() {
        let mut page = page_of_three();
        let used = page.used();
        page.mark_dead(1, 150, 20);
        page.mark_dead(1, 120, 20);
        page.mark_dead(1, 199, 20);
        assert_eq!(page.used(), used + 24);
        let root = page.root(1);
        assert_eq!(root.dead().iter().collect::<Vec<_>>(), [120, 150, 199]);
        assert_eq!(root.records(), 97);
        assert_eq!(root.dead_bytes(), 60);
        assert_eq!(root.pages().iter().collect::<Vec<_>>(), [12]);
        assert_eq!(first_numbers(&page), [1, 101, 201]);
        let last = page.root(2).of::<WriteOrdered>();
        assert_eq!(last.pages().iter().collect::<Vec<_>>(), [13, 14, 15]);
        let first_numbers = last.facts().first_numbers;
        assert_eq!(first_numbers.iter().collect::<Vec<_>>(), [201, 230, 260]);
        assert!(last.dead().is_empty());
    }

    #[test]
    fn a_removed_chunk_root_leaves_the_others_one_after_the_other() {
        let mut page = page_of_three();
        let (used, length) = (page.used(), page.root(1).bytes.len());
        page.remove(1);
        assert_eq!(page.count(), 2);
        assert_eq!(first_numbers(&page), [1, 201]);
        assert_eq!(page.used(), used - length);
        assert!(page.bytes[page.used()..].iter().all(|&byte| byte == 0));
        page.remove(1);
        page.remove(0);
        assert_eq!(page.count(), 0);
        assert_eq!(page.used(), 12);
        assert!(page.bytes[8..].iter().all(|&byte| byte == 0));
    }

    #[test]
    #[should_panic(expected = "a record is removed once")]
    fn a_record_is_not_marked_dead_twice() {
        let mut page = page_of_three();
        page.mark_dead(0, 5, 20);
        page.mark_dead(0, 5, 20);
    }

    #[test]
    #[should_panic(expected = "a chunk root within the room of its page")]
    fn a_sealed_chunk_roots_page_takes_no_chunk_root_past_its_room() {
        let pages = [2; 32];
        let facts = WriteOrdered::facts_bytes(&[1; 32]);
        let mut page = SealedChunkRootsPage {
            bytes: vec![0; PAGE],
        };
        for _ in 0..=(PAGE - 12) / 432 {
            page.push(&parts(1, &pages, &facts));
        }
    }

    #[test]
    #[should_panic(expected = "a chunk root of the scheme")]
    fn a_chunk_root_is_not_read_in_another_scheme() {
        #[derive(Debug)]
        struct Other;
        impl Scheme for Other {
            const ID: u32 = 2;
            type Facts<'a> = &'a [u8];

            fn facts(bytes: &[u8]) -> &[u8] {
                bytes
            }
        }
        let page = page_of_three();
        let _ = page.root(0).of::<Other>();
    }
}
