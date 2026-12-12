// @generated from datamodel/storage/state_file.dm. Do not edit.

use crate::codec::{self, Malformed, Reader};
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Root {
    pub root_seq: core::PositiveU64,
    pub format: u32,
    pub page_size: core::PositiveU32,
    pub facts: Option<core::NonEmptyBytes>,
    pub series: Vec<Series>,
    pub written: Option<WrittenPages>,
}

impl Root {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.root_seq.0 != 0 {
            codec::put_varint_field(out, 1, self.root_seq.0);
        }
        if self.format != 0 {
            codec::put_varint_field(out, 2, u64::from(self.format));
        }
        if self.page_size.0 != 0 {
            codec::put_varint_field(out, 3, u64::from(self.page_size.0));
        }
        if let Some(value) = &self.facts {
            codec::put_len_field(out, 4, &value.0);
        }
        if !self.series.is_empty() {
            let list: usize = self
                .series
                .iter()
                .map(|item| codec::len_prefixed_len(item.encoded_len()))
                .sum();
            codec::put_len_tag(out, 5, list);
            for item in &self.series {
                codec::put_varint(out, item.encoded_len() as u64);
                item.encode(out);
            }
        }
        if let Some(value) = &self.written {
            codec::put_len_tag(out, 6, value.encoded_len());
            value.encode(out);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.root_seq.0 != 0 {
            len += codec::varint_field_len(1, self.root_seq.0);
        }
        if self.format != 0 {
            len += codec::varint_field_len(2, u64::from(self.format));
        }
        if self.page_size.0 != 0 {
            len += codec::varint_field_len(3, u64::from(self.page_size.0));
        }
        if let Some(value) = &self.facts {
            len += codec::len_field_len(4, value.0.len());
        }
        if !self.series.is_empty() {
            let list: usize = self
                .series
                .iter()
                .map(|item| codec::len_prefixed_len(item.encoded_len()))
                .sum();
            len += codec::len_field_len(5, list);
        }
        if let Some(value) = &self.written {
            len += codec::len_field_len(6, value.encoded_len());
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let root_seq = core::PositiveU64(codec::nonzero(fields.varint_field(1)?)?);
        let format = codec::u32_of(codec::nonzero(fields.varint_field(2)?)?)?;
        let page_size = core::PositiveU32(codec::u32_of(codec::nonzero(fields.varint_field(3)?)?)?);
        let facts = fields
            .len_field(4)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        let mut series = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(5)?)?);
        while !items.is_empty() {
            series.push(Series::decode(items.len_prefixed()?)?);
        }
        let written = match fields.len_field(6)? {
            Some(body) => Some(WrittenPages::decode(body)?),
            None => None,
        };
        fields.finish()?;
        Ok(Self {
            root_seq,
            format,
            page_size,
            facts,
            series,
            written,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrittenPages {
    pub pages: Vec<u32>,
    pub checksum: u64,
}

impl WrittenPages {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if !self.pages.is_empty() {
            let list: usize = self
                .pages
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            codec::put_len_tag(out, 1, list);
            for item in &self.pages {
                codec::put_varint(out, u64::from(*item));
            }
        }
        if self.checksum != 0 {
            codec::put_varint_field(out, 2, self.checksum);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if !self.pages.is_empty() {
            let list: usize = self
                .pages
                .iter()
                .map(|item| codec::varint_len(u64::from(*item)))
                .sum();
            len += codec::len_field_len(1, list);
        }
        if self.checksum != 0 {
            len += codec::varint_field_len(2, self.checksum);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let mut pages = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(1)?)?);
        while !items.is_empty() {
            pages.push(codec::u32_of(items.varint()?)?);
        }
        let checksum = codec::nonzero(fields.varint_field(2)?)?;
        fields.finish()?;
        Ok(Self { pages, checksum })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Series {
    pub id: u32,
    pub table: u32,
}

impl Series {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.id != 0 {
            codec::put_varint_field(out, 1, u64::from(self.id));
        }
        if self.table != 0 {
            codec::put_varint_field(out, 2, u64::from(self.table));
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.id != 0 {
            len += codec::varint_field_len(1, u64::from(self.id));
        }
        if self.table != 0 {
            len += codec::varint_field_len(2, u64::from(self.table));
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let id = codec::u32_of(codec::nonzero(fields.varint_field(1)?)?)?;
        let table = codec::u32_of(codec::nonzero(fields.varint_field(2)?)?)?;
        fields.finish()?;
        Ok(Self { id, table })
    }
}
