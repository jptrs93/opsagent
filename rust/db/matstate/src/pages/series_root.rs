use std::marker::PhantomData;

use crate::pages::layout::{self as layout, CHECKSUM, U32s, U64s};
use crate::pages::write_ordered_data;

// The root of a series: the state of the series, where its sealed chunks
// are, and its open chunk, the newest chunk, which records are added to.
// Every field of a fixed size is at the front, and the arrays follow, each
// with a fixed capacity. The two parts of variable length are at the two
// ends of what is left: the newest bytes of the open chunk from a fixed
// offset on, and the facts of the series up to the end of the page. So
// every part is at an offset that no other part moves. Every integer is
// little-endian.
//
//      0  u64  checksum, of the bytes after it
//
// The fields of the series:
//
//      8  u64  next_number
//     24  u32  key_length
//     28  u32  facts_len             at most 4,096
//     32  u32  index_page_count      at most 8
//     36  u32  root_page_count       at most 64
//
// The fields of the open chunk:
//
//     16  u64  open_first_number     0 while the open chunk holds no record
//     40  u32  open_data_page_count  at most 32
//     44  u32  open_dead_count       at most 64
//     48  u32  inline_len
//     52  u32  inline_record_start
//
// The arrays of the series:
//
//     56  index_pages[8]          u32: chunk index pages
//     88  root_pages[64]          u32: sealed chunk roots pages
//
// The arrays of the open chunk:
//
//    344  open_first_numbers[32]  u64: the first record of each data page
//    600  open_pages[32]          u32: the data pages, in order
//    728  open_dead[64]           u64: the numbers of the removed records,
//                                 ascending
//
//   1240  last_page_gap       u32: unused bytes at the end of the last
//                                 data page, zero if absent or full
//   1244  open_dead_bytes     u64: includes the record length prefixes
//
// The parts of variable length:
//
//   1252  inline[inline_len]      the newest bytes of the blob of the open
//                                 chunk
//         zeros
//   page size - facts_len
//         facts[facts_len]        the facts of the series, in the form of F,
//                                 to the end of the page
// For a query index series only, the last four bytes of the facts are
// the little-endian index ID. The preceding facts belong to the index.
//
// The open chunk states no last number, no count of records and no length
// of its blob: its records have every number from open_first_number to
// next_number - 1. Only the last data page may be short.
#[derive(Debug)]
pub struct SeriesRootPage<B, F = AnyFacts> {
    pub bytes: B,
    pub series_facts: PhantomData<F>,
}

pub const INDEX_PAGES: usize = 8;
pub const ROOT_PAGES: usize = 64;
pub const MAX_FACTS: usize = 4096;
pub const OPEN_DATA_PAGES: usize = 32;
pub const OPEN_DEAD: usize = 64;

const NEXT_NUMBER: usize = CHECKSUM;
const OPEN_FIRST_NUMBER: usize = NEXT_NUMBER + 8;
const KEY_LENGTH: usize = OPEN_FIRST_NUMBER + 8;
const FACTS_LEN: usize = KEY_LENGTH + 4;
const INDEX_PAGE_COUNT: usize = FACTS_LEN + 4;
const ROOT_PAGE_COUNT: usize = INDEX_PAGE_COUNT + 4;
const OPEN_DATA_PAGE_COUNT: usize = ROOT_PAGE_COUNT + 4;
const OPEN_DEAD_COUNT: usize = OPEN_DATA_PAGE_COUNT + 4;
const INLINE_LEN: usize = OPEN_DEAD_COUNT + 4;
const INLINE_RECORD_START: usize = INLINE_LEN + 4;

