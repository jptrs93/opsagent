pub mod patch;
const VARINT: u64 = 0;
const LEN: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

fn emit_varint(mut value: u64, mut emit: impl FnMut(u8)) {
    while value >= 0x80 {
        emit(value as u8 | 0x80);
        value >>= 7;
    }
    emit(value as u8);
}

pub fn put_varint(out: &mut Vec<u8>, value: u64) {
    emit_varint(value, |byte| out.push(byte));
}

/// Write into an existing slice and return the number of bytes used.
pub fn write_varint(out: &mut [u8], value: u64) -> usize {
    let mut at = 0;
    emit_varint(value, |byte| {
        out[at] = byte;
        at += 1;
    });
    at
}

pub fn put_varint_field(out: &mut Vec<u8>, tag: u32, value: u64) {
    put_varint(out, u64::from(tag) << 3 | VARINT);
    put_varint(out, value);
}

pub fn put_len_field(out: &mut Vec<u8>, tag: u32, bytes: &[u8]) {
    put_varint(out, u64::from(tag) << 3 | LEN);
    put_len_prefixed(out, bytes);
}

pub fn put_len_tag(out: &mut Vec<u8>, tag: u32, bytes: usize) {
    put_varint(out, u64::from(tag) << 3 | LEN);
    put_varint(out, bytes as u64);
}

pub fn put_len_prefixed(out: &mut Vec<u8>, bytes: &[u8]) {
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub fn varint_len(value: u64) -> usize {
    (64 - (value | 1).leading_zeros() as usize).div_ceil(7)
}

pub fn varint_field_len(tag: u32, value: u64) -> usize {
    varint_len(u64::from(tag) << 3 | VARINT) + varint_len(value)
}

pub fn len_field_len(tag: u32, bytes: usize) -> usize {
    varint_len(u64::from(tag) << 3 | LEN) + len_prefixed_len(bytes)
}

pub fn len_prefixed_len(bytes: usize) -> usize {
    varint_len(bytes as u64) + bytes
}

pub fn zigzag(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

pub fn unzigzag(value: u64) -> i64 {
    (value >> 1) as i64 ^ -((value & 1) as i64)
}

pub fn nonzero(field: Option<u64>) -> Result<u64, Malformed> {
    match field {
        Some(0) => Err(Malformed),
        Some(value) => Ok(value),
        None => Ok(0),
    }
}

pub fn nonempty(field: Option<&[u8]>) -> Result<&[u8], Malformed> {
    match field {
        Some([]) => Err(Malformed),
        Some(bytes) => Ok(bytes),
        None => Ok(&[]),
    }
}

pub fn nonzero_array<const N: usize>(field: Option<&[u8]>) -> Result<[u8; N], Malformed> {
    match field {
        Some(bytes) => {
            let array: [u8; N] = bytes.try_into().map_err(|_| Malformed)?;
            if array == [0; N] {
                return Err(Malformed);
            }
            Ok(array)
        }
        None => Ok([0; N]),
    }
}

pub fn u32_of(value: u64) -> Result<u32, Malformed> {
    u32::try_from(value).map_err(|_| Malformed)
}

pub fn u8_of(value: u64) -> Result<u8, Malformed> {
    u8::try_from(value).map_err(|_| Malformed)
}

pub fn bool_of(value: u64) -> Result<bool, Malformed> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Malformed),
    }
}

