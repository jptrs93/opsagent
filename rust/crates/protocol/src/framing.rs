//! Outer framing shared by the browser, native client and primary.
use crate::Error;
use bytes::{Bytes, BytesMut};

pub const CHUNK: usize = 16 * 1024;
pub const GUEST_LIMIT: usize = 64 * 1024;
pub const SESSION_LIMIT: usize = 8 * 1024 * 1024;
pub const SERVER_LIMIT: usize = 128 * 1024 * 1024;

/// Only the first chunk needs a new buffer for the prefix.
pub fn chunks(mut body: Bytes) -> Result<impl Iterator<Item = Bytes>, Error> {
    let size = u32::try_from(body.len()).map_err(|_| Error::Malformed)?;
    let n = body.len().min(CHUNK - 4);
    let mut first = BytesMut::with_capacity(4 + n);
    first.extend_from_slice(&size.to_be_bytes());
    first.extend_from_slice(&body.split_to(n));
    Ok(
        std::iter::once(first.freeze()).chain(std::iter::from_fn(move || {
            (!body.is_empty()).then(|| body.split_to(body.len().min(CHUNK)))
        })),
    )
}

#[derive(Debug, Default)]
pub struct Decoder {
    expected: usize,
    buffer: BytesMut,
}

impl Decoder {
    pub fn started(&self) -> bool {
        self.expected != 0
    }

    /// An error is terminal for this stream.
    pub fn push(&mut self, mut packet: Bytes, limit: usize) -> Result<Option<Bytes>, Error> {
        let len = packet.len();
        if len == 0 || len > CHUNK {
            return Err(Error::Malformed);
        }
        if !self.started() {
            let prefix = packet.get(..4).ok_or(Error::Malformed)?;
            self.expected = u32::from_be_bytes(prefix.try_into().unwrap()) as usize;
            if self.expected == 0 {
                return Err(Error::Malformed);
            }
            packet = packet.slice(4..);
        }
        let total = self.buffer.len() + packet.len();
        if self.expected > limit || total > self.expected || (total < self.expected && len != CHUNK)
        {
            return Err(Error::Malformed);
        }
        if total == self.expected && self.buffer.is_empty() {
            self.expected = 0;
            return Ok(Some(packet));
        }
        self.buffer.extend_from_slice(&packet);
        if total < self.expected {
            return Ok(None);
        }
        self.expected = 0;
        Ok(Some(std::mem::take(&mut self.buffer).freeze()))
    }
}

/// The count that precedes a message on a byte stream.
pub fn prefix(body: &[u8]) -> Result<Bytes, Error> {
    let size = u32::try_from(body.len()).map_err(|_| Error::Malformed)?;
    Ok(Bytes::copy_from_slice(&size.to_be_bytes()))
}

/// Messages on a byte stream that keeps no packet boundaries.
#[derive(Debug, Default)]
pub struct StreamDecoder {
    buffer: BytesMut,
}

impl StreamDecoder {
    pub fn started(&self) -> bool {
        !self.buffer.is_empty()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// An error is terminal for this stream. The count is checked before
    /// the body arrives.
    pub fn next(&mut self, limit: usize) -> Result<Option<Bytes>, Error> {
        let Some(count) = self.buffer.get(..4) else {
            return Ok(None);
        };
        let expected = u32::from_be_bytes(count.try_into().unwrap()) as usize;
        if expected == 0 || expected > limit {
            return Err(Error::Malformed);
        }
        if self.buffer.len() < 4 + expected {
            return Ok(None);
        }
        let mut message = self.buffer.split_to(4 + expected);
        Ok(Some(message.split_off(4).freeze()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_messages_split_and_joined_at_any_byte() {
        let bodies = [vec![7; 1], vec![8; 300], vec![9; CHUNK * 2 + 5]];
        let mut wire = Vec::new();
        for body in &bodies {
            wire.extend_from_slice(&prefix(body).unwrap());
            wire.extend_from_slice(body);
        }
        for step in [1, 3, 4, 5, 1000, wire.len()] {
            let mut d = StreamDecoder::default();
            let mut seen = Vec::new();
            for piece in wire.chunks(step) {
                d.push(piece);
                while let Some(body) = d.next(SESSION_LIMIT).unwrap() {
                    seen.push(body.to_vec());
                }
            }
            assert_eq!(seen, bodies);
            assert!(!d.started());
        }
    }
    #[test]
    fn stream_rejects_an_empty_or_oversized_count_before_the_body() {
        let mut d = StreamDecoder::default();
        d.push(&[0, 0, 0, 0]);
        assert!(d.next(GUEST_LIMIT).is_err());
        let mut d = StreamDecoder::default();
        d.push(&prefix(&vec![0; GUEST_LIMIT + 1]).unwrap());
        assert!(d.next(GUEST_LIMIT).is_err());
        let mut d = StreamDecoder::default();
        d.push(&[0, 0, 1]);
        assert_eq!(d.next(GUEST_LIMIT).unwrap(), None);
        assert!(d.started());
    }
    #[test]
    fn boundaries_and_back_to_back_messages() {
        let mut d = Decoder::default();
        for size in [1, CHUNK - 4, CHUNK - 3, CHUNK, CHUNK * 2 - 4, CHUNK * 3] {
            let data = Bytes::from(vec![13; size]);
            let mut packets = chunks(data.clone()).unwrap().peekable();
            while let Some(chunk) = packets.next() {
                let frame = d.push(chunk, size).unwrap();
                assert_eq!(frame, packets.peek().is_none().then(|| data.clone()));
            }
            assert!(!d.started());
        }
    }
    #[test]
    fn rejects_excess_short_and_mixed_chunks() {
        for bad in [
            vec![0; 3],
            vec![0; 4],
            vec![0, 0, 0, 2, 1],
            vec![0, 0, 0, 1, 1, 2],
            vec![0; CHUNK + 1],
        ] {
            assert!(Decoder::default().push(bad.into(), GUEST_LIMIT).is_err());
        }
        let mut d = Decoder::default();
        let start = chunks(vec![0; GUEST_LIMIT + 1].into())
            .unwrap()
            .next()
            .unwrap();
        assert!(d.push(start, GUEST_LIMIT).is_err());
        assert!(d.buffer.is_empty());
    }
}
