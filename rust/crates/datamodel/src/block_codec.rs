//! Canonical block encoding and the two stream hash chains.
use crate::block::{
    AuthorKind, Block, BlockSeal, EventHeader, EventHeaderSession, Mutation, MutationBody,
    MutationHeader, MutationKind, StreamBlock, WriteEvent,
};
use crate::codec::{self, Malformed, Reader as Fields};
use crate::entities::core::{NonEmptyBytes, PositiveU64};
use sha2::{Digest, Sha256};

pub const CORE_FIELD: u32 = 3;
pub const REPORTED_FIELD: u32 = 4;

pub fn encode_block(block: &Block, out: &mut Vec<u8>) {
    codec::put_varint_field(out, 1, block.block_seq.0);
    if block.epoch != 0 {
        codec::put_varint_field(out, 2, block.epoch);
    }
    for (tag, stream) in [(CORE_FIELD, &block.core), (REPORTED_FIELD, &block.reported)] {
        if let Some(stream) = stream {
            let mut body = Vec::new();
            encode_stream_block(stream, &mut body);
            codec::put_len_field(out, tag, &body);
        }
    }
    let mut seal = Vec::new();
    block.seal.encode(&mut seal);
    if !seal.is_empty() {
        codec::put_len_field(out, 6, &seal);
    }
    if block.time != 0 {
        codec::put_varint_field(out, 7, codec::zigzag(block.time));
    }
}

fn encode_stream_block(stream: &StreamBlock, out: &mut Vec<u8>) {
    let mut list = Vec::new();
    for event in &stream.events {
        let mut body = Vec::new();
        encode_event(event, &mut body);
        codec::put_len_prefixed(&mut list, &body);
    }
    if !list.is_empty() {
        codec::put_len_field(out, 1, &list);
    }
}

fn encode_event(event: &WriteEvent, out: &mut Vec<u8>) {
    let header = encoded_header(&event.header);
    codec::put_len_field(out, 1, &header);
    let mut list = Vec::new();
    for mutation in &event.mutations {
        let mut body = Vec::new();
        let header = encoded_mutation_header(&mutation.header);
        codec::put_len_field(&mut body, 1, &header);
        let payload = encoded_mutation_body(&mutation.body);
        if !payload.is_empty() {
            codec::put_len_field(&mut body, 2, &payload);
        }
        codec::put_len_prefixed(&mut list, &body);
    }
    if !list.is_empty() {
        codec::put_len_field(out, 2, &list);
    }
    if let Some(signature) = &event.signature {
        codec::put_len_field(out, 4, &signature.0);
    }
}

pub fn encoded_header(header: &EventHeader) -> Vec<u8> {
    let mut out = Vec::new();
    codec::put_varint_field(&mut out, 2, header.author_kind as u64);
    if header.author != 0 {
        codec::put_varint_field(&mut out, 3, header.author);
    }
    if let Some(session) = &header.session {
        let (alternative, id) = match session {
            EventHeaderSession::UserSessionId(id) => (1, *id),
            EventHeaderSession::AgentSessionId(id) => (2, *id),
            EventHeaderSession::InstanceSessionId(id) => (3, *id),
        };
        let mut union = Vec::new();
        codec::put_varint_field(&mut union, alternative, id);
        codec::put_len_field(&mut out, 4, &union);
    }
    if header.author_time != 0 {
        codec::put_varint_field(&mut out, 6, codec::zigzag(header.author_time));
    }
    if header.operation_id != 0 {
        codec::put_varint_field(&mut out, 7, u64::from(header.operation_id));
    }
    out
}

pub fn encoded_mutation_header(header: &MutationHeader) -> Vec<u8> {
    let mut out = Vec::new();
    if header.entity_type != 0 {
        codec::put_varint_field(&mut out, 1, u64::from(header.entity_type));
    }
    codec::put_varint_field(&mut out, 2, header.kind as u64);
    if header.entity_id != 0 {
        codec::put_varint_field(&mut out, 3, header.entity_id);
    }
    if header.version != 0 {
        codec::put_varint_field(&mut out, 4, u64::from(header.version));
    }
    if header.source_id != 0 {
        codec::put_varint_field(&mut out, 5, header.source_id);
    }
    out
}

pub fn encoded_mutation_body(body: &MutationBody) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(payload) = &body.payload {
        codec::put_len_field(&mut out, 1, payload);
    }
    out
}

pub fn decode_block(bytes: &[u8]) -> Result<Block, Malformed> {
    let mut fields = Fields::new(bytes);
    let block_seq = PositiveU64(codec::nonzero(fields.varint_field(1)?)?);
    if block_seq.0 == 0 {
        return Err(Malformed);
    }
    let epoch = codec::nonzero(fields.varint_field(2)?)?;
    let core = match fields.len_field(CORE_FIELD)? {
        Some(body) => Some(decode_stream_block(body)?),
        None => None,
    };
    let reported = match fields.len_field(REPORTED_FIELD)? {
        Some(body) => Some(decode_stream_block(body)?),
        None => None,
    };
    let seal = BlockSeal::decode(codec::nonempty(fields.len_field(6)?)?)?;
    let time = codec::unzigzag(codec::nonzero(fields.varint_field(7)?)?);
    fields.finish()?;
    Ok(Block {
        block_seq,
        epoch,
        core,
        reported,
        time,
        seal,
    })
}

