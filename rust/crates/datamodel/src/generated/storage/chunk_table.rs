// @generated from datamodel/storage/chunk_table.dm. Do not edit.

use crate::codec::{self, Malformed, Reader};
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeriesRoot {
    pub head: SeriesHead,
    pub chunk: Option<ChunkRoot>,
}

impl SeriesRoot {
    pub fn encode(&self, out: &mut Vec<u8>) {
        let body = self.head.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 1, body);
            self.head.encode(out);
        }
        if let Some(value) = &self.chunk {
            codec::put_len_tag(out, 2, value.encoded_len());
            value.encode(out);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        let body = self.head.encoded_len();
        if body != 0 {
            len += codec::len_field_len(1, body);
        }
        if let Some(value) = &self.chunk {
            len += codec::len_field_len(2, value.encoded_len());
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let head = SeriesHead::decode(codec::nonempty(fields.len_field(1)?)?)?;
        let chunk = match fields.len_field(2)? {
            Some(body) => Some(ChunkRoot::decode(body)?),
            None => None,
        };
        fields.finish()?;
        Ok(Self { head, chunk })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeriesHead {
    pub key_length: u32,
    pub next_number: core::PositiveU64,
    pub facts: Option<core::NonEmptyBytes>,
    pub chunk_index: ChunkIndex,
}

impl SeriesHead {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.key_length != 0 {
            codec::put_varint_field(out, 1, u64::from(self.key_length));
        }
        if self.next_number.0 != 0 {
            codec::put_varint_field(out, 2, self.next_number.0);
        }
        if let Some(value) = &self.facts {
            codec::put_len_field(out, 3, &value.0);
        }
        let body = self.chunk_index.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 4, body);
            self.chunk_index.encode(out);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.key_length != 0 {
            len += codec::varint_field_len(1, u64::from(self.key_length));
        }
        if self.next_number.0 != 0 {
            len += codec::varint_field_len(2, self.next_number.0);
        }
        if let Some(value) = &self.facts {
            len += codec::len_field_len(3, value.0.len());
        }
        let body = self.chunk_index.encoded_len();
        if body != 0 {
            len += codec::len_field_len(4, body);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let key_length = codec::u32_of(codec::nonzero(fields.varint_field(1)?)?)?;
        let next_number = core::PositiveU64(codec::nonzero(fields.varint_field(2)?)?);
        let facts = fields
            .len_field(3)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        let chunk_index = ChunkIndex::decode(codec::nonempty(fields.len_field(4)?)?)?;
        fields.finish()?;
        Ok(Self {
            key_length,
            next_number,
            facts,
            chunk_index,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkIndex {
    pub chunks: Vec<u32>,
    pub chunk_indexes: Vec<u32>,
}

impl ChunkIndex {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if !self.chunks.is_empty() {
            let list: usize = self
                .chunks
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            codec::put_len_tag(out, 1, list);
            for item in &self.chunks {
                codec::put_varint(out, u64::from(*item));
            }
        }
        if !self.chunk_indexes.is_empty() {
            let list: usize = self
                .chunk_indexes
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            codec::put_len_tag(out, 2, list);
            for item in &self.chunk_indexes {
                codec::put_varint(out, u64::from(*item));
            }
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if !self.chunks.is_empty() {
            let list: usize = self
                .chunks
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            len += codec::len_field_len(1, list);
        }
        if !self.chunk_indexes.is_empty() {
            let list: usize = self
                .chunk_indexes
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            len += codec::len_field_len(2, list);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let mut chunks = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(1)?)?);
        while !items.is_empty() {
            chunks.push(codec::u32_of(items.varint()?)?);
        }
        let mut chunk_indexes = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(2)?)?);
        while !items.is_empty() {
            chunk_indexes.push(codec::u32_of(items.varint()?)?);
        }
        fields.finish()?;
        Ok(Self {
            chunks,
            chunk_indexes,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkRoot {
    pub scheme: ChunkScheme,
    pub records: core::PositiveU32,
    pub byte_length: core::PositiveU64,
    pub data: Option<core::NonEmptyBytes>,
    pub data_ext_pages: Vec<u32>,
    pub scheme_facts: Option<core::NonEmptyBytes>,
    pub range: Option<core::NonEmptyBytes>,
}

impl ChunkRoot {
    pub fn encode(&self, out: &mut Vec<u8>) {
        codec::put_varint_field(out, 1, self.scheme as u64);
        if self.records.0 != 0 {
            codec::put_varint_field(out, 2, u64::from(self.records.0));
        }
        if self.byte_length.0 != 0 {
            codec::put_varint_field(out, 3, self.byte_length.0);
        }
        if let Some(value) = &self.data {
            codec::put_len_field(out, 4, &value.0);
        }
        if !self.data_ext_pages.is_empty() {
            let list: usize = self
                .data_ext_pages
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            codec::put_len_tag(out, 5, list);
            for item in &self.data_ext_pages {
                codec::put_varint(out, u64::from(*item));
            }
        }
        if let Some(value) = &self.scheme_facts {
            codec::put_len_field(out, 6, &value.0);
        }
        if let Some(value) = &self.range {
            codec::put_len_field(out, 7, &value.0);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        len += codec::varint_field_len(1, self.scheme as u64);
        if self.records.0 != 0 {
            len += codec::varint_field_len(2, u64::from(self.records.0));
        }
        if self.byte_length.0 != 0 {
            len += codec::varint_field_len(3, self.byte_length.0);
        }
        if let Some(value) = &self.data {
            len += codec::len_field_len(4, value.0.len());
        }
        if !self.data_ext_pages.is_empty() {
            let list: usize = self
                .data_ext_pages
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            len += codec::len_field_len(5, list);
        }
        if let Some(value) = &self.scheme_facts {
            len += codec::len_field_len(6, value.0.len());
        }
        if let Some(value) = &self.range {
            len += codec::len_field_len(7, value.0.len());
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let scheme = ChunkScheme::decode(fields.varint_field(1)?.ok_or(Malformed)?)?;
        let records = core::PositiveU32(codec::u32_of(codec::nonzero(fields.varint_field(2)?)?)?);
        let byte_length = core::PositiveU64(codec::nonzero(fields.varint_field(3)?)?);
        let data = fields
            .len_field(4)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        let mut data_ext_pages = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(5)?)?);
        while !items.is_empty() {
            data_ext_pages.push(codec::u32_of(items.varint()?)?);
        }
        let scheme_facts = fields
            .len_field(6)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        let range = fields
            .len_field(7)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        fields.finish()?;
        Ok(Self {
            scheme,
            records,
            byte_length,
            data,
            data_ext_pages,
            scheme_facts,
            range,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum ChunkScheme {
    WriteOrdered = 1,
}

impl ChunkScheme {
    pub fn decode(value: u64) -> Result<Self, Malformed> {
        match value {
            1 => Ok(Self::WriteOrdered),
            _ => Err(Malformed),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteOrderedFacts {
    pub first_numbers: Vec<u64>,
    pub data_record_start: u32,
    pub dead_bytes: u64,
}

impl WriteOrderedFacts {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if !self.first_numbers.is_empty() {
            let list: usize = self
                .first_numbers
                .iter()
                .map(|item| codec::varint_len(*item))
                .sum();
            codec::put_len_tag(out, 1, list);
            for item in &self.first_numbers {
                codec::put_varint(out, *item);
            }
        }
        if self.data_record_start != 0 {
            codec::put_varint_field(out, 2, u64::from(self.data_record_start));
        }
        if self.dead_bytes != 0 {
            codec::put_varint_field(out, 3, self.dead_bytes);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if !self.first_numbers.is_empty() {
            let list: usize = self
                .first_numbers
                .iter()
                .map(|item| codec::varint_len(*item))
                .sum();
            len += codec::len_field_len(1, list);
        }
        if self.data_record_start != 0 {
            len += codec::varint_field_len(2, u64::from(self.data_record_start));
        }
        if self.dead_bytes != 0 {
            len += codec::varint_field_len(3, self.dead_bytes);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let mut first_numbers = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(1)?)?);
        while !items.is_empty() {
            first_numbers.push(items.varint()?);
        }
        let data_record_start = codec::u32_of(codec::nonzero(fields.varint_field(2)?)?)?;
        let dead_bytes = codec::nonzero(fields.varint_field(3)?)?;
        fields.finish()?;
        Ok(Self {
            first_numbers,
            data_record_start,
            dead_bytes,
        })
    }
}
