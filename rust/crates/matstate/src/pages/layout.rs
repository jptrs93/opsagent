use crate::checksum;

pub const CHECKSUM: usize = checksum::CHECKSUM;

pub fn checksum_holds(page: &[u8]) -> bool {
    checksum::checked(page).is_ok()
}

pub fn write_checksum(page: &mut [u8]) {
    let checksum = checksum::extend_checksum(0, &page[CHECKSUM..]);
    put_u64(page, 0, checksum);
}

pub fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(*bytes[at..].first_chunk().expect("2 bytes"))
}

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk().expect("4 bytes"))
}

pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(*bytes[at..].first_chunk().expect("8 bytes"))
}

pub fn put_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u32s(bytes: &mut [u8], at: usize, numbers: &[u32]) {
    for (place, &number) in numbers.iter().enumerate() {
        put_u32(bytes, at + 4 * place, number);
    }
}

pub(crate) fn resolve(bytes: &mut [u8], at: usize, count: usize, resolve: &impl Fn(u32) -> u32) {
    for entry in bytes[at..at + count * 4].as_chunks_mut::<4>().0 {
        let number = u32_at(entry, 0);
        if number & crate::buffer::SLOT != 0 {
            put_u32(entry, 0, resolve(number));
        }
    }
}

pub fn put_u64s(bytes: &mut [u8], at: usize, numbers: &[u64]) {
    for (place, &number) in numbers.iter().enumerate() {
        put_u64(bytes, at + 8 * place, number);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct U32s<'a> {
    pub numbers: &'a [[u8; 4]],
}

impl<'a> U32s<'a> {
    pub fn at(bytes: &'a [u8], at: usize, count: usize) -> Self {
        let (numbers, _) = bytes[at..at + 4 * count].as_chunks();
        Self { numbers }
    }

    pub fn len(self) -> usize {
        self.numbers.len()
    }

    pub fn is_empty(self) -> bool {
        self.numbers.is_empty()
    }

    pub fn get(self, at: usize) -> u32 {
        u32::from_le_bytes(self.numbers[at])
    }

    pub fn iter(self) -> impl DoubleEndedIterator<Item = u32> + ExactSizeIterator + 'a {
        self.numbers
            .iter()
            .map(|number| u32::from_le_bytes(*number))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct U64s<'a> {
    pub numbers: &'a [[u8; 8]],
}

impl<'a> U64s<'a> {
    pub fn at(bytes: &'a [u8], at: usize, count: usize) -> Self {
        let (numbers, _) = bytes[at..at + 8 * count].as_chunks();
        Self { numbers }
    }

    pub fn len(self) -> usize {
        self.numbers.len()
    }

    pub fn is_empty(self) -> bool {
        self.numbers.is_empty()
    }

    pub fn get(self, at: usize) -> u64 {
        u64::from_le_bytes(self.numbers[at])
    }

    pub fn iter(self) -> impl DoubleEndedIterator<Item = u64> + ExactSizeIterator + 'a {
        self.numbers
            .iter()
            .map(|number| u64::from_le_bytes(*number))
    }

    pub fn search(self, number: u64) -> Result<usize, usize> {
        let held = |held: &[u8; 8]| u64::from_le_bytes(*held);
        self.numbers.binary_search_by_key(&number, held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_where_it_was_put_with_its_low_byte_first() {
        let mut bytes = [0; 16];
        put_u16(&mut bytes, 1, 0x0102);
        put_u32(&mut bytes, 3, 0x0304_0506);
        put_u64(&mut bytes, 7, 0x0708_090a_0b0c_0d0e);
        assert_eq!(bytes[1..3], [2, 1]);
        assert_eq!(bytes[3..7], [6, 5, 4, 3]);
        assert_eq!(bytes[7..15], [14, 13, 12, 11, 10, 9, 8, 7]);
        assert_eq!(u16_at(&bytes, 1), 0x0102);
        assert_eq!(u32_at(&bytes, 3), 0x0304_0506);
        assert_eq!(u64_at(&bytes, 7), 0x0708_090a_0b0c_0d0e);
    }

    #[test]
    fn a_list_of_numbers_is_a_view_on_the_bytes_that_hold_it() {
        let mut bytes = [0; 40];
        put_u32s(&mut bytes, 2, &[7, 8, 9]);
        put_u64s(&mut bytes, 14, &[10, 20, 30]);
        let pages = U32s::at(&bytes, 2, 3);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages.get(1), 8);
        assert_eq!(pages.iter().collect::<Vec<_>>(), [7, 8, 9]);
        let numbers = U64s::at(&bytes, 14, 3);
        assert_eq!(numbers.iter().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(numbers.search(20), Ok(1));
        assert_eq!(numbers.search(25), Err(2));
        assert!(U32s::at(&bytes, 2, 0).is_empty());
        assert!(U64s::at(&bytes, 14, 0).is_empty());
    }

    #[test]
    fn the_checksum_of_a_page_is_of_the_bytes_after_it() {
        let mut page = vec![0; 64];
        page[20] = 1;
        assert!(!checksum_holds(&page));
        write_checksum(&mut page);
        assert!(checksum_holds(&page));
        page[21] = 1;
        assert!(!checksum_holds(&page));
    }
}