#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn finish(self) -> Result<(), Malformed> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(Malformed)
        }
    }

    pub fn varint(&mut self) -> Result<u64, Malformed> {
        let mut value = 0u64;
        for (at, &byte) in self.bytes.iter().enumerate().take(10) {
            let part = u64::from(byte & 0x7f);
            if at == 9 && part > 1 {
                return Err(Malformed);
            }
            value |= part << (7 * at);
            if byte & 0x80 == 0 {
                if at > 0 && byte == 0 {
                    return Err(Malformed);
                }
                self.bytes = &self.bytes[at + 1..];
                return Ok(value);
            }
        }
        Err(Malformed)
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8], Malformed> {
        let (bytes, rest) = self.bytes.split_at_checked(len).ok_or(Malformed)?;
        self.bytes = rest;
        Ok(bytes)
    }

    pub fn len_prefixed(&mut self) -> Result<&'a [u8], Malformed> {
        let length = usize::try_from(self.varint()?).map_err(|_| Malformed)?;
        self.take(length)
    }

    pub fn varint_field(&mut self, tag: u32) -> Result<Option<u64>, Malformed> {
        if self.at_field(tag, VARINT)? {
            self.varint().map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn len_field(&mut self, tag: u32) -> Result<Option<&'a [u8]>, Malformed> {
        if self.at_field(tag, LEN)? {
            self.len_prefixed().map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn next_tag(&self) -> Result<Option<u32>, Malformed> {
        if self.is_empty() {
            return Ok(None);
        }
        Ok(Some(u32_of(self.clone().varint()? >> 3)?))
    }

    pub fn at_field(&mut self, tag: u32, wire_type: u64) -> Result<bool, Malformed> {
        if self.bytes.is_empty() {
            return Ok(false);
        }
        let mut ahead = self.clone();
        let key = ahead.varint()?;
        let found = key >> 3;
        if found > u64::from(tag) {
            return Ok(false);
        }
        if found < u64::from(tag) || key & 7 != wire_type {
            return Err(Malformed);
        }
        self.bytes = ahead.bytes;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_varint_is_read_as_it_was_written() {
        for value in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
            let mut bytes = Vec::new();
            put_varint(&mut bytes, value);
            let mut reader = Reader::new(&bytes);
            assert_eq!(reader.varint(), Ok(value));
            assert!(reader.is_empty());
        }
    }

    #[test]
    fn the_length_of_a_varint_is_the_number_of_bytes_it_is_written_in() {
        let edges = (0..10).flat_map(|bytes| {
            let first_of_the_next = 1u64 << (7 * (bytes + 1)).min(63);
            [first_of_the_next - 1, first_of_the_next]
        });
        for value in edges.chain([0, 1, u64::MAX]) {
            let mut bytes = Vec::new();
            put_varint(&mut bytes, value);
            assert_eq!(varint_len(value), bytes.len(), "{value}");
            let mut fixed = [0; 10];
            let used = write_varint(&mut fixed, value);
            assert_eq!(&fixed[..used], bytes, "{value}");
        }
    }

    #[test]
    fn the_length_of_a_field_is_the_number_of_bytes_it_is_written_in() {
        for (tag, value) in [(1, 0), (15, 127), (16, 128), (2047, 16_383), (2048, 16_384)] {
            let mut bytes = Vec::new();
            put_varint_field(&mut bytes, tag, value);
            assert_eq!(varint_field_len(tag, value), bytes.len());
            for byte_length in [0, 1, 127, 128, 16_383, 16_384] {
                let mut bytes = Vec::new();
                put_len_field(&mut bytes, tag, &vec![7; byte_length]);
                assert_eq!(len_field_len(tag, byte_length), bytes.len());
                assert_eq!(
                    len_prefixed_len(byte_length),
                    bytes.len() - varint_len(u64::from(tag) << 3)
                );
            }
        }
    }

    #[test]
    fn a_varint_that_is_not_of_minimal_length_is_refused() {
        assert_eq!(Reader::new(&[0x80, 0x00]).varint(), Err(Malformed));
        assert_eq!(Reader::new(&[0x81, 0x80, 0x00]).varint(), Err(Malformed));
        assert_eq!(Reader::new(&[0x80]).varint(), Err(Malformed));
        let too_long = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02];
        assert_eq!(Reader::new(&too_long).varint(), Err(Malformed));
    }

    #[test]
    fn a_signed_number_is_read_as_it_was_written() {
        for value in [0, 1, -1, 1_765_324_800_000, i64::MAX, i64::MIN] {
            assert_eq!(unzigzag(zigzag(value)), value);
        }
        assert_eq!(zigzag(-1), 1);
    }

    #[test]
    fn fields_are_read_in_the_order_of_their_tags() {
        let mut bytes = Vec::new();
        put_varint_field(&mut bytes, 2, 7);
        put_len_field(&mut bytes, 5, b"abc");
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.varint_field(1), Ok(None));
        assert_eq!(reader.varint_field(2), Ok(Some(7)));
        assert_eq!(reader.len_field(4), Ok(None));
        assert_eq!(reader.len_field(5), Ok(Some(&b"abc"[..])));
        assert_eq!(reader.finish(), Ok(()));
    }

    #[test]
    fn a_field_out_of_order_or_of_another_wire_type_is_refused() {
        let mut bytes = Vec::new();
        put_varint_field(&mut bytes, 2, 7);
        put_varint_field(&mut bytes, 2, 8);
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.varint_field(2), Ok(Some(7)));
        assert_eq!(reader.varint_field(3), Err(Malformed));
        assert_eq!(Reader::new(&bytes).len_field(2), Err(Malformed));
        assert_eq!(Reader::new(&bytes).finish(), Err(Malformed));
    }
}
