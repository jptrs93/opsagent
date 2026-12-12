use crate::pages::layout::{self as layout, CHECKSUM, U64s};
use crate::pages::sealed_chunk_roots::Scheme;

// A data page of a chunk of the scheme write-ordered: a part of the blob of
// the chunk, which is its records one after the other. A record can start
// in one page and end in a later one.
//
//    0  u64  checksum, of the bytes after it
//    8  u32  record_start   the offset in the page of the first record that
//                           starts in it, the page size where none does
//   12  the bytes of the blob, to the end of the page
#[derive(Debug)]
pub struct WriteOrderedDataPage<B> {
    pub bytes: B,
}

// The facts of the scheme write-ordered in a chunk root: for each data page,
// the number of the first record that starts in it, as a u64 each.
#[derive(Debug, Clone, Copy)]
pub struct WriteOrderedFacts<'a> {
    pub first_numbers: U64s<'a>,
}

const RECORD_START: usize = CHECKSUM;
pub const BLOB: usize = RECORD_START + 4;

const _: () = assert!(BLOB == 12);

#[derive(Debug, Clone, Copy)]
pub struct WriteOrdered;

impl Scheme for WriteOrdered {
    const ID: u32 = 1;
    type Facts<'a> = WriteOrderedFacts<'a>;

    fn facts(bytes: &[u8]) -> WriteOrderedFacts<'_> {
        WriteOrderedFacts {
            first_numbers: U64s::at(bytes, 0, bytes.len() / 8),
        }
    }
}

impl WriteOrdered {
    pub fn facts_bytes(first_numbers: &[u64]) -> Vec<u8> {
        let mut bytes = vec![0; 8 * first_numbers.len()];
        layout::put_u64s(&mut bytes, 0, first_numbers);
        bytes
    }
}

impl<B: AsRef<[u8]>> WriteOrderedDataPage<B> {
    pub fn record_start(&self) -> u32 {
        layout::u32_at(self.bytes.as_ref(), RECORD_START)
    }

    pub fn blob(&self) -> &[u8] {
        &self.bytes.as_ref()[BLOB..]
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> WriteOrderedDataPage<B> {
    pub fn set_record_start(&mut self, record_start: u32) {
        let bytes = self.bytes.as_mut();
        let within = BLOB..=bytes.len();
        assert!(
            within.contains(&(record_start as usize)),
            "a record starts in the blob of the page, or in none of it"
        );
        layout::put_u32(bytes, RECORD_START, record_start);
    }

    pub fn blob_mut(&mut self) -> &mut [u8] {
        &mut self.bytes.as_mut()[BLOB..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    #[test]
    fn a_data_page_is_where_its_first_record_starts_and_then_the_bytes_of_the_blob() {
        let mut page = WriteOrderedDataPage {
            bytes: vec![0; PAGE],
        };
        page.set_record_start(40);
        page.blob_mut()[..3].copy_from_slice(b"abc");
        assert_eq!(page.bytes[8..12], 40u32.to_le_bytes());
        assert_eq!(page.bytes[12..15], *b"abc");
        assert_eq!(page.record_start(), 40);
        assert_eq!(page.blob().len(), PAGE - 12);
        assert_eq!(page.blob()[..3], *b"abc");
    }

    #[test]
    fn a_data_page_in_which_no_record_starts_states_the_size_of_a_page() {
        let mut page = WriteOrderedDataPage {
            bytes: vec![0; PAGE],
        };
        page.set_record_start(PAGE as u32);
        assert_eq!(page.record_start(), PAGE as u32);
    }

    #[test]
    #[should_panic(expected = "a record starts in the blob of the page")]
    fn a_record_does_not_start_before_the_blob() {
        let mut page = WriteOrderedDataPage {
            bytes: vec![0; PAGE],
        };
        page.set_record_start(11);
    }

    #[test]
    fn the_facts_of_the_scheme_are_the_first_number_of_each_data_page() {
        let bytes = WriteOrdered::facts_bytes(&[3, 90]);
        assert_eq!(bytes.len(), 16);
        assert_eq!(bytes[..8], 3u64.to_le_bytes());
        let facts = WriteOrdered::facts(&bytes);
        assert_eq!(facts.first_numbers.iter().collect::<Vec<_>>(), [3, 90]);
    }
}
