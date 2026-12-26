//! Canonical block encoding and the two branch history hashes.
use crate::block::{
    AuthorKind, Block, BlockSeal, EventHeader, EventHeaderSession, Mutation, MutationBody,
    MutationHeader, MutationKind, WriteEvent,
};
use crate::codec::{self, Malformed, Reader as Fields};
use crate::entities::core::{NonEmptyBytes, PositiveU64};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

pub const CORE_TAG: u32 = 3;
pub const REPORTED_TAG: u32 = 4;

pub fn encode_block(block: &Block, out: &mut Vec<u8>) {
    codec::put_varint_field(out, 1, block.block_seq.0);
    if block.epoch != 0 {
        codec::put_varint_field(out, 2, block.epoch);
    }
    let mut writes = Vec::new();
    for event in &block.writes {
        let mut body = Vec::new();
        encode_event(event, &mut body);
        codec::put_len_prefixed(&mut writes, &body);
    }
    codec::put_len_field(out, 3, &writes);
    if block.time != 0 {
        codec::put_varint_field(out, 5, codec::zigzag(block.time));
    }
    let mut seal = Vec::new();
    block.seal.encode(&mut seal);
    if !seal.is_empty() {
        codec::put_len_field(out, 6, &seal);
    }
}

fn encode_event(event: &WriteEvent, out: &mut Vec<u8>) {
    let header = encoded_header(&event.header);
    codec::put_len_field(out, 1, &header);
    let mut list = Vec::new();
    for mutation in &event.mutations {
        codec::put_len_prefixed(&mut list, &encoded_mutation(mutation));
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
    if let Some(nonce) = header.nonce {
        codec::put_len_field(&mut out, 6, &nonce);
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

/// The physical block layout. The rest of the protocol works with the
/// complete logical Mutation, including when computing commitments.
struct EncodedMutation<'a> {
    header: &'a [u8],
    full: Option<&'a [u8]>,
}

impl<'a> EncodedMutation<'a> {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        codec::put_len_field(&mut out, 1, self.header);
        if let Some(full) = self.full {
            codec::put_len_field(&mut out, 2, full);
        }
        out
    }

    fn decode(bytes: &'a [u8]) -> Result<Self, Malformed> {
        let mut fields = Fields::new(bytes);
        let header = fields.len_field(1)?.ok_or(Malformed)?;
        let full = fields.len_field(2)?;
        // Tag 3 is reserved for patches. No block of this edition admits it.
        fields.finish()?;
        Ok(Self { header, full })
    }
}

fn encoded_mutation(mutation: &Mutation) -> Vec<u8> {
    let full = mutation
        .body
        .payload
        .as_deref()
        .map(|bytes| encode_full(mutation.header.entity_type, bytes));
    EncodedMutation {
        header: &encoded_mutation_header(&mutation.header),
        full: full.as_deref(),
    }
    .encode()
}

/// A split entity already carries the two required fields, even when
/// one partition is empty. An unsplit value uses the payload wrapper.
fn encode_full(ty: u32, bytes: &[u8]) -> Cow<'_, [u8]> {
    if crate::partitions::is_split(ty) && crate::partitions::split(ty, bytes).is_ok() {
        return Cow::Borrowed(bytes);
    }
    // The low-level block simulator also writes opaque, synthetic
    // payloads. They have no valid entity encoding and never appear
    // in the common feed. Only the engine accepts real entity writes.
    Cow::Owned(encoded_payload(Some(bytes)))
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
    let mut items = Fields::new(codec::nonempty(fields.len_field(3)?)?);
    let mut writes = Vec::new();
    while !items.is_empty() {
        writes.push(decode_event(items.len_prefixed()?)?);
    }
    let time = codec::unzigzag(codec::nonzero(fields.varint_field(5)?)?);
    let seal = BlockSeal::decode(codec::nonempty(fields.len_field(6)?)?)?;
    fields.finish()?;
    if writes.is_empty() || seal.write_seq < writes.len() as u64 {
        return Err(Malformed);
    }
    Ok(Block {
        block_seq,
        epoch,
        writes,
        time,
        seal,
    })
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
    let nonce = fields
        .len_field(6)?
        .map(|v| v.try_into().map_err(|_| Malformed))
        .transpose()?;
    fields.finish()?;
    Ok(EventHeader {
        nonce,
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
        3 => AuthorKind::Root,
        4 => AuthorKind::UserInvite,
        5 => AuthorKind::UserRecovery,
        6 => AuthorKind::NodeInvite,
        7 => AuthorKind::ServiceAccount,
        8 => AuthorKind::AgentSessionInvite,
        9 => AuthorKind::Agent,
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
    let stored = EncodedMutation::decode(bytes)?;
    let mut header = Fields::new(stored.header);
    let entity_type = codec::u32_of(codec::nonzero(header.varint_field(1)?)?)?;
    let kind = mutation_kind_of(header.varint_field(2)?.ok_or(Malformed)?)?;
    let entity_id = codec::nonzero(header.varint_field(3)?)?;
    let version = codec::u32_of(codec::nonzero(header.varint_field(4)?)?)?;
    let source_id = codec::nonzero(header.varint_field(5)?)?;
    header.finish()?;
    if (kind == MutationKind::Delete) != stored.full.is_none() {
        return Err(Malformed);
    }
    let payload = stored
        .full
        .map(|full| decode_full(entity_type, full))
        .transpose()?;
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

fn decode_full(entity_type: u32, full: &[u8]) -> Result<Vec<u8>, Malformed> {
    let mut body = Fields::new(full);
    if let Some(bytes) = body.len_field(1)? {
        body.finish()?;
        // Reject a second possible encoding of a valid split value.
        if crate::partitions::is_split(entity_type)
            && crate::partitions::split(entity_type, bytes).is_ok()
        {
            return Err(Malformed);
        }
        return Ok(bytes.to_vec());
    }
    if body.is_empty() || !crate::partitions::is_split(entity_type) {
        return Err(Malformed);
    }
    crate::views::validate_entity(entity_type, full)?;
    Ok(full.to_vec())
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
    // Special operations can carry a raw signature rather than a WriteProof.
    // Admission and replay check the permitted form and verify compact proofs.
    let raw = signature.unwrap_or_default();
    use crate::{Record, authority::WriteProof};
    let canonical = if raw.len() > 64 && WriteProof::uses_passkey(raw) {
        WriteProof::decode(raw)
            .ok()
            .map(|proof| proof.canonical_bytes())
    } else {
        None
    };
    hasher.update(sha256(&[canonical.as_deref().unwrap_or(raw)]));
    hasher.finalize().into()
}

impl WriteEvent {
    pub fn touches_core(&self) -> bool {
        self.mutations
            .iter()
            .any(|m| !crate::operations::EntityType::is_reported(m.header.entity_type))
    }

    pub fn touches_reported(&self) -> bool {
        self.mutations
            .iter()
            .any(|m| crate::operations::EntityType::is_reported(m.header.entity_type))
    }
}

impl Block {
    /// The full log assigns consecutive positions implicitly. A filtered
    /// subscriber receives the original position alongside each visible write.
    pub fn numbered_writes(&self) -> impl Iterator<Item = (u64, &WriteEvent)> {
        numbered(self.seal.write_seq, &self.writes)
    }
}

pub(crate) fn numbered(
    last: u64,
    writes: &[WriteEvent],
) -> impl Iterator<Item = (u64, &WriteEvent)> {
    let before = last - writes.len() as u64;
    writes
        .iter()
        .enumerate()
        .map(move |(i, w)| (before + i as u64 + 1, w))
}

/// A mixed write contributes its entire event hash at the same position
/// to both histories. The branch identifiers are independent of wire tags.
pub fn history_hash(
    before: &[u8; 32],
    branch_tag: u32,
    block_seq: u64,
    time: i64,
    last_write_seq: u64,
    writes: &[WriteEvent],
) -> [u8; 32] {
    let events = numbered(last_write_seq, writes)
        .filter(|(_, w)| match branch_tag {
            CORE_TAG => w.touches_core(),
            REPORTED_TAG => w.touches_reported(),
            _ => unreachable!(),
        })
        .map(|(seq, w)| (seq, event_hash(w)));
    committed_history(before, branch_tag, block_seq, time, events)
}

pub(crate) fn committed_history(
    before: &[u8; 32],
    branch_tag: u32,
    block_seq: u64,
    time: i64,
    events: impl Iterator<Item = (u64, [u8; 32])>,
) -> [u8; 32] {
    let mut events = events.peekable();
    if events.peek().is_none() {
        return *before;
    }
    let mut hasher = Sha256::new();
    hasher.update(before);
    hasher.update(branch_tag.to_be_bytes());
    hasher.update(block_seq.to_be_bytes());
    hasher.update(time.to_be_bytes());
    for (seq, event) in events {
        hasher.update(seq.to_be_bytes());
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
            nonce: None,
            operation_id,
        };
        assert_eq!(decode_header(&encoded_header(&header)).unwrap(), header);
    }
}

#[test]
fn full_values_and_deletes_keep_their_block_encoding_and_reject_patch_tags() {
    // Space(2) named "a", updated to version 3 and then deleted.
    let update = [
        0x0a, 8, 8, 8, 16, 2, 24, 2, 32, 3, 0x12, 7, 0x0a, 5, 8, 2, 18, 1, b'a',
    ];
    let delete = [0x0a, 8, 8, 8, 16, 3, 24, 2, 32, 4];
    let full = decode_mutation(&update).unwrap();
    assert_eq!(full.body.payload.as_deref(), Some(&update[14..]));
    assert_eq!(encoded_mutation(&full), update);
    let deleted = decode_mutation(&delete).unwrap();
    assert_eq!(deleted.body.payload, None);
    assert_eq!(encoded_mutation(&deleted), delete);
    assert_eq!(decode_mutation(&update[..10]), Err(Malformed));
    assert_eq!(
        decode_mutation(&[&delete[..], &update[10..]].concat()),
        Err(Malformed)
    );
    for prefix in [&update[..10], &update[..], &delete[..]] {
        let reserved = [prefix, &[0x1a, 3, 0x12, 1, b'a']].concat();
        assert_eq!(decode_mutation(&reserved), Err(Malformed));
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
    let encoded = encoded_mutation(&m);
    assert_eq!(
        encoded,
        [
            0x0a, 8, 8, 5, 16, 1, 24, 9, 32, 1, 0x12, 14, 18, 6, 18, 1, b'A', 34, 1, b'B', 26, 4,
            8, 9, 24, 5
        ]
    );
    let stored = EncodedMutation::decode(&encoded).unwrap().full.unwrap();
    assert_eq!(decode(stored), Ok(m.clone()));
    assert_eq!(decode(&encoded_mutation_body(&m.body)), Err(Malformed));
    assert_eq!(decode(&stored[..8]), Err(Malformed));
    assert_eq!(decode(&stored[8..]), Err(Malformed));
    assert_eq!(
        decode(&[&stored[8..], &stored[..8]].concat()),
        Err(Malformed)
    );
    assert_eq!(decode(&[]), Err(Malformed));
}

#[test]
fn branch_hashes_bind_the_original_positions_and_the_seal_binds_the_last_write() {
    // The four positions in §8.3, with fixed digests for the complete
    // events. Both histories include the same pair at position 148.
    let pair = |n: u8| (u64::from(n), [n; 32]);
    let core = committed_history(
        &[1; 32],
        CORE_TAG,
        42,
        1234,
        [146, 148].into_iter().map(pair),
    );
    let reported = committed_history(
        &[1; 32],
        REPORTED_TAG,
        42,
        1234,
        [147, 148, 149].into_iter().map(pair),
    );
    assert_eq!(
        core,
        [
            11, 211, 74, 226, 72, 243, 41, 99, 19, 86, 127, 24, 173, 247, 41, 98, 45, 51, 46, 237,
            33, 70, 152, 230, 218, 121, 7, 190, 94, 27, 178, 127
        ]
    );
    assert_eq!(
        reported,
        [
            203, 44, 29, 197, 166, 133, 132, 248, 94, 174, 199, 73, 49, 196, 167, 222, 37, 172,
            102, 25, 112, 45, 107, 226, 77, 159, 151, 78, 170, 24, 166, 54
        ]
    );
    let head = |hash, state_root| {
        crate::redacted::head_digest(&crate::block::StreamHead { hash, state_root })
    };
    let seal = crate::redacted::seal_digest(
        &[2; 32],
        3,
        42,
        149,
        &head(core, [3; 32]),
        &head(reported, [4; 32]),
    );
    assert_eq!(
        seal,
        [
            56, 224, 116, 180, 219, 147, 68, 224, 12, 173, 181, 190, 215, 170, 158, 14, 33, 45, 68,
            182, 147, 125, 184, 88, 98, 32, 115, 73, 248, 34, 6, 100
        ]
    );
}
