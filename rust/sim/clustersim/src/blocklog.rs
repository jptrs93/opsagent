use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write as _};
use std::path::Path;

use datamodel::block::{
    AuthorKind, Block, BlockSeal, EventHeader, EventHeaderSession, Mutation, MutationBody,
    MutationHeader, MutationKind, StreamBlock, WriteEvent,
};
use datamodel::codec::{self, Malformed, Reader as Fields};
use datamodel::entities::core::{NonEmptyBytes, PositiveU64};
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 8] = b"CSIMBLK1";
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
    if header.operation_group_id != 0 {
        codec::put_varint_field(&mut out, 7, u64::from(header.operation_group_id));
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
    let operation_group_id = codec::u32_of(codec::nonzero(fields.varint_field(7)?)?)?;
    fields.finish()?;
    Ok(EventHeader {
        author_kind,
        author,
        session,
        author_time,
        operation_group_id,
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

#[derive(Debug)]
pub struct Writer {
    file: BufWriter<File>,
    buffer: Vec<u8>,
    pub bytes: u64,
}

impl Writer {
    pub fn create(path: &Path) -> io::Result<Writer> {
        let mut file = BufWriter::with_capacity(1 << 20, File::create_new(path)?);
        file.write_all(MAGIC)?;
        Ok(Writer {
            file,
            buffer: Vec::new(),
            bytes: MAGIC.len() as u64,
        })
    }

    pub fn write(&mut self, block: &Block) -> io::Result<()> {
        self.buffer.clear();
        let mut body = Vec::new();
        encode_block(block, &mut body);
        codec::put_len_prefixed(&mut self.buffer, &body);
        self.file.write_all(&self.buffer)?;
        self.bytes += self.buffer.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<u64> {
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        Ok(self.bytes)
    }
}

#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    NotABlockLog,
    Malformed { block: u64 },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Io(error) => write!(f, "{error}"),
            ReadError::NotABlockLog => write!(f, "the file is not a block log of the simulator"),
            ReadError::Malformed { block } => write!(f, "block {block} of the file is malformed"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        ReadError::Io(error)
    }
}

#[derive(Debug)]
pub struct Reader {
    file: BufReader<File>,
    buffer: Vec<u8>,
    position: u64,
    pub read: u64,
    pub last_length: u64,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, ReadError> {
        let mut file = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut magic = [0; 8];
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(ReadError::NotABlockLog);
        }
        Ok(Reader {
            file,
            buffer: Vec::new(),
            position: MAGIC.len() as u64,
            read: 0,
            last_length: 0,
        })
    }

    pub fn next_bytes(&mut self) -> Result<Option<(u64, &[u8])>, ReadError> {
        let Some(length) = self.length()? else {
            return Ok(None);
        };
        self.buffer.resize(length, 0);
        self.file.read_exact(&mut self.buffer)?;
        self.read += 1;
        self.last_length = length as u64;
        let at = self.position;
        self.position += length as u64;
        Ok(Some((at, &self.buffer)))
    }

    fn length(&mut self) -> Result<Option<usize>, ReadError> {
        let mut value = 0u64;
        for at in 0..10 {
            let mut byte = [0];
            if self.file.read(&mut byte)? == 0 {
                if at == 0 {
                    return Ok(None);
                }
                return Err(ReadError::Malformed {
                    block: self.read + 1,
                });
            }
            self.position += 1;
            value |= u64::from(byte[0] & 0x7f) << (7 * at);
            if byte[0] & 0x80 == 0 {
                return Ok(Some(value as usize));
            }
        }
        Err(ReadError::Malformed {
            block: self.read + 1,
        })
    }
}

impl Iterator for Reader {
    type Item = Result<Block, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        let decoded = match self.next_bytes() {
            Ok(Some((_, bytes))) => decode_block(bytes),
            Ok(None) => return None,
            Err(error) => return Some(Err(error)),
        };
        let block = self.read;
        Some(decoded.map_err(|_| ReadError::Malformed { block }))
    }
}

#[cfg(test)]
mod tests {
    use datamodel::block::StreamHead;

    use super::*;

    fn block() -> Block {
        let mutation = |kind, id, payload: Option<Vec<u8>>| Mutation {
            header: MutationHeader {
                entity_type: 2,
                kind,
                entity_id: id,
                version: 3,
                source_id: 0,
            },
            body: MutationBody { payload },
        };
        Block {
            block_seq: PositiveU64(7),
            epoch: 1,
            core: Some(StreamBlock {
                events: vec![
                    WriteEvent {
                        header: EventHeader {
                            author_kind: AuthorKind::User,
                            author: 4,
                            session: Some(EventHeaderSession::AgentSessionId(9)),
                            author_time: 1_799_020_800_000,
                            operation_group_id: 1,
                        },
                        mutations: vec![
                            mutation(MutationKind::Update, 5, Some(vec![8, 5])),
                            mutation(MutationKind::Delete, 6, None),
                        ],
                        signature: Some(NonEmptyBytes(vec![1; 64])),
                    },
                    WriteEvent {
                        header: EventHeader {
                            author_kind: AuthorKind::Node,
                            author: 1,
                            session: None,
                            author_time: -3,
                            operation_group_id: 0,
                        },
                        mutations: vec![mutation(MutationKind::Create, 8, Some(Vec::new()))],
                        signature: None,
                    },
                ],
            }),
            reported: None,
            time: 1_799_020_800_005,
            seal: BlockSeal {
                core: StreamHead {
                    write_seq: 12,
                    hash: [3; 32],
                    state_root: [0; 32],
                },
                reported: StreamHead {
                    write_seq: 0,
                    hash: [0; 32],
                    state_root: [0; 32],
                },
                signature: NonEmptyBytes(vec![2; 64]),
            },
        }
    }

    #[test]
    fn a_block_is_read_back_as_it_was_encoded_and_bytes_that_are_not_canonical_are_refused() {
        let block = block();
        let mut bytes = Vec::new();
        encode_block(&block, &mut bytes);
        assert_eq!(decode_block(&bytes), Ok(block.clone()));
        let mut extra = bytes.clone();
        extra.push(0);
        assert_eq!(decode_block(&extra), Err(Malformed));
        assert_eq!(decode_block(&bytes[..bytes.len() - 1]), Err(Malformed));
    }

    #[test]
    fn the_hash_of_a_stream_follows_from_its_events_and_changes_with_any_of_them() {
        let block = block();
        let events = &block.core.as_ref().expect("core").events;
        let hash = stream_hash(&[0; 32], CORE_FIELD, 7, block.time, events);
        assert_eq!(
            hash,
            stream_hash(&[0; 32], CORE_FIELD, 7, block.time, events)
        );
        assert_ne!(
            hash,
            stream_hash(&[1; 32], CORE_FIELD, 7, block.time, events)
        );
        assert_ne!(
            hash,
            stream_hash(&[0; 32], REPORTED_FIELD, 7, block.time, events)
        );
        let mut changed = events.clone();
        changed[1].mutations[0].body.payload = Some(vec![1]);
        assert_ne!(
            hash,
            stream_hash(&[0; 32], CORE_FIELD, 7, block.time, &changed)
        );
        let mut unsigned = events.clone();
        unsigned[0].signature = None;
        assert_ne!(event_hash(&events[0]), event_hash(&unsigned[0]));
    }

    #[test]
    fn a_file_of_blocks_is_read_back_in_order_and_another_file_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("clustersim-blocklog-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let path = directory.join("log.blocks");
        let _ = std::fs::remove_file(&path);
        let mut writer = Writer::create(&path).expect("created");
        let mut second = block();
        second.block_seq = PositiveU64(8);
        writer.write(&block()).expect("written");
        writer.write(&second).expect("written");
        let bytes = writer.finish().expect("finished");
        assert_eq!(bytes, std::fs::metadata(&path).expect("a file").len());
        let read: Vec<Block> = Reader::open(&path)
            .expect("opened")
            .collect::<Result<_, _>>()
            .expect("read");
        assert_eq!(read, [block(), second.clone()]);
        let file = std::fs::read(&path).expect("read");
        let mut reader = Reader::open(&path).expect("opened");
        let mut read = Vec::new();
        while let Some((at, bytes)) = reader.next_bytes().expect("read") {
            assert_eq!(&file[at as usize..][..bytes.len()], bytes);
            let length = bytes.len() as u64;
            read.push(decode_block(bytes).expect("a block"));
            assert_eq!(reader.last_length, length);
        }
        assert_eq!((reader.read, read), (2, vec![block(), second]));
        let other = directory.join("other");
        std::fs::write(&other, b"SQLite format 3\0").expect("written");
        assert!(matches!(Reader::open(&other), Err(ReadError::NotABlockLog)));
        std::fs::remove_dir_all(&directory).expect("removed");
    }
}