const INDEX_PAGES_AT: usize = INLINE_RECORD_START + 4;
const ROOT_PAGES_AT: usize = INDEX_PAGES_AT + 4 * INDEX_PAGES;
const OPEN_FIRST_NUMBERS: usize = ROOT_PAGES_AT + 4 * ROOT_PAGES;
const OPEN_PAGES: usize = OPEN_FIRST_NUMBERS + 8 * OPEN_DATA_PAGES;
const OPEN_DEAD_AT: usize = OPEN_PAGES + 4 * OPEN_DATA_PAGES;
const LAST_PAGE_GAP: usize = OPEN_DEAD_AT + 8 * OPEN_DEAD;
const OPEN_DEAD_BYTES: usize = LAST_PAGE_GAP + 4;
pub const INLINE: usize = OPEN_DEAD_BYTES + 8;

const _: () = assert!(INDEX_PAGES_AT == 56);
const _: () = assert!(ROOT_PAGES_AT == 88);
const _: () = assert!(OPEN_FIRST_NUMBERS == 344);
const _: () = assert!(OPEN_PAGES == 600);
const _: () = assert!(OPEN_DEAD_AT == 728);
const _: () = assert!(INLINE == 1252);

pub trait SeriesFacts {
    type View<'a>;

    fn view(bytes: &[u8]) -> Self::View<'_>;
}

#[derive(Debug, Clone, Copy)]
pub struct AnyFacts;

#[derive(Debug, Clone, Copy)]
pub struct QueryIndexFacts;

impl SeriesFacts for QueryIndexFacts {
    type View<'a> = &'a [u8];

    fn view(bytes: &[u8]) -> &[u8] {
        &bytes[..bytes.len() - 4]
    }
}

impl<B: AsRef<[u8]>> SeriesRootPage<B, QueryIndexFacts> {
    pub fn query_index_id(&self) -> u32 {
        let bytes = self.bytes.as_ref();
        layout::u32_at(bytes, bytes.len() - 4)
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> SeriesRootPage<B, QueryIndexFacts> {
    pub fn set_query_index(&mut self, id: u32, facts: &[u8]) {
        let encoded = self.make_room_for_facts(facts.len() + 4);
        encoded[..facts.len()].copy_from_slice(facts);
        layout::put_u32(encoded, facts.len(), id);
    }
}

impl SeriesFacts for AnyFacts {
    type View<'a> = &'a [u8];

    fn view(bytes: &[u8]) -> &[u8] {
        bytes
    }
}

impl<B, F> SeriesRootPage<B, F> {
    pub fn on(bytes: B) -> Self {
        Self {
            bytes,
            series_facts: PhantomData,
        }
    }
}

impl<B: AsRef<[u8]>, F: SeriesFacts> SeriesRootPage<B, F> {
    pub fn facts(&self) -> F::View<'_> {
        F::view(&self.bytes.as_ref()[self.facts_at()..])
    }
}

impl<B: AsRef<[u8]>, F> SeriesRootPage<B, F> {
    fn count(&self, at: usize) -> usize {
        layout::u32_at(self.bytes.as_ref(), at) as usize
    }

    fn facts_at(&self) -> usize {
        self.bytes.as_ref().len() - self.count(FACTS_LEN)
    }

    pub fn next_number(&self) -> u64 {
        layout::u64_at(self.bytes.as_ref(), NEXT_NUMBER)
    }

    pub fn key_length(&self) -> u32 {
        layout::u32_at(self.bytes.as_ref(), KEY_LENGTH)
    }

    pub fn index_pages(&self) -> U32s<'_> {
        let count = self.count(INDEX_PAGE_COUNT);
        U32s::at(self.bytes.as_ref(), INDEX_PAGES_AT, count)
    }

