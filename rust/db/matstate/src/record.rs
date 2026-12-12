use datamodel::codec::{self as wire, Reader};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Record {
    pub number: u64,
    pub key: Vec<u8>,
    pub bytes: Vec<u8>,
}

impl Record {
    fn encoded_length(&self) -> usize {
        wire::varint_len(self.number) + self.key.len() + self.bytes.len()
    }

    pub(crate) fn framed_length(&self) -> usize {
        wire::len_prefixed_len(self.encoded_length())
    }

    pub(crate) fn write_framed(&self, out: &mut [u8]) -> usize {
        assert!(self.number > 0, "the number of a record is not 0");
        assert!(
            !self.key.is_empty() || !self.bytes.is_empty(),
            "a record holds a byte"
        );
        let len = self.encoded_length();
        let prefix = wire::write_varint(out, len as u64);
        let body = &mut out[prefix..prefix + len];
        let at = wire::write_varint(body, self.number);
        let (key, bytes) = body[at..].split_at_mut(self.key.len());
        key.copy_from_slice(&self.key);
        bytes.copy_from_slice(&self.bytes);
        prefix + len
    }
}

pub(crate) fn number_of(encoded: &[u8]) -> u64 {
    Reader::new(encoded).varint().expect("a record number")
}

pub(crate) fn parts(encoded: &[u8], key_length: usize) -> (u64, &[u8], &[u8]) {
    let mut rest = Reader::new(encoded);
    let number = rest.varint().expect("a record number");
    let (key, bytes) = encoded[encoded.len() - rest.len()..].split_at(key_length);
    (number, key, bytes)
}

pub(crate) fn decode(encoded: &[u8], key_length: usize) -> Record {
    let (number, key, bytes) = parts(encoded, key_length);
    Record {
        number,
        key: key.to_vec(),
        bytes: bytes.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(number: u64, key: &[u8], bytes: &[u8]) -> Vec<u8> {
        let record = Record {
            number,
            key: key.to_vec(),
            bytes: bytes.to_vec(),
        };
        let mut out = vec![0; record.framed_length()];
        assert_eq!(record.write_framed(&mut out), out.len());
        Reader::new(&out).len_prefixed().unwrap().to_vec()
    }

    #[test]
    fn a_record_is_its_number_then_its_key_then_its_bytes() {
        let record = encoded(300, b"key", b"bytes");
        assert_eq!(record, [&[0xac, 2][..], b"key", b"bytes"].concat());
        assert_eq!(number_of(&record), 300);
        let decoded = decode(&record, 3);
        assert_eq!((decoded.number, &decoded.key[..]), (300, &b"key"[..]));
        assert_eq!(decoded.bytes, b"bytes");
    }

    #[test]
    fn a_record_with_no_key_or_with_no_bytes_is_read_as_it_was_written() {
        let no_key = decode(&encoded(1, b"", b"b"), 0);
        assert_eq!((no_key.key, no_key.bytes), (Vec::new(), b"b".to_vec()));
        let no_bytes = decode(&encoded(u64::MAX, b"k", b""), 1);
        assert_eq!((no_bytes.number, no_bytes.key), (u64::MAX, b"k".to_vec()));
        assert_eq!(no_bytes.bytes, []);
    }
}
