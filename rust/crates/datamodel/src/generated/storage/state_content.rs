// @generated from datamodel/storage/state_content.dm. Do not edit.

use crate::codec::{self, Malformed, Reader};
use crate::generated::entities::core;
use crate::generated::materialised;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StateFacts {
    pub block: materialised::BlockMeta,
    pub versions: Vec<VersionRange>,
}

impl StateFacts {
    pub fn encode(&self, out: &mut Vec<u8>) {
        let body = self.block.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 1, body);
            self.block.encode(out);
        }
        if !self.versions.is_empty() {
            let list: usize = self
                .versions
                .iter()
                .map(|item| codec::len_prefixed_len(item.encoded_len()))
                .sum();
            codec::put_len_tag(out, 2, list);
            for item in &self.versions {
                codec::put_varint(out, item.encoded_len() as u64);
                item.encode(out);
            }
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        let body = self.block.encoded_len();
        if body != 0 {
            len += codec::len_field_len(1, body);
        }
        if !self.versions.is_empty() {
            let list: usize = self
                .versions
                .iter()
                .map(|item| codec::len_prefixed_len(item.encoded_len()))
                .sum();
            len += codec::len_field_len(2, list);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let block = materialised::BlockMeta::decode(codec::nonempty(fields.len_field(1)?)?)?;
        let mut versions = Vec::new();
        let mut items = Reader::new(codec::nonempty(fields.len_field(2)?)?);
        while !items.is_empty() {
            versions.push(VersionRange::decode(items.len_prefixed()?)?);
        }
        fields.finish()?;
        Ok(Self { block, versions })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionRange {
    pub first_block: core::PositiveU64,
    pub data_model_version: u32,
}

impl VersionRange {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.first_block.0 != 0 {
            codec::put_varint_field(out, 1, self.first_block.0);
        }
        if self.data_model_version != 0 {
            codec::put_varint_field(out, 2, u64::from(self.data_model_version));
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.first_block.0 != 0 {
            len += codec::varint_field_len(1, self.first_block.0);
        }
        if self.data_model_version != 0 {
            len += codec::varint_field_len(2, u64::from(self.data_model_version));
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let first_block = core::PositiveU64(codec::nonzero(fields.varint_field(1)?)?);
        let data_model_version = codec::u32_of(codec::nonzero(fields.varint_field(2)?)?)?;
        fields.finish()?;
        Ok(Self {
            first_block,
            data_model_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntitySeriesFacts {
    pub group_hash: Option<core::NonEmptyBytes>,
    pub next_entity_id: Option<core::PositiveU64>,
    pub pruned: PrunedCount,
}

impl EntitySeriesFacts {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if let Some(value) = &self.group_hash {
            codec::put_len_field(out, 1, &value.0);
        }
        if let Some(value) = &self.next_entity_id {
            codec::put_varint_field(out, 2, value.0);
        }
        let body = self.pruned.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 3, body);
            self.pruned.encode(out);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if let Some(value) = &self.group_hash {
            len += codec::len_field_len(1, value.0.len());
        }
        if let Some(value) = &self.next_entity_id {
            len += codec::varint_field_len(2, value.0);
        }
        let body = self.pruned.encoded_len();
        if body != 0 {
            len += codec::len_field_len(3, body);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let group_hash = fields
            .len_field(1)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        let next_entity_id = fields.varint_field(2)?.map(core::PositiveU64);
        let pruned = PrunedCount::decode(codec::nonempty(fields.len_field(3)?)?)?;
        fields.finish()?;
        Ok(Self {
            group_hash,
            next_entity_id,
            pruned,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrunedCount {
    pub entities: u64,
    pub versions: u64,
}

impl PrunedCount {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.entities != 0 {
            codec::put_varint_field(out, 1, self.entities);
        }
        if self.versions != 0 {
            codec::put_varint_field(out, 2, self.versions);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.entities != 0 {
            len += codec::varint_field_len(1, self.entities);
        }
        if self.versions != 0 {
            len += codec::varint_field_len(2, self.versions);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let entities = codec::nonzero(fields.varint_field(1)?)?;
        let versions = codec::nonzero(fields.varint_field(2)?)?;
        fields.finish()?;
        Ok(Self { entities, versions })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Element {
    pub metadata: core::NonEmptyBytes,
    pub value: Option<core::NonEmptyBytes>,
}

impl Element {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if !self.metadata.0.is_empty() {
            codec::put_len_field(out, 1, &self.metadata.0);
        }
        if let Some(value) = &self.value {
            codec::put_len_field(out, 2, &value.0);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if !self.metadata.0.is_empty() {
            len += codec::len_field_len(1, self.metadata.0.len());
        }
        if let Some(value) = &self.value {
            len += codec::len_field_len(2, value.0.len());
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let metadata = core::NonEmptyBytes(codec::nonempty(fields.len_field(1)?)?.to_vec());
        let value = fields
            .len_field(2)?
            .map(|body| core::NonEmptyBytes(body.to_vec()));
        fields.finish()?;
        Ok(Self { metadata, value })
    }
}