    pub fn root_pages(&self) -> U32s<'_> {
        let count = self.count(ROOT_PAGE_COUNT);
        U32s::at(self.bytes.as_ref(), ROOT_PAGES_AT, count)
    }

    pub fn open_first_number(&self) -> u64 {
        layout::u64_at(self.bytes.as_ref(), OPEN_FIRST_NUMBER)
    }

    pub fn open_first_numbers(&self) -> U64s<'_> {
        let count = self.count(OPEN_DATA_PAGE_COUNT);
        U64s::at(self.bytes.as_ref(), OPEN_FIRST_NUMBERS, count)
    }

    pub fn open_pages(&self) -> U32s<'_> {
        let count = self.count(OPEN_DATA_PAGE_COUNT);
        U32s::at(self.bytes.as_ref(), OPEN_PAGES, count)
    }

    pub fn open_dead(&self) -> U64s<'_> {
        let count = self.count(OPEN_DEAD_COUNT);
        U64s::at(self.bytes.as_ref(), OPEN_DEAD_AT, count)
    }

    pub fn open_dead_bytes(&self) -> u64 {
        layout::u64_at(self.bytes.as_ref(), OPEN_DEAD_BYTES)
    }

    pub fn open_records(&self) -> u64 {
        match self.open_first_number() {
            0 => 0,
            first => self.next_number() - first - self.open_dead().len() as u64,
        }
    }

    pub fn last_page_gap(&self) -> usize {
        self.count(LAST_PAGE_GAP)
    }

    pub fn open_byte_length(&self) -> u64 {
        let of_a_page = self.bytes.as_ref().len() - write_ordered_data::BLOB;
        (of_a_page * self.count(OPEN_DATA_PAGE_COUNT) - self.last_page_gap()
            + self.count(INLINE_LEN)) as u64
    }

    pub fn inline(&self) -> &[u8] {
        &self.bytes.as_ref()[INLINE..INLINE + self.count(INLINE_LEN)]
    }

    pub fn inline_record_start(&self) -> u32 {
        layout::u32_at(self.bytes.as_ref(), INLINE_RECORD_START)
    }

    pub fn inline_room(&self) -> usize {
        self.facts_at() - INLINE
    }
}

