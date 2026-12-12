// @generated from datamodel/block/block.dm. Do not edit.

use crate::codec::{self, Malformed, Reader};
use crate::generated::entities::core;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AuthorKind {
    User = 1,
    Node = 2,
    RootKey = 3,
    UserInvite = 4,
    UserRecovery = 5,
    NodeInvite = 6,
    ServiceAccount = 7,
    AgentSessionInvite = 8,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamBlock {
    pub events: Vec<WriteEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteEvent {
    pub header: EventHeader,
    pub mutations: Vec<Mutation>,
    pub signature: Option<core::NonEmptyBytes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventHeader {
    pub author_kind: AuthorKind,
    pub author: u64,
    pub session: Option<EventHeaderSession>,
    pub author_time: i64,
    pub operation_group_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventHeaderSession {
    UserSessionId(u64),
    AgentSessionId(u64),
    InstanceSessionId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mutation {
    pub header: MutationHeader,
    pub body: MutationBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationHeader {
    pub entity_type: u32,
    pub kind: MutationKind,
    pub entity_id: u64,
    pub version: u32,
    pub source_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum MutationKind {
    Create = 1,
    Update = 2,
    Delete = 3,
    Clone = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MutationBody {
    pub payload: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamHead {
    pub write_seq: u64,
    pub hash: [u8; 32],
    pub state_root: [u8; 32],
}

impl StreamHead {
    pub fn encode(&self, out: &mut Vec<u8>) {
        if self.write_seq != 0 {
            codec::put_varint_field(out, 1, self.write_seq);
        }
        if self.hash != [0; 32] {
            codec::put_len_field(out, 2, &self.hash);
        }
        if self.state_root != [0; 32] {
            codec::put_len_field(out, 3, &self.state_root);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        if self.write_seq != 0 {
            len += codec::varint_field_len(1, self.write_seq);
        }
        if self.hash != [0; 32] {
            len += codec::len_field_len(2, 32);
        }
        if self.state_root != [0; 32] {
            len += codec::len_field_len(3, 32);
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let write_seq = codec::nonzero(fields.varint_field(1)?)?;
        let hash = codec::nonzero_array::<32>(fields.len_field(2)?)?;
        let state_root = codec::nonzero_array::<32>(fields.len_field(3)?)?;
        fields.finish()?;
        Ok(Self {
            write_seq,
            hash,
            state_root,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Block {
    pub block_seq: core::PositiveU64,
    pub epoch: u64,
    pub core: Option<StreamBlock>,
    pub reported: Option<StreamBlock>,
    pub time: i64,
    pub seal: BlockSeal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockSeal {
    pub core: StreamHead,
    pub reported: StreamHead,
    pub signature: core::NonEmptyBytes,
}

impl BlockSeal {
    pub fn encode(&self, out: &mut Vec<u8>) {
        let body = self.core.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 1, body);
            self.core.encode(out);
        }
        let body = self.reported.encoded_len();
        if body != 0 {
            codec::put_len_tag(out, 2, body);
            self.reported.encode(out);
        }
        if !self.signature.0.is_empty() {
            codec::put_len_field(out, 4, &self.signature.0);
        }
    }

    pub fn encoded_len(&self) -> usize {
        let mut len = 0;
        let body = self.core.encoded_len();
        if body != 0 {
            len += codec::len_field_len(1, body);
        }
        let body = self.reported.encoded_len();
        if body != 0 {
            len += codec::len_field_len(2, body);
        }
        if !self.signature.0.is_empty() {
            len += codec::len_field_len(4, self.signature.0.len());
        }
        len
    }

    pub fn decode(encoded: &[u8]) -> Result<Self, Malformed> {
        let mut fields = Reader::new(encoded);
        let core = StreamHead::decode(codec::nonempty(fields.len_field(1)?)?)?;
        let reported = StreamHead::decode(codec::nonempty(fields.len_field(2)?)?)?;
        let signature = core::NonEmptyBytes(codec::nonempty(fields.len_field(4)?)?.to_vec());
        fields.finish()?;
        Ok(Self {
            core,
            reported,
            signature,
        })
    }
}
