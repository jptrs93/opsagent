use crate::pages::layout::{self as layout, CHECKSUM, U32s};

// The root slot, pages 0 and 1 of the file. Every integer is little-endian.
//
//    0  u64  checksum, of the bytes after it
//    8  u64  root_seq
//   16  u64  written_checksum
//   24  u32  format
//   28  u32  page_size
//   32  u32  series_count
//   36  u32  facts_len
//   40  u32  written_count
//   44  u32  query_index_series_count
//   48  series[series_count]                       u32 id, u32 page
//       query_index_series[query_index_series_count] u32 page per index.
//       The index ID is in the referenced series root.
//       facts[facts_len]        the facts of the state, as the caller gave them
//       written[written_count]  u32: the pages written since the root before
//       zeros to the end of the page
#[derive(Debug)]
pub struct RootSlotPage<B> {
    pub bytes: B,
}

const ROOT_SEQ: usize = CHECKSUM;
const WRITTEN_CHECKSUM: usize = ROOT_SEQ + 8;
const FORMAT: usize = WRITTEN_CHECKSUM + 8;
const PAGE_SIZE: usize = FORMAT + 4;
const SERIES_COUNT: usize = PAGE_SIZE + 4;
const FACTS_LEN: usize = SERIES_COUNT + 4;
const WRITTEN_COUNT: usize = FACTS_LEN + 4;
const QUERY_INDEX_SERIES_COUNT: usize = WRITTEN_COUNT + 4;
const SERIES: usize = QUERY_INDEX_SERIES_COUNT + 4;

pub(crate) const CURRENT_FORMAT: u32 = 5;

const SERIES_ID: usize = 0;
const SERIES_PAGE: usize = SERIES_ID + 4;
const SERIES_ENTRY: usize = SERIES_PAGE + 4;

const _: () = assert!(SERIES == 48);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeriesAt {
    pub id: u32,
    pub page: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct RootSlotParts<'a> {
    pub root_seq: u64,
    pub series: &'a [SeriesAt],
    pub query_index_series: &'a [u32],
    pub facts: &'a [u8],
    pub written: &'a [u32],
    pub written_checksum: u64,
}

impl RootSlotParts<'_> {
    pub fn length(&self) -> usize {
        Self::base_length(
            self.series.len(),
            self.query_index_series.len(),
            self.facts.len(),
        ) + 4 * self.written.len()
    }

    pub(crate) fn base_length(series: usize, indexes: usize, facts: usize) -> usize {
        SERIES + SERIES_ENTRY * series + 4 * indexes + facts
    }
}

impl<B: AsRef<[u8]>> RootSlotPage<B> {
    fn count(&self, at: usize) -> usize {
        layout::u32_at(self.bytes.as_ref(), at) as usize
    }

    fn query_indexes_at(&self) -> usize {
        SERIES + SERIES_ENTRY * self.count(SERIES_COUNT)
    }

    fn facts_at(&self) -> usize {
        self.query_indexes_at() + 4 * self.count(QUERY_INDEX_SERIES_COUNT)
    }

    pub fn root_seq(&self) -> u64 {
        layout::u64_at(self.bytes.as_ref(), ROOT_SEQ)
    }

    pub fn format(&self) -> u32 {
        layout::u32_at(self.bytes.as_ref(), FORMAT)
    }

    pub fn page_size(&self) -> u32 {
        layout::u32_at(self.bytes.as_ref(), PAGE_SIZE)
    }