impl<'a> SeriesRootPage<&'a [u8]> {
    pub fn facts_view(self) -> &'a [u8] {
        &self.bytes[self.facts_at()..]
    }
    pub fn open_pages_view(self) -> U32s<'a> {
        U32s::at(self.bytes, OPEN_PAGES, self.count(OPEN_DATA_PAGE_COUNT))
    }
    pub fn first_numbers_view(self) -> U64s<'a> {
        U64s::at(
            self.bytes,
            OPEN_FIRST_NUMBERS,
            self.count(OPEN_DATA_PAGE_COUNT),
        )
    }
    pub fn dead_view(self) -> U64s<'a> {
        U64s::at(self.bytes, OPEN_DEAD_AT, self.count(OPEN_DEAD_COUNT))
    }
    pub fn inline_view(self) -> &'a [u8] {
        &self.bytes[INLINE..INLINE + self.count(INLINE_LEN)]
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>, F> SeriesRootPage<B, F> {
    pub(crate) fn resolve(&mut self, resolve: &impl Fn(u32) -> u32) {
        for (offset, field) in [
            (INDEX_PAGES_AT, INDEX_PAGE_COUNT),
            (ROOT_PAGES_AT, ROOT_PAGE_COUNT),
            (OPEN_PAGES, OPEN_DATA_PAGE_COUNT),
        ] {
            let count = self.count(field);
            layout::resolve(self.bytes.as_mut(), offset, count, resolve);
        }
    }

    pub fn set_next_number(&mut self, next_number: u64) {
        layout::put_u64(self.bytes.as_mut(), NEXT_NUMBER, next_number);
    }

    pub fn set_key_length(&mut self, key_length: u32) {
        layout::put_u32(self.bytes.as_mut(), KEY_LENGTH, key_length);
    }

    pub fn set_facts(&mut self, facts: &[u8]) {
        self.make_room_for_facts(facts.len()).copy_from_slice(facts);
    }

    fn make_room_for_facts(&mut self, length: usize) -> &mut [u8] {
        assert!(
            length <= MAX_FACTS,
            "the facts of a series within their limit"
        );
        let (held, inline_end) = (self.facts_at(), INLINE + self.count(INLINE_LEN));
        let bytes = self.bytes.as_mut();
        let at = bytes.len() - length;
        assert!(
            inline_end <= at,
            "the facts of a series beside the newest bytes"
        );
        if held < at {
            bytes[held..at].fill(0);
        }
        layout::put_u32(bytes, FACTS_LEN, length as u32);
        &mut bytes[at..]
    }

    pub fn set_index_pages(&mut self, pages: &[u32]) {
        assert!(
            pages.len() <= INDEX_PAGES,
            "the chunk index pages of a root"
        );
        let bytes = self.bytes.as_mut();
        layout::put_u32(bytes, INDEX_PAGE_COUNT, pages.len() as u32);
        bytes[INDEX_PAGES_AT..ROOT_PAGES_AT].fill(0);
        layout::put_u32s(bytes, INDEX_PAGES_AT, pages);
    }

    pub fn set_root_pages(&mut self, pages: &[u32]) {
        assert!(pages.len() <= ROOT_PAGES, "the chunk root pages of a root");
        let bytes = self.bytes.as_mut();
        layout::put_u32(bytes, ROOT_PAGE_COUNT, pages.len() as u32);
        bytes[ROOT_PAGES_AT..OPEN_FIRST_NUMBERS].fill(0);
        layout::put_u32s(bytes, ROOT_PAGES_AT, pages);
    }

    pub fn set_open_first_number(&mut self, first_number: u64) {
        layout::put_u64(self.bytes.as_mut(), OPEN_FIRST_NUMBER, first_number);
    }

    pub fn set_open_data_pages(&mut self, pages: &[u32], first_numbers: &[u64], gap: usize) {
        assert!(
            pages.len() <= OPEN_DATA_PAGES,
            "the data pages of the open chunk"
        );
        let bytes = self.bytes.as_mut();
        layout::put_u32(bytes, OPEN_DATA_PAGE_COUNT, pages.len() as u32);
        layout::put_u64s(bytes, OPEN_FIRST_NUMBERS, first_numbers);
        layout::put_u32s(bytes, OPEN_PAGES, pages);
        layout::put_u32(bytes, LAST_PAGE_GAP, gap as u32);
    }

    pub fn mark_open_dead(&mut self, number: u64, framed_length: u64) {
        let range = self.open_first_number()..self.next_number();
        assert!(range.contains(&number), "a record of the open chunk");
        let dead = self.open_dead();
        let count = dead.len();
        let place = dead.search(number).expect_err("a record is removed once");
        assert!(count < OPEN_DEAD, "the dead numbers of the open chunk");
        let from = OPEN_DEAD_AT + 8 * place;
        let dead_bytes = self.open_dead_bytes() + framed_length;
        let bytes = self.bytes.as_mut();
        bytes.copy_within(from..OPEN_DEAD_AT + 8 * count, from + 8);
        layout::put_u64(bytes, from, number);
        layout::put_u32(bytes, OPEN_DEAD_COUNT, count as u32 + 1);
        layout::put_u64(bytes, OPEN_DEAD_BYTES, dead_bytes);
    }

    pub fn inline_room_mut(&mut self) -> &mut [u8] {
        let facts = self.facts_at();
        &mut self.bytes.as_mut()[INLINE..facts]
    }

    pub fn set_inline(&mut self, length: usize, record_start: u32) {
        assert!(
            length <= self.inline_room(),
            "the newest bytes within their room"
        );
        assert!(
            record_start as usize <= length,
            "a record starts in the bytes"
        );
        let bytes = self.bytes.as_mut();
        layout::put_u32(bytes, INLINE_LEN, length as u32);
        layout::put_u32(bytes, INLINE_RECORD_START, record_start);
    }

    pub fn clear_open(&mut self) {
        let facts = self.facts_at();
        let bytes = self.bytes.as_mut();
        layout::put_u64(bytes, OPEN_FIRST_NUMBER, 0);
        bytes[OPEN_DATA_PAGE_COUNT..INDEX_PAGES_AT].fill(0);
        bytes[OPEN_FIRST_NUMBERS..facts].fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    fn page() -> SeriesRootPage<Vec<u8>> {
        let mut page = SeriesRootPage::on(vec![0; PAGE]);
        page.set_key_length(16);
        page.set_facts(b"facts");
        page.set_index_pages(&[40]);
        page.set_root_pages(&[41, 42, 43]);
        page.set_open_first_number(500);
        page.set_next_number(700);
        page.set_open_data_pages(&[50, 51], &[500, 580], 107);
        page.inline_room_mut()[..6].copy_from_slice(b"newest");
        page.set_inline(6, 2);
        page
    }

    #[test]
    fn the_root_of_a_series_is_read_as_it_was_written() {
        let page = page();
        assert_eq!(page.next_number(), 700);
        assert_eq!(page.key_length(), 16);
        assert_eq!(page.facts(), b"facts");
        assert_eq!(page.index_pages().iter().collect::<Vec<_>>(), [40]);
        assert_eq!(page.root_pages().iter().collect::<Vec<_>>(), [41, 42, 43]);
        assert_eq!(page.open_first_number(), 500);
        assert_eq!(page.open_pages().iter().collect::<Vec<_>>(), [50, 51]);
        let first_numbers = page.open_first_numbers();
        assert_eq!(first_numbers.iter().collect::<Vec<_>>(), [500, 580]);
        assert!(page.open_dead().is_empty());
        assert_eq!(page.inline(), b"newest");
        assert_eq!(page.inline_record_start(), 2);
        assert_eq!(page.inline_room(), PAGE - 1252 - 5);
    }

    #[test]
    fn the_facts_of_a_series_are_read_in_the_form_of_the_caller() {
        #[derive(Debug)]
        struct Counted;
        impl SeriesFacts for Counted {
            type View<'a> = u32;

            fn view(bytes: &[u8]) -> u32 {
                layout::u32_at(bytes, 0)
            }
        }
        let mut page = SeriesRootPage::<_, Counted>::on(vec![0; PAGE]);
        page.set_facts(&77u32.to_le_bytes());
        assert_eq!(page.facts(), 77);
        let page = SeriesRootPage::<_, AnyFacts>::on(page.bytes);
        assert_eq!(page.facts(), 77u32.to_le_bytes());
    }

    #[test]
    fn every_part_of_the_root_of_a_series_is_at_one_offset() {
        let page = page();
        let bytes = &page.bytes;
        assert_eq!(bytes[8..16], 700u64.to_le_bytes());
        assert_eq!(bytes[16..24], 500u64.to_le_bytes());
        assert_eq!(bytes[24..28], 16u32.to_le_bytes());
        assert_eq!(bytes[28..32], 5u32.to_le_bytes());
        assert_eq!(bytes[32..36], 1u32.to_le_bytes());
        assert_eq!(bytes[36..40], 3u32.to_le_bytes());
        assert_eq!(bytes[40..44], 2u32.to_le_bytes());
        assert_eq!(bytes[44..48], 0u32.to_le_bytes());
        assert_eq!(bytes[48..52], 6u32.to_le_bytes());
        assert_eq!(bytes[52..56], 2u32.to_le_bytes());
        assert_eq!(bytes[56..60], 40u32.to_le_bytes());
        assert_eq!(bytes[88..100], [41, 0, 0, 0, 42, 0, 0, 0, 43, 0, 0, 0]);
        assert_eq!(bytes[344..352], 500u64.to_le_bytes());
        assert_eq!(bytes[352..360], 580u64.to_le_bytes());
        assert_eq!(bytes[600..608], [50, 0, 0, 0, 51, 0, 0, 0]);
        assert_eq!(bytes[1240..1244], 107u32.to_le_bytes());
        assert_eq!(bytes[1252..1258], *b"newest");
        assert!(bytes[1258..PAGE - 5].iter().all(|&byte| byte == 0));
        assert_eq!(bytes[PAGE - 5..], *b"facts");
    }

    #[test]
    fn the_records_and_the_bytes_of_the_open_chunk_follow_from_what_the_root_states() {
        let mut page = page();
        assert_eq!(page.open_records(), 200);
        assert_eq!(page.open_byte_length(), 2 * (PAGE as u64 - 12) - 107 + 6);
        page.mark_open_dead(650, 23);
        page.mark_open_dead(510, 23);
        page.mark_open_dead(699, 23);
        assert_eq!(page.open_dead().iter().collect::<Vec<_>>(), [510, 650, 699]);
        assert_eq!(page.bytes[728..736], 510u64.to_le_bytes());
        assert_eq!(page.open_records(), 197);
        assert_eq!(page.open_dead_bytes(), 69);
        assert_eq!(page.bytes[1244..1252], 69u64.to_le_bytes());
    }

    #[test]
    fn a_series_with_no_record_has_an_open_chunk_of_zeros() {
        let mut page = page();
        page.mark_open_dead(510, 23);
        page.clear_open();
        assert_eq!(page.open_first_number(), 0);
        assert_eq!(page.open_records(), 0);
        assert_eq!(page.open_byte_length(), 0);
        assert!(page.open_pages().is_empty());
        assert!(page.open_dead().is_empty());
        assert!(page.inline().is_empty());
        assert!(page.bytes[16..24].iter().all(|&byte| byte == 0));
        assert!(page.bytes[40..56].iter().all(|&byte| byte == 0));
        assert!(page.bytes[344..PAGE - 5].iter().all(|&byte| byte == 0));
        assert_eq!(page.next_number(), 700);
        assert_eq!(page.key_length(), 16);
        assert_eq!(page.facts(), b"facts");
        assert_eq!(page.index_pages().iter().collect::<Vec<_>>(), [40]);
        assert_eq!(page.root_pages().iter().collect::<Vec<_>>(), [41, 42, 43]);
    }

    #[test]
    fn a_list_that_gets_shorter_leaves_zeros_after_it() {
        let mut page = page();
        page.set_root_pages(&[44]);
        page.set_index_pages(&[]);
        page.set_facts(b"f");
        assert_eq!(page.root_pages().iter().collect::<Vec<_>>(), [44]);
        assert!(page.bytes[56..88].iter().all(|&byte| byte == 0));
        assert!(page.bytes[92..344].iter().all(|&byte| byte == 0));
        assert_eq!(page.facts(), b"f");
        assert!(page.bytes[1258..PAGE - 1].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn the_facts_of_a_series_take_their_room_from_the_newest_bytes() {
        let mut page = page();
        let room = page.inline_room();
        page.set_facts(&[7; 105]);
        assert_eq!(page.inline_room(), room - 100);
        assert_eq!(page.inline_room_mut().len(), room - 100);
        assert_eq!(page.facts(), [7; 105]);
        assert_eq!(page.inline(), b"newest");
        page.set_facts(&[]);
        assert_eq!(page.inline_room(), PAGE - 1252);
        assert!(page.bytes[1258..].iter().all(|&byte| byte == 0));
    }

    #[test]
    #[should_panic(expected = "the facts of a series beside the newest bytes")]
    fn the_facts_of_a_series_do_not_take_the_place_of_the_newest_bytes() {
        let mut page = page();
        page.set_facts(&[7; PAGE - 1252 - 5]);
    }

    #[test]
    #[should_panic(expected = "the facts of a series within their limit")]
    fn the_facts_of_a_series_have_a_limit() {
        let mut page = SeriesRootPage::<_, AnyFacts>::on(vec![0; 16384]);
        page.set_facts(&[7; MAX_FACTS + 1]);
    }

    #[test]
    #[should_panic(expected = "the dead numbers of the open chunk")]
    fn the_open_chunk_takes_no_dead_number_past_its_room() {
        let mut page = page();
        for number in 500..=500 + OPEN_DEAD as u64 {
            page.mark_open_dead(number, 23);
        }
    }

    #[test]
    #[should_panic(expected = "the data pages of the open chunk")]
    fn the_open_chunk_takes_no_data_page_past_its_room() {
        let mut page = page();
        page.set_open_data_pages(&[60; OPEN_DATA_PAGES + 1], &[600; OPEN_DATA_PAGES + 1], 0);
    }
}
