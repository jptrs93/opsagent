//! Read the format 4 envelope before applying the field conversions.
//! Split payloads already have both partitions on disk. The live decoder
//! also decodes their fields, which can have different types in format 5.
use datamodel::{
    Record,
    block::{
        AuthorKind, EventHeader, Mutation, MutationBody, MutationHeader, MutationKind, WriteEvent,
    },
    block_codec,
    codec::{self, Malformed, Reader},
    control::BlockReference,
    entities::core::{NonEmptyBytes, PositiveU64},
    operations::EntityType,
    partitions,
    wire::CoreMutation,
};
use ring::digest::{self, Context, SHA256};

/// The entity type of the root key that format 5 no longer has.
pub(crate) const ROOT_KEY: u32 = 34;
/// The operation that replaced the root key.
pub(crate) const ROTATE_ROOT_KEY: u32 = 0x0001_0012;
/// The entity type of the control record, which founded a history before
/// the control model.
pub(crate) const CONTROL_RECORD: u32 = 42;
pub(crate) const NOT_WRITTEN: &str =
    "the conversion of an earlier cluster to the control model is not built yet";

pub(crate) const CORE_FIELD: u32 = 3;
pub(crate) const REPORTED_FIELD: u32 = 4;

#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub(crate) block_seq: PositiveU64,
    pub(crate) epoch: u64,
    pub(crate) time: i64,
    pub(crate) core: Vec<WriteEvent>,
    pub(crate) reported: Vec<WriteEvent>,
    pub(crate) seal: BlockSeal,
}

#[derive(Debug, Clone)]
pub(crate) struct BlockSeal {
    pub(crate) core: StreamHead,
    pub(crate) reported: StreamHead,
    pub(crate) signature: Vec<u8>,
}

#[derive(Debug, Clone)]
pub(crate) struct StreamHead {
    pub(crate) write_seq: u64,
    pub(crate) hash: [u8; 32],
    pub(crate) state_root: [u8; 32],
}

impl StreamHead {
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut input = Reader::new(bytes);
        let head = Self {
            write_seq: codec::nonzero(input.varint_field(1)?)?,
            hash: codec::nonzero_array(input.len_field(2)?)?,
            state_root: codec::nonzero_array(input.len_field(3)?)?,
        };
        input.finish()?;
        Ok(head)
    }

    pub(crate) fn encoded(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.write_seq != 0 {
            codec::put_varint_field(&mut out, 1, self.write_seq);
        }
        if self.hash != [0; 32] {
            codec::put_len_field(&mut out, 2, &self.hash);
        }
        if self.state_root != [0; 32] {
            codec::put_len_field(&mut out, 3, &self.state_root);
        }
        out
    }
}

impl BlockSeal {
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut input = Reader::new(bytes);
        let seal = Self {
            core: StreamHead::decode(codec::nonempty(input.len_field(1)?)?)?,
            reported: StreamHead::decode(codec::nonempty(input.len_field(2)?)?)?,
            signature: input.len_field(3)?.unwrap_or_default().to_vec(),
        };
        input.finish()?;
        Ok(seal)
    }
}

impl Block {
    pub(crate) fn reference(&self) -> BlockReference {
        BlockReference {
            block_seq: self.block_seq.0,
            core_head_hash: hash(&self.seal.core.encoded()),
            reported_head_hash: hash(&self.seal.reported.encoded()),
            // A format 4 reference predates the global sequence.
            write_seq: 0,
        }
    }
}

pub(crate) fn read(log: &blocklog::Reader, tenant: [u8; 32], seq: u64) -> crate::Result<Block> {
    let record = log.get(tenant, seq)?;
    if record.version() != crate::plan::PREVIOUS {
        return Err(format!("block {seq}: mixed block formats").into());
    }
    let block = decode(record.payload()).map_err(|_| format!("block {seq} does not decode"))?;
    if block.block_seq.0 != seq {
        return Err(format!("block {seq}: wrong sequence number").into());
    }
    Ok(block)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Block, Malformed> {
    let mut input = Reader::new(bytes);
    let block = Block {
        block_seq: PositiveU64(codec::nonzero(input.varint_field(1)?)?),
        epoch: codec::nonzero(input.varint_field(2)?)?,
        core: stream(input.len_field(CORE_FIELD)?, false)?,
        reported: stream(input.len_field(REPORTED_FIELD)?, true)?,
        time: codec::unzigzag(codec::nonzero(input.varint_field(5)?)?),
        seal: BlockSeal::decode(input.len_field(6)?.ok_or(Malformed)?)?,
    };
    input.finish()?;
    if block.core.is_empty() && block.reported.is_empty() {
        return Err(Malformed);
    }
    Ok(block)
}

fn stream(bytes: Option<&[u8]>, reported: bool) -> Result<Vec<WriteEvent>, Malformed> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let mut input = Reader::new(bytes);
    let mut list = Reader::new(codec::nonempty(input.len_field(1)?)?);
    let mut events = Vec::new();
    while !list.is_empty() {
        let mut event = Reader::new(list.len_prefixed()?);
        let header = EventHeader::decode(event.len_field(1)?.ok_or(Malformed)?)?;
        let mut items = Reader::new(codec::nonempty(event.len_field(2)?)?);
        let mut mutations = Vec::new();
        while !items.is_empty() {
            let m = mutation(items.len_prefixed()?)?;
            if EntityType::is_reported(m.header.entity_type) != reported {
                return Err(Malformed);
            }
            mutations.push(m);
        }
        let signature = event.len_field(3)?.map(|s| NonEmptyBytes(s.to_vec()));
        event.finish()?;
        // Format 4 agents wrote as User with an AgentSessionId.
        if mutations.is_empty() || header.nonce.is_some() || header.author_kind == AuthorKind::Agent
        {
            return Err(Malformed);
        }
        events.push(WriteEvent {
            header,
            mutations,
            signature,
        });
    }
    input.finish()?;
    if events.is_empty() {
        return Err(Malformed);
    }
    Ok(events)
}

