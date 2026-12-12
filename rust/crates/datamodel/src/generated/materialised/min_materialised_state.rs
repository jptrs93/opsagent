// @generated from datamodel/materialised/min_materialised_state.dm. Do not edit.

use super::{CoreStateTree, ReportedStateTree};
use crate::codec::{self, Malformed, Reader};
use crate::generated::block;
use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct State {
    pub core: CoreStateTree,
    pub reported: ReportedStateTree,
    pub block: BlockMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockMeta {
    pub block_seq: core::PositiveU64,
    pub epoch: u64,
    pub time: i64,
    pub seal: block::BlockSeal,
}

impl BlockMeta {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.block_seq.0 != 0 {
            codec::put_varint_field(out, 1, self.block_seq.0);
        }
        if self.epoch != 0 {
            codec::put_varint_field(out, 2, self.epoch);
        }
        if self.time != 0 {
            codec::put_varint_field(out, 3, codec::zigzag(self.time));
        }
        let body = self.seal.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 4, body);
            self.seal.encode(out);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.block_seq.0 != 0 {
            len += codec::varint_field_len(1, self.block_seq.0);
        }
        if self.epoch != 0 {
            len += codec::varint_field_len(2, self.epoch);
        }
        if self.time != 0 {
            len += codec::varint_field_len(3, codec::zigzag(self.time));
        }
        let body = self.seal.encoded_len();
        if body != 0 {
            len += codec::len_field_len(4, body);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let block_seq = core::PositiveU64(codec::nonzero(fields.varint_field(1)?)?);
        let epoch = codec::nonzero(fields.varint_field(2)?)?;
        let time = codec::unzigzag(codec::nonzero(fields.varint_field(3)?)?);
        let seal = block::BlockSeal::decode(codec::nonempty(fields.len_field(4)?)?)?;
        fields.finish()?;
        Ok(Self {
            block_seq,
            epoch,
            time,
            seal,
        })
    }
}