fn decode_stream_block(bytes: &[u8]) -> Result<StreamBlock, Malformed> {
    let mut fields = Fields::new(bytes);
    let mut events = Vec::new();
    let mut items = Fields::new(codec::nonempty(fields.len_field(1)?)?);
    while !items.is_empty() {
        events.push(decode_event(items.len_prefixed()?)?);
    }
    fields.finish()?;
    Ok(StreamBlock { events })
}

fn decode_event(bytes: &[u8]) -> Result<WriteEvent, Malformed> {
    let mut fields = Fields::new(bytes);
    let header = decode_header(codec::nonempty(fields.len_field(1)?)?)?;
    let mut mutations = Vec::new();
    let mut items = Fields::new(codec::nonempty(fields.len_field(2)?)?);
    while !items.is_empty() {
        mutations.push(decode_mutation(items.len_prefixed()?)?);
    }
    let signature = fields
        .len_field(4)?
        .map(|bytes| NonEmptyBytes(bytes.to_vec()));
    fields.finish()?;
    Ok(WriteEvent {
        header,
        mutations,
        signature,
    })
}

fn decode_header(bytes: &[u8]) -> Result<EventHeader, Malformed> {
    let mut fields = Fields::new(bytes);
    let author_kind = author_kind_of(fields.varint_field(2)?.ok_or(Malformed)?)?;
    let author = codec::nonzero(fields.varint_field(3)?)?;
    let session = match fields.len_field(4)? {
        Some(union) => {
            let mut union = Fields::new(union);
            let user = union.varint_field(1)?;
            let agent = union.varint_field(2)?;
            let instance = union.varint_field(3)?;
            union.finish()?;
            Some(match (user, agent, instance) {
                (Some(id), None, None) => EventHeaderSession::UserSessionId(id),
                (None, Some(id), None) => EventHeaderSession::AgentSessionId(id),
                (None, None, Some(id)) => EventHeaderSession::InstanceSessionId(id),
                _ => return Err(Malformed),
            })
        }
        None => None,
    };
    let author_time = codec::unzigzag(codec::nonzero(fields.varint_field(6)?)?);
    let operation_id = codec::u32_of(codec::nonzero(fields.varint_field(7)?)?)?;
    fields.finish()?;
    Ok(EventHeader {
        author_kind,
        author,
        session,
        author_time,
        operation_id,
    })
}

fn author_kind_of(value: u64) -> Result<AuthorKind, Malformed> {
    Ok(match value {
        1 => AuthorKind::User,
        2 => AuthorKind::Node,
        3 => AuthorKind::RootKey,
        4 => AuthorKind::UserInvite,
        5 => AuthorKind::UserRecovery,
        6 => AuthorKind::NodeInvite,
        7 => AuthorKind::ServiceAccount,
        8 => AuthorKind::AgentSessionInvite,
        _ => return Err(Malformed),
    })
}

fn mutation_kind_of(value: u64) -> Result<MutationKind, Malformed> {
    Ok(match value {
        1 => MutationKind::Create,
        2 => MutationKind::Update,
        3 => MutationKind::Delete,
        5 => MutationKind::Clone,
        _ => return Err(Malformed),
    })
}

fn decode_mutation(bytes: &[u8]) -> Result<Mutation, Malformed> {
    let mut fields = Fields::new(bytes);
    let mut header = Fields::new(codec::nonempty(fields.len_field(1)?)?);
    let entity_type = codec::u32_of(codec::nonzero(header.varint_field(1)?)?)?;
    let kind = mutation_kind_of(header.varint_field(2)?.ok_or(Malformed)?)?;
    let entity_id = codec::nonzero(header.varint_field(3)?)?;
    let version = codec::u32_of(codec::nonzero(header.varint_field(4)?)?)?;
    let source_id = codec::nonzero(header.varint_field(5)?)?;
    header.finish()?;
    let mut body = Fields::new(codec::nonempty(fields.len_field(2)?)?);
    let payload = body.len_field(1)?.map(<[u8]>::to_vec);
    body.finish()?;
    fields.finish()?;
    Ok(Mutation {
        header: MutationHeader {
            entity_type,
            kind,
            entity_id,
            version,
            source_id,
        },
        body: MutationBody { payload },
    })
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

pub fn mutation_hash(mutation: &Mutation) -> [u8; 32] {
    let header = sha256(&[&encoded_mutation_header(&mutation.header)]);
    let body = sha256(&[&encoded_mutation_body(&mutation.body)]);
    sha256(&[&header, &body])
}

pub fn event_hash(event: &WriteEvent) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(sha256(&[&encoded_header(&event.header)]));
    for mutation in &event.mutations {
        hasher.update(mutation_hash(mutation));
    }
    let signature = event
        .signature
        .as_ref()
        .map_or(&[][..], |signature| &signature.0);
    hasher.update(sha256(&[signature]));
    hasher.finalize().into()
}

pub fn stream_hash(
    before: &[u8; 32],
    field: u32,
    block_seq: u64,
    time: i64,
    events: &[WriteEvent],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(before);
    hasher.update(field.to_be_bytes());
    hasher.update(block_seq.to_be_bytes());
    hasher.update(time.to_be_bytes());
    for event in events {
        hasher.update(event_hash(event));
    }
    hasher.finalize().into()
}

#[test]
fn event_headers_preserve_the_full_operation_id() {
    // The codec need not know which private operation owns a tag.
    for operation_id in [
        0,
        1,
        crate::operation_id::client::ENTITY_WRITES,
        crate::operation_id::INTERNAL | 42,
    ] {
        let header = EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            author_time: 10,
            operation_id,
        };
        assert_eq!(decode_header(&encoded_header(&header)).unwrap(), header);
    }
}