/// In format 4 a recovery had a private bearer. Its removal makes
/// the format 5 record whole, but both old partitions must be read
/// and committed to the original stream hash.
pub(crate) fn is_split(ty: u32) -> bool {
    partitions::is_split(ty) || ty == EntityType::UserRecovery as u32
}

fn mutation(bytes: &[u8]) -> Result<Mutation, Malformed> {
    let mut input = Reader::new(bytes);
    let header = MutationHeader::decode(input.len_field(1)?.ok_or(Malformed)?)?;
    let payload = match input.len_field(2)? {
        None if header.kind == MutationKind::Delete => None,
        Some(body) if header.kind != MutationKind::Delete => {
            if is_split(header.entity_type) {
                split(body)?;
                Some(body.to_vec())
            } else {
                let mut body = Reader::new(body);
                let bytes = body.len_field(1)?.ok_or(Malformed)?;
                body.finish()?;
                Some(bytes.to_vec())
            }
        }
        _ => return Err(Malformed),
    };
    input.finish()?;
    Ok(Mutation {
        header,
        body: MutationBody { payload },
    })
}

pub(crate) fn split(bytes: &[u8]) -> Result<(&[u8], &[u8]), Malformed> {
    let mut input = Reader::new(bytes);
    let hidden = input.len_field(2)?.ok_or(Malformed)?;
    let visible = input.len_field(3)?.ok_or(Malformed)?;
    input.finish()?;
    Ok((hidden, visible))
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    digest::digest(&SHA256, bytes).as_ref().try_into().unwrap()
}

fn mutation_hash(m: &Mutation) -> Result<[u8; 32], Malformed> {
    let ty = m.header.entity_type;
    let Some(bytes) = &m.body.payload else {
        return Ok(block_codec::mutation_hash(m));
    };
    // The custody records have additional commitments and unchanged
    // encodings. For everything else hash the raw format 4 partitions
    // before a timestamp can be mistaken for a format 5 status.
    if ty == EntityType::Secret as u32 || ty == EntityType::CustodialKeyRecovery as u32 {
        return Ok(block_codec::mutation_hash(m));
    }
    let (visible, commitments) = if is_split(ty) {
        let (hidden, visible) = split(bytes)?;
        (visible, vec![hash(hidden)])
    } else {
        (bytes.as_slice(), vec![])
    };
    Ok(CoreMutation {
        header: m.header.clone(),
        unredacted: Some(visible.to_vec()),
        commitments,
    }
    .mutation_hash())
}

#[derive(Debug, Default)]
pub(crate) struct Head {
    pub(crate) writes: u64,
    pub(crate) hash: [u8; 32],
}

impl Head {
    pub(crate) fn advance(
        &mut self,
        field: u32,
        seq: u64,
        time: i64,
        events: &[WriteEvent],
    ) -> Result<(), Malformed> {
        if events.is_empty() {
            return Ok(());
        }
        let mut stream = Context::new(&SHA256);
        stream.update(&self.hash);
        stream.update(&field.to_be_bytes());
        stream.update(&seq.to_be_bytes());
        stream.update(&time.to_be_bytes());
        for event in events {
            let mut h = Context::new(&SHA256);
            h.update(&hash(&block_codec::encoded_header(&event.header)));
            for m in &event.mutations {
                h.update(&mutation_hash(m)?);
            }
            // Format 4 always hashes the exact signature bytes.
            h.update(&hash(event.signature.as_ref().map_or(&[], |s| &s.0)));
            stream.update(h.finish().as_ref());
        }
        self.hash.copy_from_slice(stream.finish().as_ref());
        self.writes += events.len() as u64;
        Ok(())
    }

    fn agrees(&self, head: &StreamHead) -> bool {
        self.hash == head.hash && self.writes == head.write_seq
    }
}

#[derive(Debug, Default)]
pub(crate) struct Heads {
    core: Head,
    reported: Head,
}

impl Heads {
    pub(crate) fn check(&mut self, block: &Block) -> crate::Result<()> {
        let seq = block.block_seq.0;
        for (head, field, stream, seal, name) in [
            (
                &mut self.core,
                CORE_FIELD,
                &block.core,
                &block.seal.core,
                "core",
            ),
            (
                &mut self.reported,
                REPORTED_FIELD,
                &block.reported,
                &block.seal.reported,
                "reported",
            ),
        ] {
            head.advance(field, seq, block.time, stream)
                .map_err(|_| format!("block {seq}: invalid legacy {name} partition"))?;
            if !head.agrees(seal) {
                return Err(
                    format!("block {seq}: legacy {name} stream disagrees with seal").into(),
                );
            }
        }
        Ok(())
    }
}
