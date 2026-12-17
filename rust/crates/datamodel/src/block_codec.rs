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
    if block.time != 0 {
        codec::put_varint_field(out, 5, codec::zigzag(block.time));
    }
    let mut seal = Vec::new();
    block.seal.encode(&mut seal);
    if !seal.is_empty() {
        codec::put_len_field(out, 6, &seal);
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
        let payload = encoded_log_body(mutation);
        if !payload.is_empty() {
            codec::put_len_field(&mut body, 2, &payload);
        }
        codec::put_len_prefixed(&mut list, &body);
    }
    if !list.is_empty() {
        codec::put_len_field(out, 2, &list);
    }
    if let Some(signature) = &event.signature {
        codec::put_len_field(out, 3, &signature.0);
    }
}

pub fn encoded_header(header: &EventHeader) -> Vec<u8> {
    let mut out = Vec::new();
    codec::put_varint_field(&mut out, 1, header.author_kind as u64);
    if header.author != 0 {
        codec::put_varint_field(&mut out, 2, header.author);
    }
    if let Some(session) = &header.session {
        let (alternative, id) = match session {
            EventHeaderSession::UserSessionId(id) => (1, *id),
            EventHeaderSession::AgentSessionId(id) => (2, *id),
            EventHeaderSession::InstanceSessionId(id) => (3, *id),
        };
        let mut union = Vec::new();
        codec::put_varint_field(&mut union, alternative, id);
        codec::put_len_field(&mut out, 3, &union);
    }
    if header.author_time != 0 {
        codec::put_varint_field(&mut out, 4, codec::zigzag(header.author_time));
    }
    if header.operation_id != 0 {
        codec::put_varint_field(&mut out, 5, u64::from(header.operation_id));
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

/// Native split records already have the exact stored mutation shape,
/// including both tags when a partition is empty.
fn encoded_log_body(m: &Mutation) -> std::borrow::Cow<'_, [u8]> {
    let ty = m.header.entity_type;
    if let Some(bytes) = m.body.payload.as_ref()
        && crate::partitions::is_split(ty)
        && crate::partitions::split(ty, bytes).is_ok()
    {
        return std::borrow::Cow::Borrowed(bytes);
    }
    // The low-level block simulator also writes opaque, synthetic
    // payloads. They have no valid entity encoding and never appear
    // in the common feed. Only the engine accepts real entity writes.
    std::borrow::Cow::Owned(encoded_mutation_body(&m.body))
}

pub fn encoded_mutation_body(body: &MutationBody) -> Vec<u8> {
    encoded_payload(body.payload.as_deref())
}

pub(crate) fn encoded_payload(payload: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(payload) = payload {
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
    let time = codec::unzigzag(codec::nonzero(fields.varint_field(5)?)?);
    let seal = BlockSeal::decode(codec::nonempty(fields.len_field(6)?)?)?;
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
        .len_field(3)?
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
    let author_kind = author_kind_of(fields.varint_field(1)?.ok_or(Malformed)?)?;
    let author = codec::nonzero(fields.varint_field(2)?)?;
    let session = match fields.len_field(3)? {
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
    let author_time = codec::unzigzag(codec::nonzero(fields.varint_field(4)?)?);
    let operation_id = codec::u32_of(codec::nonzero(fields.varint_field(5)?)?)?;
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
        4 => MutationKind::Clone,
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
    let stored = codec::nonempty(fields.len_field(2)?)?;
    let mut body = Fields::new(stored);
    let payload = match body.len_field(1)? {
        Some(bytes) => {
            body.finish()?;
            // Reject a second possible encoding of a valid split value.
            if crate::partitions::is_split(entity_type)
                && crate::partitions::split(entity_type, bytes).is_ok()
            {
                return Err(Malformed);
            }
            Some(bytes.to_vec())
        }
        None if body.is_empty() => None,
        None => {
            if !crate::partitions::is_split(entity_type) {
                return Err(Malformed);
            }
            crate::operations::Entity::decode(entity_type, stored)?;
            Some(stored.to_vec())
        }
    };
    fields.finish()?;
    if (kind == MutationKind::Delete) != payload.is_none() {
        return Err(Malformed);
    }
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
    committed_mutation(&mutation.header, crate::redacted::body_hash(mutation))
}
pub(crate) fn committed_mutation(header: &MutationHeader, body: [u8; 32]) -> [u8; 32] {
    let header = sha256(&[&encoded_mutation_header(header)]);
    sha256(&[&header, &body])
}

pub fn event_hash(event: &WriteEvent) -> [u8; 32] {
    if event.header.operation_id == crate::operation_id::client::SECRET_MOVE {
        let frame = crate::wire::CoreEvent::from_full(event);
        return committed_event(
            &frame.header,
            frame
                .mutations
                .iter()
                .map(crate::wire::CoreMutation::mutation_hash),
            frame.signature.as_deref(),
        );
    }
    committed_event(
        &event.header,
        event.mutations.iter().map(mutation_hash),
        event.signature.as_ref().map(|s| s.0.as_slice()),
    )
}
pub(crate) fn committed_event(
    header: &EventHeader,
    mutations: impl Iterator<Item = [u8; 32]>,
    signature: Option<&[u8]>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(sha256(&[&encoded_header(header)]));
    for mutation in mutations {
        hasher.update(mutation);
    }
    hasher.update(sha256(&[signature.unwrap_or_default()]));
    hasher.finalize().into()
}

pub fn stream_hash(
    before: &[u8; 32],
    field: u32,
    block_seq: u64,
    time: i64,
    events: &[WriteEvent],
) -> [u8; 32] {
    committed_stream(
        before,
        field,
        block_seq,
        time,
        events.iter().map(event_hash),
    )
}
pub(crate) fn committed_stream(
    before: &[u8; 32],
    field: u32,
    block_seq: u64,
    time: i64,
    events: impl Iterator<Item = [u8; 32]>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(before);
    hasher.update(field.to_be_bytes());
    hasher.update(block_seq.to_be_bytes());
    hasher.update(time.to_be_bytes());
    for event in events {
        hasher.update(event);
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

#[test]
fn stored_partitions_are_ordered_complete_and_distinct_from_an_authored_payload() {
    use crate::{
        entities::core::{FileName, PlainValue, SpaceNumber},
        operations::Mutation as Change,
    };
    let m: Mutation = Change::Create(
        PlainValue::from(crate::entities::core::LogicalPlainValue {
            id: 9,
            key: FileName("A".into()),
            space_id: SpaceNumber(5),
            value: "B".into(),
            directory_id: None,
        })
        .into(),
    )
    .into();
    let decode = |body: &[u8]| {
        let mut bytes = Vec::new();
        codec::put_len_field(&mut bytes, 1, &encoded_mutation_header(&m.header));
        codec::put_len_field(&mut bytes, 2, body);
        decode_mutation(&bytes)
    };
    let stored = encoded_log_body(&m);
    assert_eq!(
        stored.as_ref(),
        [18, 6, 18, 1, b'A', 34, 1, b'B', 26, 4, 8, 9, 24, 5]
    );
    assert_eq!(decode(&stored), Ok(m.clone()));
    assert_eq!(decode(&encoded_mutation_body(&m.body)), Err(Malformed));
    assert_eq!(decode(&stored[..8]), Err(Malformed));
    assert_eq!(decode(&stored[8..]), Err(Malformed));
    assert_eq!(
        decode(&[&stored[8..], &stored[..8]].concat()),
        Err(Malformed)
    );
    assert_eq!(decode(&[]), Err(Malformed));
}