    pub fn series(&self) -> impl ExactSizeIterator<Item = SeriesAt> + '_ {
        let bytes = self.bytes.as_ref();
        (0..self.count(SERIES_COUNT)).map(move |place| {
            let entry = SERIES + SERIES_ENTRY * place;
            SeriesAt {
                id: layout::u32_at(bytes, entry + SERIES_ID),
                page: layout::u32_at(bytes, entry + SERIES_PAGE),
            }
        })
    }

    pub fn query_index_series(&self) -> U32s<'_> {
        U32s::at(
            self.bytes.as_ref(),
            self.query_indexes_at(),
            self.count(QUERY_INDEX_SERIES_COUNT),
        )
    }

    pub fn facts(&self) -> &[u8] {
        let at = self.facts_at();
        &self.bytes.as_ref()[at..at + self.count(FACTS_LEN)]
    }

    pub fn written(&self) -> U32s<'_> {
        let at = self.facts_at() + self.count(FACTS_LEN);
        U32s::at(self.bytes.as_ref(), at, self.count(WRITTEN_COUNT))
    }

    pub fn written_checksum(&self) -> u64 {
        layout::u64_at(self.bytes.as_ref(), WRITTEN_CHECKSUM)
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> RootSlotPage<B> {
    pub fn write(&mut self, root: &RootSlotParts<'_>) {
        let bytes = self.bytes.as_mut();
        assert!(root.length() <= bytes.len(), "a root within its slot");
        bytes[CHECKSUM..].fill(0);
        let page_size = bytes.len() as u32;
        layout::put_u64(bytes, ROOT_SEQ, root.root_seq);
        layout::put_u64(bytes, WRITTEN_CHECKSUM, root.written_checksum);
        layout::put_u32(bytes, FORMAT, CURRENT_FORMAT);
        layout::put_u32(bytes, PAGE_SIZE, page_size);
        layout::put_u32(bytes, SERIES_COUNT, root.series.len() as u32);
        layout::put_u32(bytes, FACTS_LEN, root.facts.len() as u32);
        layout::put_u32(bytes, WRITTEN_COUNT, root.written.len() as u32);
        layout::put_u32(
            bytes,
            QUERY_INDEX_SERIES_COUNT,
            root.query_index_series.len() as u32,
        );
        for (place, series) in root.series.iter().enumerate() {
            let entry = SERIES + SERIES_ENTRY * place;
            layout::put_u32(bytes, entry + SERIES_ID, series.id);
            layout::put_u32(bytes, entry + SERIES_PAGE, series.page);
        }
        let indexes = SERIES + SERIES_ENTRY * root.series.len();
        layout::put_u32s(bytes, indexes, root.query_index_series);
        let facts = indexes + 4 * root.query_index_series.len();
        let written = facts + root.facts.len();
        bytes[facts..written].copy_from_slice(root.facts);
        layout::put_u32s(bytes, written, root.written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    fn parts<'a>(series: &'a [SeriesAt], written: &'a [u32]) -> RootSlotParts<'a> {
        RootSlotParts {
            root_seq: 9,
            series,
            query_index_series: &[31, 42],
            facts: b"facts",
            written,
            written_checksum: 0x1122_3344_5566_7788,
        }
    }

    #[test]
    fn a_root_slot_is_read_as_it_was_written() {
        let series = [SeriesAt { id: 1, page: 2 }, SeriesAt { id: 4, page: 7 }];
        let mut page = RootSlotPage {
            bytes: vec![0xff; PAGE],
        };
        page.write(&parts(&series, &[11, 12, 13]));
        assert_eq!(page.root_seq(), 9);
        assert_eq!(page.format(), 5);
        assert_eq!(page.page_size(), PAGE as u32);
        assert_eq!(page.series().collect::<Vec<_>>(), series);
        assert_eq!(
            page.query_index_series().iter().collect::<Vec<_>>(),
            [31, 42]
        );
        assert_eq!(page.facts(), b"facts");
        assert_eq!(page.written().iter().collect::<Vec<_>>(), [11, 12, 13]);
        assert_eq!(page.written_checksum(), 0x1122_3344_5566_7788);
    }

    #[test]
    fn query_index_page_numbers_immediately_follow_the_series_entries() {
        let series = [SeriesAt { id: 1, page: 2 }];
        let mut page = RootSlotPage {
            bytes: vec![0xff; PAGE],
        };
        page.write(&parts(&series, &[11]));
        let bytes = &page.bytes;
        assert_eq!(bytes[8..16], 9u64.to_le_bytes());
        assert_eq!(bytes[16..24], 0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(bytes[24..28], 5u32.to_le_bytes());
        assert_eq!(bytes[28..32], (PAGE as u32).to_le_bytes());
        assert_eq!(bytes[32..36], 1u32.to_le_bytes());
        assert_eq!(bytes[36..40], 5u32.to_le_bytes());
        assert_eq!(bytes[40..44], 1u32.to_le_bytes());
        assert_eq!(bytes[44..48], 2u32.to_le_bytes());
        assert_eq!(bytes[48..56], [1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(bytes[56..60], 31u32.to_le_bytes());
        assert_eq!(bytes[60..64], 42u32.to_le_bytes());
        assert_eq!(bytes[64..69], *b"facts");
        assert_eq!(bytes[69..73], 11u32.to_le_bytes());
        assert!(bytes[73..].iter().all(|&byte| byte == 0));
        assert_eq!(parts(&series, &[11]).length(), 73);
    }

    #[test]
    #[should_panic(expected = "a root within its slot")]
    fn a_root_larger_than_its_slot_is_not_written() {
        let written = vec![0; PAGE / 4];
        let mut page = RootSlotPage {
            bytes: vec![0; PAGE],
        };
        page.write(&parts(&[], &written));
    }
}
